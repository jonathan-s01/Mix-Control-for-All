// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The X32 driver: connection, keep-alive, reconnect, refresh, sets and remote changes.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use rosc::{OscMessage, OscPacket, OscType};
use sb_driver_api::{
    Capabilities, DeviceConfig, Driver, DriverError, DriverEvent, EventSink, Health, LogLevel, MeterRequest,
    RefreshScope, Result, Source,
};
use sb_model::{ParamKind, ParamTree, Value};
use tokio::net::UdpSocket;
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};

use crate::map::{AddressMap, Conv, METER_BANK, decode_meter_blob, from_osc, meter_layout, to_osc};
use crate::xair::XAirModel;

/// Timing and pacing. Defaults follow spec 6.3 and 7.1; tests shorten them.
#[derive(Debug, Clone)]
pub struct X32Options {
    /// How often to renew `/xremote`. The console expires it after about 10 seconds.
    pub xremote_interval: Duration,
    /// How often to probe with `/status` while connected.
    pub heartbeat: Duration,
    /// Silence longer than this means the console is lost.
    pub lost_after: Duration,
    /// Reconnect backoff steps; the last one repeats.
    pub backoff: Vec<Duration>,
    /// How long to wait for `/info` when connecting.
    pub connect_timeout: Duration,
    /// Default outgoing rate limit. VERIFY: tune on hardware (spec 7.1 suggests 200 to 500).
    pub max_messages_per_second: u32,
    /// How often to renew a meter request. The console streams for about 10 seconds.
    pub meter_renew: Duration,
}

impl Default for X32Options {
    fn default() -> Self {
        Self {
            xremote_interval: Duration::from_secs(8),
            heartbeat: Duration::from_secs(2),
            lost_after: Duration::from_secs(5),
            backoff: [1, 2, 5, 10].map(Duration::from_secs).to_vec(),
            connect_timeout: Duration::from_secs(2),
            max_messages_per_second: 300,
            meter_renew: Duration::from_secs(9),
        }
    }
}

/// What the console reported from `/info`. The firmware version is read, never assumed (spec 21).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct X32Info {
    /// OSC server version.
    pub server_version: String,
    /// Console name.
    pub name: String,
    /// Model, for example X32.
    pub model: String,
    /// Firmware version.
    pub firmware: String,
}

/// Outgoing queue entry. Entries with the same key coalesce: latest message wins (spec 6.3).
struct Outgoing {
    key: String,
    msg: OscMessage,
}

/// What differs between the X32 and the X Air in this driver: the address map, the name of the
/// info request, and whether meters are supported.
#[derive(Clone)]
struct Flavor {
    kind: &'static str,
    map: AddressMap,
    /// Address used to ask the console who it is: `/info` on the X32, `/xinfo` on the X Air.
    info_addr: &'static str,
    meters: bool,
    xair: Option<XAirModel>,
}

impl Flavor {
    fn x32() -> Self {
        Self {
            kind: "x32",
            map: AddressMap::v1(),
            info_addr: "/info",
            meters: true,
            xair: None,
        }
    }

    fn xair(model: XAirModel) -> Self {
        Self {
            kind: "xair",
            map: AddressMap::xair(model),
            info_addr: "/xinfo",
            meters: false,
            xair: Some(model),
        }
    }
}

struct Shared {
    flavor: Flavor,
    map: AddressMap,
    tree: RwLock<Arc<ParamTree>>,
    values: Mutex<HashMap<String, Value>>,
    names: Mutex<HashMap<String, String>>,
    info: Mutex<Option<X32Info>>,
    sink: EventSink,
    out: mpsc::UnboundedSender<Outgoing>,
    /// Number of messages queued but not yet sent.
    pending: Mutex<usize>,
    last_rx: Mutex<Instant>,
    rx_notify: Notify,
    health: Mutex<Health>,
    /// Meter prefixes wanted, or None when meters are off. An empty list means all.
    meters: Mutex<Option<Vec<String>>>,
    meter_layout: Vec<String>,
}

