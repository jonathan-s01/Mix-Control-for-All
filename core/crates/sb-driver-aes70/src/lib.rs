// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! AES70 (also called OCA, Open Control Architecture) controller driver, over OCP.1 on TCP.
//!
//! AES70 is the open standard for controlling networked audio devices. A device is a tree of
//! numbered objects (blocks that hold other objects, gains, mutes, switches and so on). This
//! driver walks the tree, turns the objects it knows into parameters, follows changes the
//! device announces, and sets values with the object's own set method.
//!
//! Objects of classes this driver does not know are skipped and counted in the log. Sets and
//! replies are checked against a fake device only: see spec/verify.md, items A70-1 onward.

pub mod fake;
pub mod ocp1;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::join_all;

/// How many requests to a device run at once. A big device answers slowly if flooded.
const CONCURRENT: usize = 16;
use sb_driver_api::{
    Capabilities, DeviceConfig, Driver, DriverError, DriverEvent, EventSink, Health, LogLevel, MeterRequest,
    RefreshScope, Result, Source,
};
use sb_model::{EnumOption, Group, GroupKind, ParamDef, ParamKind, ParamTree, Range, Steps, ToggleLabels, Unit, Value};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{Notify, mpsc, oneshot};

use ocp1::{Command, Framer, Notification, Pdu, R, Response, W};

/// A port to try when the config gives none. AES70 has no fixed port: a device announces its
/// own (service type `_oca._tcp`), so set `port` in the config. VERIFY (A70-2).
pub const DEFAULT_PORT: u16 = 65000;
/// Object number of the block that holds everything else, by the standard.
pub const ROOT_BLOCK: u32 = 100;
/// Object number of the subscription manager, by the standard.
const SUBSCRIPTION_MANAGER: u32 = 4;
/// An object number of ours to give as the place events are delivered. Any number will do.
const SUBSCRIBER_ONO: u32 = 1055;
/// Waits between attempts after the connection is lost. The last one repeats.
pub const BACKOFF: [Duration; 5] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(30),
];

/// The kinds of object this driver turns into parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// OcaGain, in dB.
    Gain,
    /// OcaMute.
    Mute,
    /// OcaPolarity.
    Polarity,
    /// OcaSwitch: one of several positions.
    Switch,
    /// OcaDelay, in seconds on the wire and milliseconds here.
    Delay,
    /// OcaFloat32Actuator.
    Float,
    /// OcaBooleanActuator.
    Bool,
    /// OcaInt32Actuator.
    Int,
    /// OcaStringActuator.
    Text,
    /// OcaLevelSensor and its subclasses: read only, in dB.
    LevelSensor,
    /// OcaFloat32Sensor: read only.
    FloatSensor,
}

/// Class IDs (from the standard's class tree) by kind. An object whose class starts with one of
/// these is that kind, so manufacturer subclasses are included.
const CLASSES: [(&[u16], Kind); 11] = [
    (&[1, 1, 1, 5], Kind::Gain),
    (&[1, 1, 1, 2], Kind::Mute),
    (&[1, 1, 1, 3], Kind::Polarity),
    (&[1, 1, 1, 4], Kind::Switch),
    (&[1, 1, 1, 7], Kind::Delay),
    (&[1, 1, 1, 1, 10], Kind::Float),
    (&[1, 1, 1, 1, 1], Kind::Bool),
    (&[1, 1, 1, 1, 4], Kind::Int),
    (&[1, 1, 1, 1, 12], Kind::Text),
    (&[1, 1, 2, 2], Kind::LevelSensor),
    (&[1, 1, 2, 1, 10], Kind::FloatSensor),
];
/// Class ID of OcaBlock.
const BLOCK: &[u16] = &[1, 1, 3];

