// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! One connected device: decodes its bytes, builds the surface from its descriptor, and turns
//! surface feedback into bytes to send back. The transport (serial or TCP) is the caller's,
//! and so is authentication: the server checks the device's token before it builds a session.

use std::collections::HashMap;

use sb_surface::{Effect, SayKind, Surface, SurfaceConfig, World};

use crate::descriptor::Descriptor;
use crate::frame::{Decoder, encode};
use crate::liveness::Liveness;
use crate::message::{Device, Host};

/// How long a block may be silent before it is reported, in milliseconds. DRAFT: the real
/// heartbeat rate is not decided (spec/verify.md).
pub const SILENT_MS: u64 = 3000;

/// What a step produced.
#[derive(Debug, Default, PartialEq)]
pub struct Output {
    /// Bytes to write to the device.
    pub send: Vec<u8>,
    /// Effects for the host: speech and shared variable changes. Feedback is already in `send`.
    pub effects: Vec<Effect>,
    /// Why the device was refused, if it was. The caller should close the connection.
    pub refused: Option<String>,
}

/// A device connection.
#[derive(Debug)]
pub struct Session {
    template: SurfaceConfig,
    decoder: Decoder,
    surface: Option<Surface>,
    wire_to_surface: HashMap<String, String>,
    surface_to_wire: HashMap<String, String>,
    serials: Vec<String>,
    owners: HashMap<String, String>,
    liveness: Option<Liveness>,
}

impl Session {
    /// A session whose surface will use `template` (its profile is replaced by the device's).
    pub fn new(template: SurfaceConfig) -> Self {
        Self {
            template,
            decoder: Decoder::new(),
            surface: None,
            wire_to_surface: HashMap::new(),
            surface_to_wire: HashMap::new(),
            serials: Vec::new(),
            owners: HashMap::new(),
            liveness: None,
        }
    }

    /// The surface, once the device has introduced itself.
    pub fn surface(&self) -> Option<&Surface> {
        self.surface.as_ref()
    }

    /// Bytes arrived from the device.
    pub fn feed(&mut self, bytes: &[u8], world: &dyn World, now_ms: u64) -> Output {
        let mut out = Output::default();
        for msg in self.decoder.push::<Device>(bytes) {
            let Ok(msg) = msg else { continue };
            self.handle(msg, world, now_ms, &mut out);
            if out.refused.is_some() {
                break;
            }
        }
        out
    }

    fn handle(&mut self, msg: Device, world: &dyn World, now_ms: u64, out: &mut Output) {
        match msg {
            Device::Hello { descriptor, .. } => self.hello(&descriptor, world, now_ms, out),
            Device::Alive { serial } => {
                if let Some(l) = &mut self.liveness {
                    l.heard(&serial, now_ms);
                }
            }
            Device::Event { control, input } => {
                let Some(id) = self.wire_to_surface.get(&control).cloned() else {
                    return;
                };
                let Some(surface) = &mut self.surface else { return };
                let event = sb_surface::InputEvent {
                    control: id,
                    input: input.into(),
                };
                let effects = surface.handle(&event, world, now_ms);
                self.route(effects, out);
            }
            Device::Pair { .. } | Device::Unknown => {}
        }
    }

    fn hello(&mut self, d: &Descriptor, world: &dyn World, now_ms: u64, out: &mut Output) {
        if let Err(e) = d.validate() {
            out.refused = Some(format!("{} was refused: {e}.", d.model));
            return;
        }
        let mapping = d.mapping();
        self.wire_to_surface = mapping.iter().map(|(w, c)| (w.clone(), c.id.clone())).collect();
        self.surface_to_wire = mapping.iter().map(|(w, c)| (c.id.clone(), w.clone())).collect();
        self.owners = d.owners();
        self.serials = d.blocks().into_iter().map(|(s, _)| s).collect();
        let mut config = self.template.clone();
        config.profile = d.profile();
        let mut surface = Surface::new(config);
        let effects = surface.refresh_all(world);
        self.surface = Some(surface);
        self.liveness = Some(Liveness::new(d, SILENT_MS, now_ms));
        self.route(effects, out);
    }

    /// Call about once a second. Reports blocks that went quiet, spoken through the surface's
    /// announcer.
    pub fn tick(&mut self, now_ms: u64) -> Output {
        let mut out = Output::default();
        if let Some(l) = &mut self.liveness {
            for f in l.check(now_ms) {
                out.effects.push(Effect::Say {
                    text: f.spoken,
                    kind: SayKind::Action,
                });
            }
        }
        out
    }

    /// A parameter changed on the device: update the surface.
    pub fn param_changed(&mut self, path: &str, world: &dyn World) -> Output {
        let mut out = Output::default();
        if let Some(s) = &mut self.surface {
            let effects = s.param_changed(path, world);
            self.route(effects, &mut out);
        }
        out
    }

    /// Ask a block to flash its light so a person can find it. The number is its position in
    /// physical order, from 1.
    pub fn identify(&self, block: usize) -> Option<Vec<u8>> {
        let serial = self.serials.get(block.checked_sub(1)?)?;
        encode(&Host::Identify { serial: serial.clone() }).ok()
    }

    fn route(&self, effects: Vec<Effect>, out: &mut Output) {
        for e in effects {
            match e {
                Effect::Feedback(f) => {
                    if let Some(wire) = self.surface_to_wire.get(&f.control) {
                        let mut f = f;
                        f.control = wire.clone();
                        if let Ok(b) = encode(&Host::from_feedback(&f)) {
                            out.send.extend(b);
                        }
                    }
                }
                other => out.effects.push(other),
            }
        }
    }
}