impl Shared {
    fn request_meters(&self) {
        self.enqueue(
            "meters".into(),
            OscMessage {
                addr: "/meters".into(),
                args: vec![OscType::String(METER_BANK.into())],
            },
        );
    }

    fn handle_meters(&self, args: &[OscType]) {
        let Some(prefixes) = self.meters.lock().unwrap().clone() else {
            return;
        };
        let Some(OscType::Blob(blob)) = args.first() else {
            return;
        };
        let levels = decode_meter_blob(blob);
        let mut frame: Vec<(String, Option<f64>)> = Vec::new();
        for (path, db) in self.meter_layout.iter().zip(levels) {
            if !prefixes.is_empty() && !prefixes.iter().any(|p| path.starts_with(p.as_str())) {
                continue;
            }
            // Stereo pairs appear twice in a row: keep the louder side.
            if let Some(last) = frame.last_mut()
                && last.0 == *path
            {
                last.1 = match (last.1, db) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                };
                continue;
            }
            frame.push((path.clone(), db));
        }
        if !frame.is_empty() {
            self.emit(DriverEvent::MeterFrame(frame));
        }
    }

    fn emit(&self, e: DriverEvent) {
        let _ = self.sink.send(e);
    }

    fn log(&self, level: LogLevel, msg: impl Into<String>) {
        self.emit(DriverEvent::Log(level, msg.into()));
    }

    fn enqueue(&self, key: String, msg: OscMessage) {
        *self.pending.lock().unwrap() += 1;
        let _ = self.out.send(Outgoing { key, msg });
    }

    fn query_all(&self, prefix: Option<&str>) {
        let tree = self.tree.read().unwrap().clone();
        let mut params: Vec<_> = match prefix {
            Some(p) => tree.params_under(p).map(|d| d.path.clone()).collect(),
            None => tree.params().iter().map(|d| d.path.clone()).collect(),
        };
        // A full read takes seconds at the paced rate, so read what people check first (main,
        // then levels, mutes and names) before the rest. The sort is stable.
        params.sort_by_key(|p| read_order(p));
        for path in params {
            let Some(b) = self.map.by_path(&path) else { continue };
            if matches!(b.conv, Conv::SceneRecall(_)) {
                continue;
            }
            self.enqueue(
                format!("q {}", b.osc),
                OscMessage {
                    addr: b.osc.clone(),
                    args: vec![],
                },
            );
        }
    }

    /// Stores a value and emits an event if it changed (or always, for local sets).
    fn store(&self, path: &str, value: Value, source: Source) {
        let changed = {
            let mut v = self.values.lock().unwrap();
            let prev = v.insert(path.to_string(), value.clone());
            prev.as_ref() != Some(&value)
        };
        if changed || source == Source::Local {
            self.emit(DriverEvent::ValueChanged {
                path: path.to_string(),
                value: value.clone(),
                source,
            });
        }
        if changed
            && let (Some(group), Value::Text(name)) = (path.strip_suffix("/name"), &value)
            && !group.starts_with("scene/")
        {
            // The tree only reads names; a blank name and no name look the same, so skip the
            // rebuild (thousands of parameters) when nothing visible changed.
            let rebuild = {
                let mut names = self.names.lock().unwrap();
                let before = names.get(group).map(|n| n.trim().to_string()).unwrap_or_default();
                names.insert(group.to_string(), name.clone());
                before != name.trim()
            };
            if rebuild {
                let tree = self.map.build_tree(&self.names.lock().unwrap());
                *self.tree.write().unwrap() = Arc::new(tree);
                self.emit(DriverEvent::TreeChanged);
            }
        }
    }

    fn handle(&self, msg: OscMessage) {
        if let Some(path) = self.map.path_for_osc(&msg.addr) {
            let conv = self.map.by_path(path).map(|b| b.conv);
            if let Some(value) = conv.and_then(|c| from_osc(c, &msg.args)) {
                let path = path.to_string();
                self.store(&path, value, Source::Device);
            }
            return;
        }
        match msg.addr.as_str() {
            METER_BANK => self.handle_meters(&msg.args),
            "/info" => {
                let s: Vec<String> = msg
                    .args
                    .iter()
                    .map(|a| match a {
                        OscType::String(s) => s.clone(),
                        other => format!("{other:?}"),
                    })
                    .collect();
                let get = |i: usize| s.get(i).cloned().unwrap_or_default();
                let info = X32Info {
                    server_version: get(0),
                    name: get(1),
                    model: get(2),
                    firmware: get(3),
                };
                self.log(
                    LogLevel::Info,
                    format!("Console {} model {} firmware {}", info.name, info.model, info.firmware),
                );
                *self.info.lock().unwrap() = Some(info);
            }
            "/xinfo" if self.flavor.xair.is_some() => {
                // The X Air answers with its address, name, model and firmware, each possibly
                // written as name=value. VERIFY against a real mixer.
                let s: Vec<String> = msg
                    .args
                    .iter()
                    .map(|a| match a {
                        OscType::String(s) => s.split_once('=').map_or(s.as_str(), |(_, v)| v).to_string(),
                        other => format!("{other:?}"),
                    })
                    .collect();
                let get = |i: usize| s.get(i).cloned().unwrap_or_default();
                let info = X32Info {
                    server_version: String::new(),
                    name: get(1),
                    model: get(2),
                    firmware: get(3),
                };
                if let Some(configured) = self.flavor.xair
                    && XAirModel::from_reported(&info.model) != configured
                {
                    self.log(
                        LogLevel::Warn,
                        format!(
                            "The mixer says it is a {}, which does not match the configured model.",
                            info.model
                        ),
                    );
                }
                self.log(
                    LogLevel::Info,
                    format!("Mixer {} model {} firmware {}", info.name, info.model, info.firmware),
                );
                *self.info.lock().unwrap() = Some(info);
            }
            "/status" | "/xinfo" | "/xremote" => {}
            other => self.log(LogLevel::Debug, format!("Unhandled OSC address {other}")),
        }
    }
}