impl Kind {
    /// The kind of an object with this class ID, if the driver knows it.
    pub fn from_class(id: &[u16]) -> Option<Kind> {
        CLASSES.iter().find(|(p, _)| id.starts_with(p)).map(|(_, k)| *k)
    }
    /// The class ID the driver reports for this kind (used by the fake device).
    pub fn class_id(self) -> &'static [u16] {
        CLASSES
            .iter()
            .find(|(_, k)| *k == self)
            .map(|(p, _)| *p)
            .unwrap_or(&[1])
    }
    /// Level of the class that defines the get and set methods and the main property.
    fn level(self) -> u16 {
        match self {
            Kind::Float | Kind::Bool | Kind::Int | Kind::Text | Kind::FloatSensor => 5,
            _ => 4,
        }
    }
    fn readonly(self) -> bool {
        matches!(self, Kind::LevelSensor | Kind::FloatSensor)
    }
    fn default_name(self) -> &'static str {
        match self {
            Kind::Gain => "Gain",
            Kind::Mute => "Mute",
            Kind::Polarity => "Polarity",
            Kind::Switch => "Switch",
            Kind::Delay => "Delay",
            Kind::Float | Kind::Int => "Number",
            Kind::Bool => "Setting",
            Kind::Text => "Text",
            Kind::LevelSensor => "Level",
            Kind::FloatSensor => "Reading",
        }
    }
}

/// An object named in the config rather than found by walking the device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectSpec {
    /// Object number.
    pub ono: u32,
    /// What kind of object it is.
    pub class: Kind,
    /// Spoken name. The device's own label or role is used if this is left out.
    #[serde(default)]
    pub name: Option<String>,
}

/// Driver options from the config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Aes70Options {
    /// Walk the device's object tree to find objects.
    #[serde(default = "yes")]
    pub discover: bool,
    /// Object number of the block to start from.
    #[serde(default = "root")]
    pub root: u32,
    /// Objects to add, for devices that cannot list their objects.
    #[serde(default)]
    pub objects: Vec<ObjectSpec>,
    /// Milliseconds between reads of sensors, at least 100.
    #[serde(default = "poll")]
    pub poll_ms: u64,
    /// Milliseconds to wait for a reply.
    #[serde(default = "timeout")]
    pub timeout_ms: u64,
}

fn yes() -> bool {
    true
}
fn root() -> u32 {
    ROOT_BLOCK
}
fn poll() -> u64 {
    1000
}
fn timeout() -> u64 {
    3000
}

impl Default for Aes70Options {
    fn default() -> Self {
        Self {
            discover: true,
            root: ROOT_BLOCK,
            objects: Vec::new(),
            poll_ms: 1000,
            timeout_ms: 3000,
        }
    }
}

#[derive(Debug, Clone)]
struct Obj {
    ono: u32,
    kind: Kind,
    path: String,
    range: Option<(f64, f64)>,
}

#[derive(Default)]
struct Plan {
    tree: ParamTree,
    objs: Vec<Obj>,
    by_ono: HashMap<u32, usize>,
    by_path: HashMap<String, usize>,
}

struct Shared {
    opts: Aes70Options,
    plan: RwLock<Arc<Plan>>,
    values: Mutex<HashMap<String, Value>>,
    /// Objects that must be read now and then, because they cannot be subscribed to.
    polled: Mutex<HashSet<usize>>,
    conn: Mutex<Option<Arc<Conn>>>,
    sink: EventSink,
}

impl Shared {
    fn emit(&self, e: DriverEvent) {
        let _ = self.sink.send(e);
    }
    fn plan(&self) -> Arc<Plan> {
        self.plan.read().unwrap().clone()
    }
    fn conn(&self) -> Result<Arc<Conn>> {
        self.conn.lock().unwrap().clone().ok_or(DriverError::NotConnected)
    }
    fn update(&self, path: &str, value: Value, source: Source) {
        let old = self.values.lock().unwrap().insert(path.to_string(), value.clone());
        if old.as_ref() != Some(&value) || source == Source::Local {
            self.emit(DriverEvent::ValueChanged {
                path: path.into(),
                value,
                source,
            });
        }
    }

    fn on_notification(&self, n: Notification) {
        // Event 1.1 is PropertyChanged: property ID, new value, kind of change.
        if (n.event_level, n.event_index) != (1, 1) || n.data.len() < 5 {
            return;
        }
        let plan = self.plan();
        let Some(&i) = plan.by_ono.get(&n.emitter) else { return };
        let obj = &plan.objs[i];
        let mut r = R::new(&n.data);
        let (Ok(level), Ok(index)) = (r.u16(), r.u16()) else {
            return;
        };
        let change = n.data[n.data.len() - 1];
        if (level, index) != (obj.kind.level(), 1) || change != 1 {
            return;
        }
        let value_bytes = &n.data[4..n.data.len() - 1];
        if let Ok(v) = decode_value(obj, value_bytes) {
            self.update(&obj.path, v, Source::Device);
        }
    }

