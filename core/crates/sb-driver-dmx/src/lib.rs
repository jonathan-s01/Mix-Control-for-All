// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Art-Net and sACN output (spec M7): fixtures as simple channel groups, no fixture library.
//! Each fixture channel is a percentage. A master level and a blackout cover the whole device.
//! Output is sent on change (at most 40 frames a second) and repeated every second, because
//! receivers hold the last frame only for a few seconds.

pub mod packet;

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use sb_driver_api::{
    Capabilities, DeviceConfig, Driver, DriverError, DriverEvent, EventSink, Health, MeterRequest, RefreshScope,
    Result, Source,
};
use sb_model::{Group, GroupKind, ParamDef, ParamKind, ParamTree, Range, Steps, ToggleLabels, Unit, Value};
use serde::{Deserialize, Serialize};
use tokio::net::UdpSocket;
use tokio::sync::Notify;

/// Frames at most this often while values change (sACN allows 44 a second).
pub const MIN_GAP: Duration = Duration::from_millis(25);
/// Frames at least this often while nothing changes.
pub const KEEPALIVE: Duration = Duration::from_secs(1);

/// Which protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    /// Art-Net 4 ArtDmx.
    Artnet,
    /// sACN, ANSI E1.31.
    Sacn,
}

/// A fixture: consecutive DMX channels starting at an address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fixture {
    /// ID used in parameter paths.
    pub id: String,
    /// Spoken name, for example "Pulpit wash".
    pub name: String,
    /// Universe. Art-Net counts from 0, sACN from 1.
    pub universe: u16,
    /// First DMX address, 1 to 512.
    pub address: u16,
    /// Channel names in order, for example ["Dimmer", "Red", "Green", "Blue"].
    pub channels: Vec<String>,
}

/// Driver options from the config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DmxOptions {
    /// Protocol.
    pub protocol: Protocol,
    /// Fixtures.
    pub fixtures: Vec<Fixture>,
    /// sACN only: send to the universe's multicast group instead of the configured address.
    pub multicast: bool,
    /// Sender name shown on receivers.
    pub source_name: String,
}

const MASTER: &str = "master/level";
const BLACKOUT: &str = "master/blackout";

struct Shared {
    tree: Arc<ParamTree>,
    values: Mutex<HashMap<String, Value>>,
    /// Path to (universe, zero-based slot).
    slots: Slots,
    changed: Notify,
    sink: EventSink,
}

impl Shared {
    fn frames(&self) -> BTreeMap<u16, Vec<u8>> {
        let values = self.values.lock().unwrap();
        let num = |p: &str| values.get(p).and_then(Value::as_number).unwrap_or(0.0);
        let master = if values.get(BLACKOUT).and_then(Value::as_bool) == Some(true) {
            0.0
        } else {
            num(MASTER) / 100.0
        };
        let mut out: BTreeMap<u16, Vec<u8>> = BTreeMap::new();
        for (path, (u, slot)) in &self.slots {
            let f = out.entry(*u).or_insert_with(|| vec![0; 512]);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let byte = (num(path) / 100.0 * master * 255.0).round().clamp(0.0, 255.0) as u8;
            f[*slot] = byte;
        }
        out
    }
}

/// The Art-Net or sACN driver.
pub struct DmxDriver {
    opts: DmxOptions,
    shared: Option<Arc<Shared>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl DmxDriver {
    /// A driver with these options.
    pub fn new(opts: DmxOptions) -> Self {
        Self {
            opts,
            shared: None,
            task: None,
        }
    }

    fn shared(&self) -> Result<&Arc<Shared>> {
        self.shared.as_ref().ok_or(DriverError::NotConnected)
    }
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "channel".into() } else { out }
}

fn percent(path: &str, name: &str, group: &str) -> ParamDef {
    let mut d = ParamDef::new(path, ParamKind::Number, name);
    d.unit = Unit::Percent;
    d.range = Some(Range { min: 0.0, max: 100.0 });
    d.steps = Some(Steps {
        fine: 1.0,
        coarse: 10.0,
    });
    d.group = group.into();
    d
}

