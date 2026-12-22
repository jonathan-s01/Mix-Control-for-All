// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The WING driver: connection, subscription renewal, reconnect, refresh, sets and remote changes.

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

use crate::map::{Conv, SCENE_ACTION, SCENE_INDEX, WingMap, from_osc, to_osc};

/// Timing and pacing. Defaults follow the protocol document; tests shorten them.
#[derive(Debug, Clone)]
pub struct WingOptions {
    /// How often to renew the `/*S` subscription. The console drops it after 10 seconds.
    pub subscribe_interval: Duration,
    /// How often to probe with `/?` while connected.
    pub heartbeat: Duration,
    /// Silence longer than this means the console is lost.
    pub lost_after: Duration,
    /// Reconnect backoff steps; the last one repeats.
    pub backoff: Vec<Duration>,
    /// How long to wait for the `/?` answer when connecting.
    pub connect_timeout: Duration,
    /// Default outgoing rate limit. VERIFY: tune on hardware.
    pub max_messages_per_second: u32,
}

impl Default for WingOptions {
    fn default() -> Self {
        Self {
            subscribe_interval: Duration::from_secs(8),
            heartbeat: Duration::from_secs(2),
            lost_after: Duration::from_secs(5),
            backoff: [1, 2, 5, 10].map(Duration::from_secs).to_vec(),
            connect_timeout: Duration::from_secs(2),
            max_messages_per_second: 300,
        }
    }
}

/// What the console reported for `/?`: WING, address, name, model, serial, firmware.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WingInfo {
    /// Console name.
    pub name: String,
    /// Model, for example ngc-full, wing-compact or wing-rack.
    pub model: String,
    /// Serial number.
    pub serial: String,
    /// Firmware version.
    pub firmware: String,
}

impl WingInfo {
    fn parse(text: &str) -> Option<Self> {
        let p: Vec<&str> = text.split(',').collect();
        if p.first() != Some(&"WING") || p.len() < 5 {
            return None;
        }
        Some(Self {
            name: p[2].to_string(),
            model: p[3].to_string(),
            serial: p[4].to_string(),
            firmware: p.get(5).copied().unwrap_or_default().to_string(),
        })
    }
}

struct Outgoing {
    key: String,
    msg: OscMessage,
}

struct Shared {
    map: WingMap,
    tree: RwLock<Arc<ParamTree>>,
    values: Mutex<HashMap<String, Value>>,
    names: Mutex<HashMap<String, String>>,
    info: Mutex<Option<WingInfo>>,
    sink: EventSink,
    out: mpsc::UnboundedSender<Outgoing>,
    pending: Mutex<usize>,
    last_rx: Mutex<Instant>,
    rx_notify: Notify,
    health: Mutex<Health>,
}