    /// Reads these objects (all if `only` is None) and publishes what changed.
    async fn read(&self, conn: &Conn, only: Option<&[usize]>) {
        let plan = self.plan();
        let list: Vec<usize> = match only {
            Some(o) => o.to_vec(),
            None => (0..plan.objs.len()).collect(),
        };
        let mut results = Vec::new();
        for part in list.chunks(CONCURRENT) {
            results.extend(
                join_all(part.iter().map(|&i| {
                    let o = &plan.objs[i];
                    async move { (i, conn.call(o.ono, o.kind.level(), 1, 0, vec![]).await) }
                }))
                .await,
            );
        }
        for (i, r) in results {
            let o = &plan.objs[i];
            match r.map_err(|e| e.to_string()).and_then(|p| decode_value(o, &p)) {
                Ok(v) => self.update(&o.path, v, Source::Device),
                Err(e) => self.emit(DriverEvent::Log(
                    LogLevel::Warn,
                    format!("Could not read {}: {e}", o.path),
                )),
            }
        }
    }

    /// Subscribes to every object. Those the device refuses are read by polling instead.
    async fn subscribe(&self, conn: &Conn) {
        let plan = self.plan();
        let list: Vec<usize> = (0..plan.objs.len())
            .filter(|&i| !plan.objs[i].kind.readonly())
            .collect();
        let mut results: Vec<bool> = Vec::new();
        for part in list.chunks(CONCURRENT) {
            results.extend(join_all(part.iter().map(|&i| subscribe_one(conn, plan.objs[i].ono))).await);
        }
        let mut polled = self.polled.lock().unwrap();
        polled.clear();
        for (i, o) in plan.objs.iter().enumerate() {
            if o.kind.readonly() {
                polled.insert(i);
            }
        }
        let mut refused = 0;
        for (i, ok) in list.into_iter().zip(results) {
            if !ok {
                polled.insert(i);
                refused += 1;
            }
        }
        if refused > 0 {
            self.emit(DriverEvent::Log(
                LogLevel::Warn,
                format!("The device refused {refused} subscriptions; those are read by polling."),
            ));
        }
    }
}

/// Asks to be told when this object's properties change. Tries the newer call first.
async fn subscribe_one(conn: &Conn, ono: u32) -> bool {
    let v2 = W::new().event(ono, 1, 1).u8(1).empty_blob().done();
    if conn.call(SUBSCRIPTION_MANAGER, 3, 8, 3, v2).await.is_ok() {
        return true;
    }
    let v1 = W::new()
        .event(ono, 1, 1)
        .u32(SUBSCRIBER_ONO)
        .u16(1)
        .u16(1)
        .empty_blob()
        .u8(1)
        .empty_blob()
        .done();
    conn.call(SUBSCRIPTION_MANAGER, 3, 1, 5, v1).await.is_ok()
}

struct Conn {
    tx: mpsc::UnboundedSender<Vec<u8>>,
    pending: Mutex<HashMap<u32, oneshot::Sender<Response>>>,
    next: AtomicU32,
    closed: AtomicBool,
    closed_notify: Notify,
    /// Milliseconds since `born` at which something last arrived.
    last_rx: std::sync::atomic::AtomicU64,
    born: std::time::Instant,
    timeout: Duration,
    address: SocketAddr,
}

impl Conn {
    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.pending.lock().unwrap().clear();
        self.closed_notify.notify_waiters();
    }

    /// How long since anything came from the device.
    fn quiet_for(&self) -> Duration {
        let last = self.last_rx.load(Ordering::SeqCst);
        self.born.elapsed().saturating_sub(Duration::from_millis(last))
    }

    async fn wait_closed(&self) {
        loop {
            let n = self.closed_notify.notified();
            if self.closed.load(Ordering::SeqCst) {
                return;
            }
            n.await;
        }
    }

    /// Sends a command and returns the reply's parameters.
    async fn call(&self, target: u32, level: u16, index: u16, count: u8, params: Vec<u8>) -> Result<Vec<u8>> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(DriverError::NotConnected);
        }
        let handle = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(handle, tx);
        let msg = ocp1::encode_command(&Command {
            handle,
            target,
            level,
            index,
            count,
            params,
        });
        if self.tx.send(msg).is_err() {
            self.pending.lock().unwrap().remove(&handle);
            return Err(DriverError::NotConnected);
        }
        let reply = tokio::time::timeout(self.timeout, rx).await;
        self.pending.lock().unwrap().remove(&handle);
        match reply {
            Ok(Ok(r)) if r.status == 0 => Ok(r.params),
            Ok(Ok(r)) => Err(DriverError::BadValue(ocp1::status_text(r.status))),
            Ok(Err(_)) => Err(DriverError::NoResponse(self.address)),
            Err(_) => Err(DriverError::NoResponse(self.address)),
        }
    }
}