/// The X32 / M32 driver.
pub struct X32Driver {
    flavor: Flavor,
    opts: X32Options,
    shared: Option<Arc<Shared>>,
    tasks: Vec<JoinHandle<()>>,
    empty_tree: Arc<ParamTree>,
}

impl X32Driver {
    /// A new, unconnected X32 or M32 driver.
    pub fn new(opts: X32Options) -> Self {
        Self::with_flavor(opts, Flavor::x32())
    }

    /// A new, unconnected driver for an X Air or MR mixer.
    pub fn xair(opts: X32Options, model: XAirModel) -> Self {
        Self::with_flavor(opts, Flavor::xair(model))
    }

    fn with_flavor(opts: X32Options, flavor: Flavor) -> Self {
        let tree = flavor.map.build_tree(&HashMap::new());
        Self {
            flavor,
            opts,
            shared: None,
            tasks: Vec::new(),
            empty_tree: Arc::new(tree),
        }
    }

    fn shared(&self) -> Result<&Arc<Shared>> {
        self.shared.as_ref().ok_or(DriverError::NotConnected)
    }

    /// What the console reported at connect.
    pub fn info(&self) -> Option<X32Info> {
        self.shared.as_ref().and_then(|s| s.info.lock().unwrap().clone())
    }

    /// Current connection health.
    pub fn health(&self) -> Option<Health> {
        self.shared.as_ref().map(|s| *s.health.lock().unwrap())
    }

    /// Number of parameters with a known value.
    pub fn loaded_count(&self) -> usize {
        self.shared
            .as_ref()
            .map(|s| s.values.lock().unwrap().len())
            .unwrap_or(0)
    }

    /// Waits until every queued message is sent, then `settle` more for replies, or until
    /// `max` passes. Returns true if it settled.
    pub async fn wait_idle(&self, settle: Duration, max: Duration) -> bool {
        let Some(s) = &self.shared else { return false };
        let deadline = Instant::now() + max;
        loop {
            if *s.pending.lock().unwrap() == 0 {
                // Give replies to the last queries time to arrive.
                sleep(settle).await;
                if *s.pending.lock().unwrap() == 0 {
                    return true;
                }
            }
            if Instant::now() >= deadline {
                return false;
            }
            sleep(Duration::from_millis(20)).await;
        }
    }
}