impl Shared {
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
        // Read what people check first (main, then levels, mutes and names) before the rest.
        params.sort_by_key(|p| read_order(p));
        for path in params {
            let Some(b) = self.map.by_path(&path) else { continue };
            if matches!(b.conv, Conv::SceneStep(_)) {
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
        if changed && let (Some(group), Value::Text(name)) = (path.strip_suffix("/name"), &value) {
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
            "/?" => {
                if let Some(OscType::String(s)) = msg.args.first()
                    && let Some(info) = WingInfo::parse(s)
                {
                    self.log(
                        LogLevel::Info,
                        format!("Console {} model {} firmware {}", info.name, info.model, info.firmware),
                    );
                    *self.info.lock().unwrap() = Some(info);
                }
            }
            // Replies to node requests and sets: "OK" or an error such as NODE NOT FOUND.
            a if a.starts_with("/*") => {
                if let Some(OscType::String(s)) = msg.args.first()
                    && s != "OK"
                {
                    self.log(LogLevel::Warn, format!("The console said: {s}"));
                }
            }
            // Raw and state variants such as /ch/1/$fdr, and anything we do not map.
            _ => {}
        }
    }
}

/// Where a parameter comes in a full refresh: main first, then levels, mutes and names.
fn read_order(path: &str) -> u8 {
    let key = ["/fader", "/mute", "/name"].iter().any(|s| path.ends_with(s));
    match (path.starts_with("main/"), key, path.contains("/send/")) {
        (true, true, _) => 0,
        (false, true, false) => 1,
        (_, false, false) => 2,
        (_, _, true) => 3,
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
    // Sets go before bulk reads; within each queue the same key coalesces (latest wins).
    let mut urgent: VecDeque<String> = VecDeque::new();
    let mut bulk: VecDeque<String> = VecDeque::new();
    let mut latest: HashMap<String, OscMessage> = HashMap::new();
    let mut next_send = Instant::now();
    let accept = |o: Outgoing,
                  urgent: &mut VecDeque<String>,
                  bulk: &mut VecDeque<String>,
                  latest: &mut HashMap<String, OscMessage>| {
        if latest.insert(o.key.clone(), o.msg).is_some() {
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
            let now = Instant::now();
            next_send = next_send.max(now - gap) + gap;
            if next_send > now + Duration::from_millis(2) {
                tokio::time::sleep_until(next_send).await;
            }
        }
    }
}

fn subscribe() -> OscMessage {
    OscMessage {
        addr: "/*S".into(),
        args: vec![],
    }
}

fn who() -> OscMessage {
    OscMessage {
        addr: "/?".into(),
        args: vec![],
    }
}

async fn supervise(sock: Arc<UdpSocket>, shared: Arc<Shared>, opts: WingOptions) {
    let mut last_subscribe = Instant::now();
    loop {
        loop {
            sleep(opts.heartbeat).await;
            if last_subscribe.elapsed() >= opts.subscribe_interval {
                send(&sock, subscribe()).await;
                last_subscribe = Instant::now();
            }
            send(&sock, who()).await;
            if shared.last_rx.lock().unwrap().elapsed() > opts.lost_after {
                break;
            }
        }
        *shared.health.lock().unwrap() = Health::Lost;
        shared.emit(DriverEvent::Health(Health::Lost));
        shared.log(LogLevel::Warn, "Lost contact with the console. Retrying.");
        let mut attempt = 0usize;
        loop {
            let notified = shared.rx_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            send(&sock, who()).await;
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
        send(&sock, subscribe()).await;
        last_subscribe = Instant::now();
        shared.query_all(None);
    }
}

/// The WING driver.
pub struct WingDriver {
    opts: WingOptions,
    shared: Option<Arc<Shared>>,
    tasks: Vec<JoinHandle<()>>,
    empty_tree: Arc<ParamTree>,
}

impl WingDriver {
    /// A new, unconnected driver.
    pub fn new(opts: WingOptions) -> Self {
        Self {
            opts,
            shared: None,
            tasks: Vec::new(),
            empty_tree: Arc::new(WingMap::new().build_tree(&HashMap::new())),
        }
    }

    fn shared(&self) -> Result<&Arc<Shared>> {
        self.shared.as_ref().ok_or(DriverError::NotConnected)
    }

    /// What the console reported at connect.
    pub fn info(&self) -> Option<WingInfo> {
        self.shared.as_ref().and_then(|s| s.info.lock().unwrap().clone())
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

impl Default for WingDriver {
    fn default() -> Self {
        Self::new(WingOptions::default())
    }
}

#[async_trait]
impl Driver for WingDriver {
    fn kind(&self) -> &'static str {
        "wing"
    }

    fn capabilities(&self) -> Capabilities {
        // Meters come over a separate native connection, not OSC: not offered yet.
        Capabilities {
            discovery: false,
            meters: false,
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

        let mut buf = vec![0u8; 65536];
        let mut info = None;
        for _ in 0..3 {
            send(&sock, who()).await;
            if let Ok(Ok(n)) = timeout(self.opts.connect_timeout, sock.recv(&mut buf)).await
                && let Ok((_, OscPacket::Message(m))) = rosc::decoder::decode_udp(&buf[..n])
                && m.addr == "/?"
                && let Some(OscType::String(s)) = m.args.first()
                && let Some(i) = WingInfo::parse(s)
            {
                info = Some(i);
                break;
            }
        }
        let Some(info) = info else {
            return Err(DriverError::NoResponse(cfg.address));
        };

        let (out_tx, out_rx) = mpsc::unbounded_channel();
        let map = WingMap::new();
        let tree = Arc::new(map.build_tree(&HashMap::new()));
        let shared = Arc::new(Shared {
            map,
            tree: RwLock::new(tree),
            values: Mutex::new(HashMap::new()),
            names: Mutex::new(HashMap::new()),
            info: Mutex::new(Some(info.clone())),
            sink,
            out: out_tx,
            pending: Mutex::new(0),
            last_rx: Mutex::new(Instant::now()),
            rx_notify: Notify::new(),
            health: Mutex::new(Health::Connected),
        });
        shared.log(
            LogLevel::Info,
            format!("Console {} model {} firmware {}", info.name, info.model, info.firmware),
        );
        let rate = cfg.max_messages_per_second.unwrap_or(self.opts.max_messages_per_second);
        self.tasks.push(tokio::spawn(recv_loop(sock.clone(), shared.clone())));
        self.tasks
            .push(tokio::spawn(send_loop(sock.clone(), shared.clone(), out_rx, rate)));
        send(&sock, subscribe()).await;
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
            Conv::SceneStep(action) => {
                // 0 makes NEXT and PREVIOUS step from the current scene (protocol document).
                s.enqueue(
                    "t index".into(),
                    OscMessage {
                        addr: SCENE_INDEX.into(),
                        args: vec![OscType::Int(0)],
                    },
                );
                s.enqueue(
                    format!("t {path}"),
                    OscMessage {
                        addr: SCENE_ACTION.into(),
                        args: vec![OscType::String(action.into())],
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

    async fn meters(&self, _req: MeterRequest) -> Result<()> {
        Err(DriverError::Unsupported("meters on the WING yet"))
    }
}

impl Drop for WingDriver {
    fn drop(&mut self) {
        for t in self.tasks.drain(..) {
            t.abort();
        }
    }
}