async fn open(address: SocketAddr, timeout: Duration, shared: Arc<Shared>) -> Result<Arc<Conn>> {
    let root = shared.opts.root;
    let stream = tokio::time::timeout(timeout, TcpStream::connect(address))
        .await
        .map_err(|_| DriverError::NoResponse(address))??;
    stream.set_nodelay(true).ok();
    let (mut rd, mut wr) = stream.into_split();
    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
    let conn = Arc::new(Conn {
        tx,
        pending: Mutex::default(),
        next: AtomicU32::new(1),
        closed: AtomicBool::new(false),
        closed_notify: Notify::new(),
        last_rx: std::sync::atomic::AtomicU64::new(0),
        born: std::time::Instant::now(),
        timeout,
        address,
    });
    let c = conn.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                m = rx.recv() => match m {
                    Some(m) => if wr.write_all(&m).await.is_err() { break },
                    None => break,
                },
                // Ending here drops the socket's writing half.
                _ = c.wait_closed() => break,
            }
        }
        c.close();
    });
    let c = conn.clone();
    tokio::spawn(async move {
        let mut framer = Framer::default();
        let mut buf = [0u8; 4096];
        'outer: loop {
            let n = tokio::select! {
                r = rd.read(&mut buf) => match r {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                },
                // Ending here drops the socket's reading half, which closes the connection.
                _ = c.wait_closed() => break,
            };
            c.last_rx.store(c.born.elapsed().as_millis() as u64, Ordering::SeqCst);
            framer.push(&buf[..n]);
            loop {
                match framer.next_message() {
                    Ok(None) => break,
                    Ok(Some(pdus)) => {
                        for p in pdus {
                            match p {
                                Pdu::Response(r) => {
                                    if let Some(tx) = c.pending.lock().unwrap().remove(&r.handle) {
                                        let _ = tx.send(r);
                                    }
                                }
                                Pdu::Notification(n) => shared.on_notification(n),
                                Pdu::Command(_) | Pdu::KeepAlive(_) => {}
                            }
                        }
                    }
                    Err(e) => {
                        shared.emit(DriverEvent::Log(LogLevel::Error, e));
                        break 'outer;
                    }
                }
            }
        }
        c.close();
    });
    // Tell the device how often to expect a sign of life, and keep sending one. A device that
    // has said nothing for a while is asked a small question; if that is not answered either, the
    // connection is closed so the supervisor reconnects and the app is told it was lost.
    let c = conn.clone();
    let quiet_limit = (timeout * 2).max(Duration::from_secs(3));
    tokio::spawn(async move {
        loop {
            if c.closed.load(Ordering::SeqCst) || c.tx.send(ocp1::encode_keepalive(5000)).is_err() {
                break;
            }
            if c.quiet_for() > quiet_limit
                && c.call(root, 1, 1, 0, vec![])
                    .await
                    .is_err_and(|e| matches!(e, DriverError::NoResponse(_)))
            {
                c.close();
                break;
            }
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                _ = c.wait_closed() => break,
            }
        }
    });
    Ok(conn)
}

/// Decodes the first value of a get reply or of a property change.
fn decode_value(o: &Obj, bytes: &[u8]) -> std::result::Result<Value, String> {
    let mut r = R::new(bytes);
    Ok(match o.kind {
        Kind::Gain | Kind::Float | Kind::LevelSensor | Kind::FloatSensor => Value::Number(finite(r.f32()? as f64, o)),
        Kind::Delay => Value::Number(finite(r.f32()? as f64 * 1000.0, o)),
        Kind::Int => Value::Number(r.i32()? as f64),
        Kind::Mute => Value::Bool(r.u8()? == 1),
        Kind::Polarity => Value::Bool(r.u8()? == 2),
        Kind::Bool => Value::Bool(r.u8()? != 0),
        Kind::Switch => Value::Enum(r.u16()?.to_string()),
        Kind::Text => Value::Text(r.string()?),
    })
}