impl Default for X32Driver {
    fn default() -> Self {
        Self::new(X32Options::default())
    }
}

/// Where a parameter comes in a full refresh: main first, then levels, mutes and names.
fn read_order(path: &str) -> u8 {
    let strip_dsp = path.split('/').count() > 3 && !path.contains("/send/")
        || ["/trim", "/gain", "/phantom", "/invert"]
            .iter()
            .any(|s| path.ends_with(s));
    if strip_dsp {
        return 3;
    }
    let key = ["/fader", "/mute", "/on", "/name"].iter().any(|s| path.ends_with(s));
    match (path.starts_with("main/"), key) {
        (_, false) => 2,
        (true, true) => 0,
        (false, true) => 1,
    }
}

async fn send(sock: &UdpSocket, msg: OscMessage) {
    if let Ok(buf) = rosc::encoder::encode(&OscPacket::Message(msg)) {
        let _ = sock.send(&buf).await;
    }
}

fn flatten(p: OscPacket, out: &mut Vec<OscMessage>) {
    match p {
        OscPacket::Message(m) => out.push(m),
        OscPacket::Bundle(b) => b.content.into_iter().for_each(|p| flatten(p, out)),
    }
}

async fn recv_loop(sock: Arc<UdpSocket>, shared: Arc<Shared>) {
    let mut buf = vec![0u8; 65536];
    loop {
        let Ok(n) = sock.recv(&mut buf).await else {
            // On some platforms an ICMP port-unreachable surfaces as an error; keep going.
            sleep(Duration::from_millis(50)).await;
            continue;
        };
        *shared.last_rx.lock().unwrap() = Instant::now();
        shared.rx_notify.notify_one();
        let Ok((_, packet)) = rosc::decoder::decode_udp(&buf[..n]) else {
            shared.log(LogLevel::Warn, "Received a packet that is not valid OSC.");
            continue;
        };
        let mut msgs = Vec::new();
        flatten(packet, &mut msgs);
        for m in msgs {
            shared.handle(m);
        }
    }
}

async fn send_loop(sock: Arc<UdpSocket>, shared: Arc<Shared>, mut rx: mpsc::UnboundedReceiver<Outgoing>, rate: u32) {
    let gap = Duration::from_secs_f64(1.0 / f64::from(rate.max(1)));
    // Two queues: sets and actions go before bulk reads, so a user's change is never stuck
    // behind a full refresh. Within each queue, the same key coalesces (latest wins).
    let mut urgent: VecDeque<String> = VecDeque::new();
    let mut bulk: VecDeque<String> = VecDeque::new();
    let mut latest: HashMap<String, OscMessage> = HashMap::new();
    let mut next_send = Instant::now();
    let accept = |o: Outgoing,
                  urgent: &mut VecDeque<String>,
                  bulk: &mut VecDeque<String>,
                  latest: &mut HashMap<String, OscMessage>| {
        if latest.insert(o.key.clone(), o.msg).is_some() {
            // Coalesced into an entry already queued.
            *shared.pending.lock().unwrap() -= 1;
        } else if o.key.starts_with("q ") {
            bulk.push_back(o.key);
        } else {
            urgent.push_back(o.key);
        }
    };
    loop {
        if urgent.is_empty() && bulk.is_empty() {
            match rx.recv().await {
                Some(o) => accept(o, &mut urgent, &mut bulk, &mut latest),
                None => return,
            }
        }
        while let Ok(o) = rx.try_recv() {
            accept(o, &mut urgent, &mut bulk, &mut latest);
        }
        if let Some(key) = urgent.pop_front().or_else(|| bulk.pop_front()) {
            if let Some(msg) = latest.remove(&key) {
                send(&sock, msg).await;
            }
            *shared.pending.lock().unwrap() -= 1;
            // Pace by deadline so sub-millisecond gaps still reach the configured rate.
            let now = Instant::now();
            next_send = next_send.max(now - gap) + gap;
            // Timers tick in milliseconds, so at high rates send a few ahead, then wait.
            if next_send > now + Duration::from_millis(2) {
                tokio::time::sleep_until(next_send).await;
            }
        }
    }
}