/// Parameter path to (universe, zero-based slot).
pub type Slots = HashMap<String, (u16, usize)>;

/// The parameter tree and DMX slots for these fixtures. Errors name the fixture at fault.
pub fn build(opts: &DmxOptions) -> std::result::Result<(ParamTree, Slots), String> {
    let mut t = ParamTree::new();
    let group = |path: &str, name: &str, parent: Option<&str>| Group {
        path: path.into(),
        name: name.into(),
        kind: GroupKind::Device,
        parent: parent.map(Into::into),
        roles: BTreeMap::new(),
    };
    t.add_group(group("master", "Master", None));
    let mut level = percent(MASTER, "Master level", "master");
    level.tags = vec!["fader".into(), "main".into()];
    t.add_param(level);
    let mut bo = ParamDef::new(BLACKOUT, ParamKind::Toggle, "Blackout");
    bo.group = "master".into();
    bo.toggle_labels = Some(ToggleLabels {
        on: "blacked out".into(),
        off: "lights on".into(),
    });
    t.add_param(bo);
    t.add_group(group("fixture", "Fixtures", None));
    let mut slots = HashMap::new();
    let mut used: HashMap<(u16, usize), String> = HashMap::new();
    for f in &opts.fixtures {
        let g = format!("fixture/{}", slug(&f.id));
        if t.group(&g).is_some() {
            return Err(format!("Two fixtures have the ID {}.", f.id));
        }
        if opts.protocol == Protocol::Sacn && f.universe == 0 {
            return Err(format!("{}: sACN universes start at 1.", f.name));
        }
        let start = usize::from(f.address);
        if start == 0 || start + f.channels.len() - 1 > 512 || f.channels.is_empty() {
            return Err(format!(
                "{}: its channels must fit between addresses 1 and 512.",
                f.name
            ));
        }
        t.add_group(group(&g, &f.name, Some("fixture")));
        for (i, ch) in f.channels.iter().enumerate() {
            let mut leaf = slug(ch);
            let mut n = 2;
            while slots.contains_key(&format!("{g}/{leaf}")) {
                leaf = format!("{}-{n}", slug(ch));
                n += 1;
            }
            let path = format!("{g}/{leaf}");
            let slot = start - 1 + i;
            if let Some(other) = used.insert((f.universe, slot), f.name.clone()) {
                return Err(format!(
                    "{} and {other} both use universe {} address {}.",
                    f.name,
                    f.universe,
                    slot + 1
                ));
            }
            let mut d = percent(&path, &format!("{} {}", f.name, ch.to_lowercase()), &g);
            if i == 0 && ch.eq_ignore_ascii_case("dimmer") {
                d.tags = vec!["fader".into()];
            }
            t.add_param(d);
            slots.insert(path, (f.universe, slot));
        }
    }
    Ok((t, slots))
}