/// A device may report minus infinity for silence; show it as the bottom of the range.
fn finite(v: f64, o: &Obj) -> f64 {
    if v.is_finite() {
        v
    } else {
        o.range.map_or(0.0, |(lo, hi)| if v < 0.0 { lo } else { hi })
    }
}

/// The range from a get reply: value, minimum, maximum.
fn decode_range(kind: Kind, bytes: &[u8]) -> Option<(f64, f64)> {
    let mut r = R::new(bytes);
    let (lo, hi) = match kind {
        Kind::Gain | Kind::Float | Kind::Delay | Kind::LevelSensor | Kind::FloatSensor => {
            r.f32().ok()?;
            (r.f32().ok()? as f64, r.f32().ok()? as f64)
        }
        Kind::Int => {
            r.i32().ok()?;
            (r.i32().ok()? as f64, r.i32().ok()? as f64)
        }
        Kind::Switch => {
            r.u16().ok()?;
            (r.u16().ok()? as f64, r.u16().ok()? as f64)
        }
        _ => return None,
    };
    let scale = if kind == Kind::Delay { 1000.0 } else { 1.0 };
    (lo.is_finite() && hi.is_finite() && lo < hi).then_some((lo * scale, hi * scale))
}

fn encode_set(o: &Obj, v: &Value) -> std::result::Result<Vec<u8>, DriverError> {
    let bad = |what: &str| DriverError::BadValue(format!("{} needs {what}.", o.path));
    let clamp = |x: f64| o.range.map_or(x, |(lo, hi)| x.clamp(lo, hi));
    Ok(match (o.kind, v) {
        (Kind::Gain | Kind::Float, Value::Number(x)) => W::new().f32(clamp(*x) as f32).done(),
        (Kind::Delay, Value::Number(x)) => W::new().f32((clamp(*x) / 1000.0) as f32).done(),
        (Kind::Int, Value::Number(x)) => W::new().i32(clamp(*x).round() as i32).done(),
        (Kind::Mute, Value::Bool(b)) => W::new().u8(if *b { 1 } else { 2 }).done(),
        (Kind::Polarity, Value::Bool(b)) => W::new().u8(if *b { 2 } else { 1 }).done(),
        (Kind::Bool, Value::Bool(b)) => W::new().u8(*b as u8).done(),
        (Kind::Switch, Value::Enum(k)) => W::new().u16(k.parse().map_err(|_| bad("a position number"))?).done(),
        (Kind::Text, Value::Text(t)) => W::new().string(t).done(),
        (Kind::Gain | Kind::Float | Kind::Delay | Kind::Int, _) => return Err(bad("a number")),
        (Kind::Mute | Kind::Polarity | Kind::Bool, _) => return Err(bad("on or off")),
        (Kind::Switch, _) => return Err(bad("a position")),
        (Kind::Text, _) => return Err(bad("text")),
        (Kind::LevelSensor | Kind::FloatSensor, _) => return Err(DriverError::ReadOnly(o.path.clone())),
    })
}