async fn supervise(sock: Arc<UdpSocket>, shared: Arc<Shared>, opts: X32Options) {
    let xremote = || OscMessage {
        addr: "/xremote".into(),
        args: vec![],
    };
    let status = || OscMessage {
        addr: "/status".into(),
        args: vec![],
    };
    let info = || OscMessage {
        addr: shared.flavor.info_addr.into(),
        args: vec![],
    };
    let mut last_xremote = Instant::now();
    let mut last_meters = Instant::now();
    loop {
        // Connected: keep /xremote alive and probe.
        loop {
            sleep(opts.heartbeat.min(opts.meter_renew)).await;
            if shared.meters.lock().unwrap().is_some() && last_meters.elapsed() >= opts.meter_renew {
                shared.request_meters();
                last_meters = Instant::now();
            }
            if last_xremote.elapsed() >= opts.xremote_interval {
                send(&sock, xremote()).await;
                last_xremote = Instant::now();
            }
            send(&sock, status()).await;
            if shared.last_rx.lock().unwrap().elapsed() > opts.lost_after {
                break;
            }
        }
        *shared.health.lock().unwrap() = Health::Lost;
        shared.emit(DriverEvent::Health(Health::Lost));
        shared.log(LogLevel::Warn, "Lost contact with the console. Retrying.");
        // Lost: probe with backoff until anything arrives.
        let mut attempt = 0usize;
        loop {
            // Drop any stale notification from before the loss.
            let notified = shared.rx_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            send(&sock, info()).await;
            let wait = opts
                .backoff
                .get(attempt)
                .or(opts.backoff.last())
                .copied()
                .unwrap_or(Duration::from_secs(10));
            tokio::select! {
                _ = &mut notified => {
                    if shared.last_rx.lock().unwrap().elapsed() < opts.lost_after { break; }
                }
                _ = sleep(wait) => { attempt += 1; }
            }
        }
        *shared.health.lock().unwrap() = Health::Connected;
        shared.emit(DriverEvent::Health(Health::Connected));
        shared.log(LogLevel::Info, "Reconnected to the console. Refreshing.");
        send(&sock, xremote()).await;
        last_xremote = Instant::now();
        if shared.meters.lock().unwrap().is_some() {
            shared.request_meters();
            last_meters = Instant::now();
        }
        shared.query_all(None);
    }
}