#[async_trait]
impl Driver for DmxDriver {
    fn kind(&self) -> &'static str {
        match self.opts.protocol {
            Protocol::Artnet => "artnet",
            Protocol::Sacn => "sacn",
        }
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    async fn connect(&mut self, cfg: &DeviceConfig, sink: EventSink) -> Result<()> {
        let (tree, slots) = build(&self.opts).map_err(DriverError::BadValue)?;
        let mut values = HashMap::new();
        for p in tree.params() {
            let v = match p.path.as_str() {
                MASTER => Value::Number(100.0),
                BLACKOUT => Value::Bool(false),
                _ => Value::Number(0.0),
            };
            values.insert(p.path.clone(), v);
        }
        let sock = UdpSocket::bind(if cfg.address.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" }).await?;
        sock.set_broadcast(true)?;
        let shared = Arc::new(Shared {
            tree: Arc::new(tree),
            values: Mutex::new(values),
            slots,
            changed: Notify::new(),
            sink,
        });
        let mut cid = [0u8; 16];
        getrandom::fill(&mut cid).map_err(|e| DriverError::BadValue(e.to_string()))?;
        cid[6] = (cid[6] & 0x0F) | 0x40; // UUID version 4
        cid[8] = (cid[8] & 0x3F) | 0x80;
        let sender = Sender {
            sock,
            protocol: self.opts.protocol,
            target: cfg.address,
            multicast: self.opts.multicast,
            cid,
            source: self.opts.source_name.clone(),
        };
        self.task = Some(tokio::spawn(send_loop(sender, shared.clone())));
        let _ = shared.sink.send(DriverEvent::Health(Health::Connected));
        self.shared = Some(shared);
        Ok(())
    }

    async fn disconnect(&mut self) -> Result<()> {
        if let Some(t) = self.task.take() {
            t.abort();
        }
        self.shared = None;
        Ok(())
    }

    fn tree(&self) -> Arc<ParamTree> {
        self.shared.as_ref().map_or_else(
            || Arc::new(build(&self.opts).map(|b| b.0).unwrap_or_default()),
            |s| s.tree.clone(),
        )
    }

    fn value(&self, path: &str) -> Option<Value> {
        self.shared.as_ref()?.values.lock().unwrap().get(path).cloned()
    }

    async fn set(&self, path: &str, value: Value) -> Result<()> {
        let s = self.shared()?;
        let def = s
            .tree
            .param(path)
            .ok_or_else(|| DriverError::UnknownParam(path.into()))?;
        let value = match (def.kind, value) {
            (ParamKind::Number, Value::Number(n)) if n.is_finite() => Value::Number(n.clamp(0.0, 100.0)),
            (ParamKind::Toggle, Value::Bool(b)) => Value::Bool(b),
            (_, v) => return Err(DriverError::BadValue(format!("{} cannot be set to {v:?}.", def.name))),
        };
        s.values.lock().unwrap().insert(path.into(), value.clone());
        let _ = s.sink.send(DriverEvent::ValueChanged {
            path: path.into(),
            value,
            source: Source::Local,
        });
        s.changed.notify_one();
        Ok(())
    }

    async fn trigger(&self, _path: &str) -> Result<()> {
        Err(DriverError::Unsupported("actions"))
    }

    async fn refresh(&self, _scope: RefreshScope) -> Result<()> {
        // Output only: the driver's own values are the truth. Resend them.
        self.shared()?.changed.notify_one();
        Ok(())
    }

    async fn meters(&self, _req: MeterRequest) -> Result<()> {
        Err(DriverError::Unsupported("meters"))
    }
}

impl Drop for DmxDriver {
    fn drop(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
    }
}

struct Sender {
    sock: UdpSocket,
    protocol: Protocol,
    target: SocketAddr,
    multicast: bool,
    cid: [u8; 16],
    source: String,
}

async fn send_loop(s: Sender, shared: Arc<Shared>) {
    let mut seq: HashMap<u16, u8> = HashMap::new();
    loop {
        for (u, data) in shared.frames() {
            let n = seq.entry(u).or_insert(0);
            *n = n.wrapping_add(1);
            if s.protocol == Protocol::Artnet && *n == 0 {
                *n = 1; // 0 turns sequencing off in Art-Net.
            }
            let (bytes, to) = match s.protocol {
                Protocol::Artnet => (packet::artdmx(u, *n, &data), s.target),
                Protocol::Sacn => {
                    let to = if s.multicast {
                        SocketAddr::from((packet::sacn_multicast(u), packet::SACN_PORT))
                    } else {
                        s.target
                    };
                    (packet::e131(u, *n, &s.cid, &s.source, 100, &data), to)
                }
            };
            let _ = s.sock.send_to(&bytes, to).await;
        }
        let _ = tokio::time::timeout(KEEPALIVE, shared.changed.notified()).await;
        tokio::time::sleep(MIN_GAP).await;
    }
}

#[cfg(test)]
mod tests;