/// Walks the device and builds the parameter tree.
async fn discover(conn: &Conn, shared: &Shared) -> Result<Plan> {
    let opts = &shared.opts;
    // (object number, class ID, container block)
    let mut members: Vec<(u32, Vec<u16>, u32)> = Vec::new();
    if opts.discover {
        let p = conn.call(opts.root, 3, 6, 0, vec![]).await?;
        let mut r = R::new(&p);
        let parse = |r: &mut R| -> std::result::Result<Vec<(u32, Vec<u16>, u32)>, String> {
            let n = r.u16()?;
            let mut v = Vec::new();
            for _ in 0..n {
                let ono = r.u32()?;
                let class = r.class_id()?;
                let _version = r.u16()?;
                let container = r.u32()?;
                v.push((ono, class, container));
            }
            Ok(v)
        };
        members = parse(&mut r).map_err(DriverError::BadValue)?;
    }
    for o in &opts.objects {
        if !members.iter().any(|m| m.0 == o.ono) {
            members.push((o.ono, o.class_id_vec(), opts.root));
        }
    }
    let blocks: Vec<&(u32, Vec<u16>, u32)> = members.iter().filter(|m| m.1.starts_with(BLOCK)).collect();
    let things: Vec<(u32, Kind, u32)> = members
        .iter()
        .filter_map(|m| Kind::from_class(&m.1).map(|k| (m.0, k, m.2)))
        .collect();
    let skipped = members.len() - blocks.len() - things.len();

    // Names: the object's label, else its role, else a plain default.
    let named: Vec<u32> = blocks.iter().map(|b| b.0).chain(things.iter().map(|t| t.0)).collect();
    let names = join_all(named.iter().map(|&ono| async move {
        let label = conn
            .call(ono, 2, 8, 0, vec![])
            .await
            .ok()
            .and_then(|p| R::new(&p).string().ok());
        let role = conn
            .call(ono, 1, 5, 0, vec![])
            .await
            .ok()
            .and_then(|p| R::new(&p).string().ok());
        (
            ono,
            label
                .filter(|s| !s.trim().is_empty())
                .or(role.filter(|s| !s.trim().is_empty())),
        )
    }))
    .await
    .into_iter()
    .collect::<HashMap<_, _>>();

    let mut plan = Plan::default();
    let group = |ono: u32| format!("b{ono}");
    plan.tree.add_group(Group {
        path: group(opts.root),
        name: "Device".into(),
        kind: GroupKind::Device,
        parent: None,
        roles: BTreeMap::new(),
    });
    let mut added: HashSet<u32> = HashSet::from([opts.root]);
    let mut todo: Vec<&&(u32, Vec<u16>, u32)> = blocks.iter().collect();
    while !todo.is_empty() {
        let before = todo.len();
        todo.retain(|b| {
            if !added.contains(&b.2) {
                return true;
            }
            plan.tree.add_group(Group {
                path: group(b.0),
                name: names
                    .get(&b.0)
                    .cloned()
                    .flatten()
                    .unwrap_or_else(|| format!("Block {}", b.0)),
                kind: GroupKind::Device,
                parent: Some(group(b.2)),
                roles: BTreeMap::new(),
            });
            added.insert(b.0);
            false
        });
        if todo.len() == before {
            // Blocks whose container is unknown go under the device.
            for b in todo.drain(..) {
                plan.tree.add_group(Group {
                    path: group(b.0),
                    name: names
                        .get(&b.0)
                        .cloned()
                        .flatten()
                        .unwrap_or_else(|| format!("Block {}", b.0)),
                    kind: GroupKind::Device,
                    parent: Some(group(opts.root)),
                    roles: BTreeMap::new(),
                });
                added.insert(b.0);
            }
        }
    }

    // Ranges and switch position names.
    let details = join_all(things.iter().map(|&(ono, kind, _)| async move {
        let range = match conn.call(ono, kind.level(), 1, 0, vec![]).await {
            Ok(p) => decode_range(kind, &p),
            Err(_) => None,
        };
        let positions = if kind == Kind::Switch {
            match conn.call(ono, 4, 5, 0, vec![]).await {
                Ok(p) => {
                    let mut r = R::new(&p);
                    let n = r.u16().unwrap_or(0);
                    (0..n).filter_map(|_| r.string().ok()).collect()
                }
                Err(_) => Vec::new(),
            }
        } else {
            Vec::new()
        };
        (range, positions)
    }))
    .await;

    for ((ono, kind, container), (range, positions)) in things.into_iter().zip(details) {
        let parent = if added.contains(&container) {
            container
        } else {
            opts.root
        };
        let name = opts
            .objects
            .iter()
            .find(|o| o.ono == ono)
            .and_then(|o| o.name.clone())
            .or_else(|| names.get(&ono).cloned().flatten())
            .unwrap_or_else(|| format!("{} {ono}", kind.default_name()));
        let path = format!("{}/o{ono}", group(parent));
        let mut d = ParamDef::new(path.clone(), param_kind(kind), name);
        d.readonly = kind.readonly();
        let span = range.map(|(lo, hi)| hi - lo);
        match kind {
            Kind::Gain => {
                d.unit = Unit::Db;
                d.range = Some(range.map_or(Range { min: -144.0, max: 24.0 }, |(min, max)| Range { min, max }));
                d.steps = Some(Steps { fine: 0.5, coarse: 3.0 });
                d.tags = vec!["fader".into()];
            }
            Kind::Mute => {
                d.toggle_labels = Some(ToggleLabels {
                    on: "muted".into(),
                    off: "not muted".into(),
                });
                d.tags = vec!["mute".into()];
            }
            Kind::Polarity => {
                d.toggle_labels = Some(ToggleLabels {
                    on: "inverted".into(),
                    off: "normal".into(),
                });
            }
            Kind::Bool => {
                d.toggle_labels = Some(ToggleLabels {
                    on: "on".into(),
                    off: "off".into(),
                });
            }
            Kind::Switch => {
                let n = match (&range, positions.len()) {
                    (_, n) if n > 0 => n,
                    (Some((_, hi)), _) => *hi as usize + 1,
                    _ => 2,
                };
                d.options = (0..n)
                    .map(|i| EnumOption {
                        key: i.to_string(),
                        label: positions
                            .get(i)
                            .filter(|s| !s.is_empty())
                            .cloned()
                            .unwrap_or_else(|| format!("Position {}", i + 1)),
                    })
                    .collect();
            }
            Kind::Delay => {
                d.unit = Unit::Ms;
                set_number_range(&mut d, range, 0.0, 1000.0);
            }
            Kind::LevelSensor => {
                d.unit = Unit::Db;
                set_number_range(&mut d, range, -144.0, 24.0);
            }
            Kind::Float | Kind::Int | Kind::FloatSensor => {
                set_number_range(&mut d, range, 0.0, 1.0);
                let _ = span;
            }
            Kind::Text => {}
        }
        plan.tree.add_param(d);
        plan.by_ono.insert(ono, plan.objs.len());
        plan.by_path.insert(path.clone(), plan.objs.len());
        plan.objs.push(Obj { ono, kind, path, range });
    }
    if skipped > 0 {
        shared.emit(DriverEvent::Log(
            LogLevel::Info,
            format!("{skipped} objects of classes this driver does not know were left out."),
        ));
    }
    Ok(plan)
}

