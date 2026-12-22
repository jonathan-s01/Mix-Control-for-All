// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! MIDI surfaces in direct mode. The app owns CoreMIDI; this module owns everything else. The
//! app hands raw MIDI bytes in with [`SurfaceHandle::feed`] and sends the bytes it is given by
//! [`SurfaceSink::send`] out to the surface. Banks, layers, preview, motors, lights and spoken
//! feedback all come from the same `sb-surface` logic the server uses.

use std::sync::{Arc, Mutex};

use sb_server::surfaces::{self, MidiLink};
use sb_surface::{Announcer, BankConfig, ProfileConfig, SayKind, SurfaceConfig};
use tokio::sync::mpsc::UnboundedSender;

use crate::direct::DIRECT_DEVICE;
use crate::{RUNTIME, SwitchboardClient, SwitchboardError, fail};

/// Where MIDI bytes for the surface go. Implemented by the app on top of CoreMIDI.
#[uniffi::export(callback_interface)]
pub trait SurfaceSink: Send + Sync {
    /// Send these bytes to the surface. Called on a background thread.
    fn send(&self, bytes: Vec<u8>);
}

/// The settings for a Mackie Control surface (such as the iCON Platform Nano) as JSON, named
/// `name`. Speech goes to this device.
#[uniffi::export]
pub fn surface_config_json(id: String, name: String) -> String {
    let config = SurfaceConfig {
        id,
        name,
        profile: ProfileConfig::MackieControl {
            strips: 8,
            touch: true,
            master: false,
        },
        port: None,
        device: DIRECT_DEVICE.into(),
        announcer: Announcer::All,
        bank: BankConfig::default(),
        layers: vec![],
        preview_modifier: Some("shift".into()),
        publish: None,
        follow: None,
        feedback: Vec::new(),
    };
    serde_json::to_string(&config).unwrap_or_default()
}

/// Reads a text mapping file (spec/mappings) into surface settings JSON for attach_surface.
/// Errors name the line and read aloud.
#[uniffi::export]
pub fn surface_config_from_text(text: String) -> Result<String, SwitchboardError> {
    let config = sb_surface::text::parse(&text).map_err(|es| fail(es.join(" ")))?;
    serde_json::to_string(&config).map_err(|e| fail(e.to_string()))
}

/// Writes surface settings JSON as a text mapping file.
#[uniffi::export]
pub fn surface_config_to_text(config_json: String) -> Result<String, SwitchboardError> {
    let config: SurfaceConfig =
        serde_json::from_str(&config_json).map_err(|e| fail(format!("The surface settings are not valid. {e}")))?;
    sb_surface::text::to_text(&config).map_err(fail)
}

/// A running surface. Close it when the surface is unplugged.
#[derive(uniffi::Object)]
pub struct SurfaceHandle {
    input: Mutex<Option<UnboundedSender<Vec<u8>>>>,
}

#[uniffi::export]
impl SurfaceHandle {
    /// MIDI bytes that arrived from the surface.
    pub fn feed(&self, bytes: Vec<u8>) {
        if let Some(tx) = self.input.lock().unwrap().as_ref() {
            let _ = tx.send(bytes);
        }
    }

    /// The surface went away. Announces the disconnect.
    pub fn close(&self) {
        self.input.lock().unwrap().take();
    }
}

#[uniffi::export]
impl SwitchboardClient {
    /// Gives direct-mode surfaces these dashboards (each a dashboard file's JSON), so a binding
    /// such as `component strip-fader` follows what that screen control is bound to. Returns
    /// the dashboards that could not be read, as sentences. Fails outside direct mode.
    pub fn set_surface_dashboards(&self, dashboards: Vec<String>) -> Result<Vec<String>, SwitchboardError> {
        let server = self
            .local
            .lock()
            .unwrap()
            .as_ref()
            .map(|l| l.server.clone())
            .ok_or_else(|| fail("Surfaces need direct mode."))?;
        Ok(server.set_dashboards_json(&dashboards))
    }

    /// Starts a surface in direct mode. `config_json` is from [`surface_config_json`] or a
    /// custom config. Announces "ready" with the current layer and bank; closing announces the
    /// disconnect. Fails if the app is not in direct mode.
    pub fn attach_surface(
        &self,
        config_json: String,
        sink: Box<dyn SurfaceSink>,
    ) -> Result<Arc<SurfaceHandle>, SwitchboardError> {
        let config: SurfaceConfig =
            serde_json::from_str(&config_json).map_err(|e| fail(format!("The surface settings are not valid. {e}")))?;
        let server = self
            .local
            .lock()
            .unwrap()
            .as_ref()
            .map(|l| l.server.clone())
            .ok_or_else(|| fail("Surfaces need direct mode, or a server with the surface attached."))?;
        let (to_surface, out_rx) = std::sync::mpsc::channel::<Vec<u8>>();
        let (in_tx, from_surface) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let sink: Arc<dyn SurfaceSink> = Arc::from(sink);
        // The thread ends when the surface stops, because that drops the sender.
        std::thread::Builder::new()
            .name("switchboard-surface-out".into())
            .spawn(move || {
                while let Ok(bytes) = out_rx.recv() {
                    sink.send(bytes);
                }
            })
            .map_err(|e| fail(e.to_string()))?;
        let link = MidiLink {
            to_surface,
            from_surface,
        };
        RUNTIME.spawn(async move {
            surfaces::run(server.clone(), config.clone(), link).await;
            surfaces::say(
                &server,
                &config,
                format!("{} disconnected.", config.name),
                SayKind::Action,
            );
        });
        Ok(Arc::new(SurfaceHandle {
            input: Mutex::new(Some(in_tx)),
        }))
    }
}

#[cfg(test)]
mod text_tests {
    use super::*;

    #[test]
    fn text_mappings_round_trip_through_the_app_calls() {
        let json = surface_config_json("nano".into(), "Nano".into());
        let text = surface_config_to_text(json.clone()).unwrap();
        let back = surface_config_from_text(text).unwrap();
        let a: SurfaceConfig = serde_json::from_str(&json).unwrap();
        let b: SurfaceConfig = serde_json::from_str(&back).unwrap();
        assert_eq!(a, b);
        let err = surface_config_from_text("wibble".into()).unwrap_err();
        assert!(format!("{err:?}").contains("Line 1") || format!("{err}").contains("Line 1"));
    }
}