#[async_trait]
impl Driver for X32Driver {
    fn kind(&self) -> &'static str {
        self.flavor.kind
    }

    fn capabilities(&self) -> Capabilities {
        // Discovery needs the multicast entitlement on iOS; later (spec 7.1).
        Capabilities {
            discovery: false,
            meters: self.flavor.meters,
            scenes: true,
        }
    }

    async fn connect(&mut self, cfg: &DeviceConfig, sink: EventSink) -> Result<()> {
        self.disconnect().await?;
        let bind: SocketAddr = if cfg.address.is_ipv4() {
            "0.0.0.0:0".parse().unwrap()
        } else {
            "[::]:0".parse().unwrap()
        };
        let sock = Arc::new(UdpSocket::bind(bind).await?);
        sock.connect(cfg.address).await?;

        // Ask for /info a few times; the console must answer before we start.
        let mut buf = vec![0u8; 65536];
        let mut info_reply = None;
        for _ in 0..3 {
            send(
                &sock,
                OscMessage {
                    addr: self.flavor.info_addr.into(),
                    args: vec![],
                },
            )
            .await;
            if let Ok(Ok(n)) = timeout(self.opts.connect_timeout, sock.recv(&mut buf)).await
                && let Ok((_, OscPacket::Message(m))) = rosc::decoder::decode_udp(&buf[..n])
                && m.addr == self.flavor.info_addr
            {
                info_reply = Some(m);
                break;
            }
        }
        let Some(info_msg) = info_reply else {
            return Err(DriverError::NoResponse(cfg.address));
        };

        let (out_tx, out_rx) = mpsc::unbounded_channel();
        let map = self.flavor.map.clone();
        let tree = Arc::new(map.build_tree(&HashMap::new()));
        let shared = Arc::new(Shared {
            flavor: self.flavor.clone(),
            map,
            tree: RwLock::new(tree),
            values: Mutex::new(HashMap::new()),
            names: Mutex::new(HashMap::new()),
            info: Mutex::new(None),
            sink,
            out: out_tx,
            pending: Mutex::new(0),
            last_rx: Mutex::new(Instant::now()),
            rx_notify: Notify::new(),
            health: Mutex::new(Health::Connected),
            meters: Mutex::new(None),
            meter_layout: meter_layout(),
        });
        shared.handle(info_msg);
        let rate = cfg.max_messages_per_second.unwrap_or(self.opts.max_messages_per_second);
        self.tasks.push(tokio::spawn(recv_loop(sock.clone(), shared.clone())));
        self.tasks
            .push(tokio::spawn(send_loop(sock.clone(), shared.clone(), out_rx, rate)));
        send(
            &sock,
            OscMessage {
                addr: "/xremote".into(),
                args: vec![],
            },
        )
        .await;
        self.tasks
            .push(tokio::spawn(supervise(sock, shared.clone(), self.opts.clone())));
        shared.emit(DriverEvent::Health(Health::Connected));
        self.shared = Some(shared);
        Ok(())
    }

    async fn disconnect(&mut self) -> Result<()> {
        for t in self.tasks.drain(..) {
            t.abort();
        }
        self.shared = None;
        Ok(())
    }

    fn tree(&self) -> Arc<ParamTree> {
        match &self.shared {
            Some(s) => s.tree.read().unwrap().clone(),
            None => self.empty_tree.clone(),
        }
    }

    fn value(&self, path: &str) -> Option<Value> {
        self.shared.as_ref()?.values.lock().unwrap().get(path).cloned()
    }

    async fn set(&self, path: &str, value: Value) -> Result<()> {
        let s = self.shared()?;
        let tree = self.tree();
        let def = tree.param(path).ok_or_else(|| DriverError::UnknownParam(path.into()))?;
        if def.readonly || def.kind == ParamKind::Trigger {
            return Err(DriverError::ReadOnly(def.name.clone()));
        }
        let b = s
            .map
            .by_path(path)
            .ok_or_else(|| DriverError::UnknownParam(path.into()))?;
        let (args, held) = to_osc(b.conv, &value).map_err(DriverError::BadValue)?;
        s.store(path, held, Source::Local);
        s.enqueue(
            format!("s {}", b.osc),
            OscMessage {
                addr: b.osc.clone(),
                args,
            },
        );
        Ok(())
    }

    async fn trigger(&self, path: &str) -> Result<()> {
        let s = self.shared()?;
        let b = s
            .map
            .by_path(path)
            .ok_or_else(|| DriverError::UnknownParam(path.into()))?;
        match b.conv {
            Conv::SceneRecall(i) => {
                s.enqueue(
                    format!("t {path}"),
                    OscMessage {
                        addr: b.osc.clone(),
                        args: vec![OscType::Int(i32::from(i))],
                    },
                );
                Ok(())
            }
            _ => Err(DriverError::BadValue(format!("{path} is not an action."))),
        }
    }

    async fn refresh(&self, scope: RefreshScope) -> Result<()> {
        let s = self.shared()?;
        match scope {
            RefreshScope::All => s.query_all(None),
            RefreshScope::Prefix(p) => s.query_all(Some(&p)),
        }
        Ok(())
    }

    async fn meters(&self, req: MeterRequest) -> Result<()> {
        let s = self.shared()?;
        if !self.flavor.meters {
            return Err(DriverError::Unsupported("meters on this mixer yet"));
        }
        match req {
            MeterRequest::Start(prefixes) => {
                *s.meters.lock().unwrap() = Some(prefixes);
                s.request_meters();
            }
            MeterRequest::Stop => *s.meters.lock().unwrap() = None,
        }
        Ok(())
    }
}

impl Drop for X32Driver {
    fn drop(&mut self) {
        for t in self.tasks.drain(..) {
            t.abort();
        }
    }
}