fn param_kind(k: Kind) -> ParamKind {
    match k {
        Kind::Gain => ParamKind::Level,
        Kind::Mute | Kind::Polarity | Kind::Bool => ParamKind::Toggle,
        Kind::Switch => ParamKind::Enum,
        Kind::Text => ParamKind::Text,
        _ => ParamKind::Number,
    }
}

fn set_number_range(d: &mut ParamDef, range: Option<(f64, f64)>, lo: f64, hi: f64) {
    let (min, max) = range.unwrap_or((lo, hi));
    d.range = Some(Range { min, max });
    let span = max - min;
    d.steps = Some(Steps {
        fine: span / 100.0,
        coarse: span / 10.0,
    });
}

impl ObjectSpec {
    fn class_id_vec(&self) -> Vec<u16> {
        self.class.class_id().to_vec()
    }
}

/// The AES70 driver.
pub struct Aes70Driver {
    opts: Aes70Options,
    shared: Option<Arc<Shared>>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Default for Aes70Driver {
    fn default() -> Self {
        Self::new(Aes70Options::default())
    }
}

impl Aes70Driver {
    /// A driver with these options.
    pub fn new(opts: Aes70Options) -> Self {
        Self {
            opts,
            shared: None,
            tasks: Vec::new(),
        }
    }

    fn shared(&self) -> Result<&Arc<Shared>> {
        self.shared.as_ref().ok_or(DriverError::NotConnected)
    }

    fn stop(&mut self) {
        for t in self.tasks.drain(..) {
            t.abort();
        }
        if let Some(s) = self.shared.take()
            && let Some(c) = s.conn.lock().unwrap().take()
        {
            c.close();
        }
    }
}

/// Reconnects when the connection drops, and reads sensors now and then.
async fn supervise(shared: Arc<Shared>, address: SocketAddr) {
    let timeout = Duration::from_millis(shared.opts.timeout_ms.max(200));
    loop {
        let conn = shared.conn.lock().unwrap().clone();
        if let Some(c) = conn {
            c.wait_closed().await;
        }
        shared.conn.lock().unwrap().take();
        shared.emit(DriverEvent::Health(Health::Lost));
        let mut attempt = 0usize;
        loop {
            tokio::time::sleep(BACKOFF[attempt.min(BACKOFF.len() - 1)]).await;
            attempt += 1;
            let Ok(c) = open(address, timeout, shared.clone()).await else {
                continue;
            };
            shared.subscribe(&c).await;
            shared.read(&c, None).await;
            if c.closed.load(Ordering::SeqCst) {
                continue;
            }
            *shared.conn.lock().unwrap() = Some(c);
            shared.emit(DriverEvent::Health(Health::Connected));
            break;
        }
    }
}

async fn poll_loop(shared: Arc<Shared>) {
    let every = Duration::from_millis(shared.opts.poll_ms.max(100));
    loop {
        tokio::time::sleep(every).await;
        let Ok(conn) = shared.conn() else { continue };
        let list: Vec<usize> = shared.polled.lock().unwrap().iter().copied().collect();
        if !list.is_empty() {
            shared.read(&conn, Some(&list)).await;
        }
    }
}

#[async_trait]
impl Driver for Aes70Driver {
    fn kind(&self) -> &'static str {
        "aes70"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    async fn connect(&mut self, cfg: &DeviceConfig, sink: EventSink) -> Result<()> {
        self.stop();
        let shared = Arc::new(Shared {
            opts: self.opts.clone(),
            plan: RwLock::new(Arc::new(Plan::default())),
            values: Mutex::default(),
            polled: Mutex::default(),
            conn: Mutex::new(None),
            sink,
        });
        let timeout = Duration::from_millis(self.opts.timeout_ms.max(200));
        let conn = open(cfg.address, timeout, shared.clone()).await?;
        let plan = discover(&conn, &shared).await?;
        *shared.plan.write().unwrap() = Arc::new(plan);
        shared.emit(DriverEvent::TreeChanged);
        shared.subscribe(&conn).await;
        shared.read(&conn, None).await;
        *shared.conn.lock().unwrap() = Some(conn);
        shared.emit(DriverEvent::Health(Health::Connected));
        self.tasks.push(tokio::spawn(supervise(shared.clone(), cfg.address)));
        self.tasks.push(tokio::spawn(poll_loop(shared.clone())));
        self.shared = Some(shared);
        Ok(())
    }

    async fn disconnect(&mut self) -> Result<()> {
        self.stop();
        Ok(())
    }

    fn tree(&self) -> Arc<ParamTree> {
        match &self.shared {
            Some(s) => Arc::new(s.plan().tree.clone()),
            None => Arc::new(ParamTree::new()),
        }
    }

    fn value(&self, path: &str) -> Option<Value> {
        self.shared.as_ref()?.values.lock().unwrap().get(path).cloned()
    }

    async fn set(&self, path: &str, value: Value) -> Result<()> {
        let s = self.shared()?;
        let plan = s.plan();
        let &i = plan
            .by_path
            .get(path)
            .ok_or_else(|| DriverError::UnknownParam(path.into()))?;
        let o = &plan.objs[i];
        let bytes = encode_set(o, &value)?;
        let conn = s.conn()?;
        conn.call(o.ono, o.kind.level(), 2, 1, bytes).await?;
        s.update(path, value, Source::Local);
        Ok(())
    }

    async fn trigger(&self, path: &str) -> Result<()> {
        self.shared()?;
        Err(DriverError::BadValue(format!("{path} is not an action.")))
    }

    async fn refresh(&self, scope: RefreshScope) -> Result<()> {
        let s = self.shared()?;
        let conn = s.conn()?;
        let plan = s.plan();
        let list: Vec<usize> = match &scope {
            RefreshScope::All => (0..plan.objs.len()).collect(),
            RefreshScope::Prefix(p) => (0..plan.objs.len())
                .filter(|&i| plan.objs[i].path.starts_with(p.as_str()))
                .collect(),
        };
        s.read(&conn, Some(&list)).await;
        Ok(())
    }

    async fn meters(&self, _req: MeterRequest) -> Result<()> {
        Err(DriverError::Unsupported("meters"))
    }
}

impl Drop for Aes70Driver {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests;
