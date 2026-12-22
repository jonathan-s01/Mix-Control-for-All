// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The dLive driver: a TCP connection carrying MIDI, with health checks, reconnect, refresh,
//! sets and changes made on the console.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use sb_driver_api::{
    Capabilities, DeviceConfig, Driver, DriverError, DriverEvent, EventSink, Health, LogLevel, MeterRequest,
    RefreshScope, Result, Source,
};
use sb_model::{ParamKind, ParamTree, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{Instant, interval, sleep, sleep_until, timeout};

use crate::map::{DliveMap, Kind, Layout, clean_name, db_from_wire, to_wire};
use crate::proto::{Get, Msg, Parser, encode_get, encode_msg, encode_scene};

/// Timing and pacing. Tests shorten them.
#[derive(Debug, Clone)]
pub struct DliveOptions {
    /// Base MIDI channel set in Utility, Control, MIDI, 1 to 12 (the document's own example
    /// uses 12). The strip types use this channel and the four after it.
    pub midi_channel: u8,
    /// How many of each strip to expose.
    pub layout: Layout,
    /// How often to ask for a value while connected, to prove the console is alive.
    pub heartbeat: Duration,
    /// Silence longer than this means the console is lost.
    pub lost_after: Duration,
    /// Reconnect backoff steps; the last one repeats.
    pub backoff: Vec<Duration>,
    /// How long to wait to connect and for the first answer.
    pub connect_timeout: Duration,
    /// Outgoing rate limit in messages per second. VERIFY: tune on hardware.
    pub max_messages_per_second: u32,
}

impl Default for DliveOptions {
    fn default() -> Self {
        Self {
            midi_channel: 12,
            layout: Layout::default(),
            heartbeat: Duration::from_secs(2),
            lost_after: Duration::from_secs(6),
            backoff: [1, 2, 5, 10].map(Duration::from_secs).to_vec(),
            connect_timeout: Duration::from_secs(3),
            max_messages_per_second: 200,
        }
    }
}

struct Outgoing {
    key: String,
    bytes: Vec<u8>,
}

struct Shared {
    map: DliveMap,
    tree: RwLock<Arc<ParamTree>>,
    names: Mutex<HashMap<String, String>>,
    values: Mutex<HashMap<String, Value>>,
    sink: EventSink,
    out: mpsc::UnboundedSender<Outgoing>,
    pending: Mutex<usize>,
    health: Mutex<Health>,
    channel: u8,
}

impl Shared {
    fn emit(&self, e: DriverEvent) {
        let _ = self.sink.send(e);
    }

    fn log(&self, level: LogLevel, msg: impl Into<String>) {
        self.emit(DriverEvent::Log(level, msg.into()));
    }

    fn enqueue(&self, key: String, bytes: Vec<u8>) {
        *self.pending.lock().unwrap() += 1;
        let _ = self.out.send(Outgoing { key, bytes });
    }

    fn midi(&self, off: u8) -> u8 {
        (self.channel + off) & 0x0F
    }

    fn query_all(&self, prefix: Option<&str>) {
        let tree = self.tree.read().unwrap().clone();
        let mut paths: Vec<String> = match prefix {
            Some(p) => tree.params_under(p).map(|d| d.path.clone()).collect(),
            None => tree.params().iter().map(|d| d.path.clone()).collect(),
        };
        // Main and faders first, then mutes, then names and sends.
        paths.sort_by_key(|p| read_order(p));
        for path in paths {
            let Some(b) = self.map.by_path(&path) else { continue };
            let what = match (b.kind, b.to) {
                (Kind::Fader, _) => Get::Fader,
                (Kind::Mute, _) => Get::Mute,
                (Kind::Name, _) => Get::Name,
                (Kind::SendLevel, Some((m, c))) => Get::SendLevel {
                    to_midi: self.midi(m),
                    to_ch: c,
                },
                (Kind::SendOn, Some((m, c))) => Get::SendOn {
                    to_midi: self.midi(m),
                    to_ch: c,
                },
                _ => continue,
            };
            self.enqueue(format!("q {path}"), encode_get(self.midi(b.midi), b.ch, what));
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

    fn off(&self, midi: u8) -> u8 {
        midi.wrapping_sub(self.channel) & 0x0F
    }

    fn handle(&self, m: Msg) {
        let (path, value) = match m {
            Msg::Fader { midi, ch, lv } => (
                self.map.path_for(self.off(midi), ch, None, Kind::Fader),
                Value::Number(db_from_wire(lv)),
            ),
            Msg::Mute { midi, ch, on } => (self.map.path_for(self.off(midi), ch, None, Kind::Mute), Value::Bool(on)),
            Msg::Name { midi, ch, text } => (
                self.map.path_for(self.off(midi), ch, None, Kind::Name),
                Value::Text(text.trim().to_string()),
            ),
            Msg::SendLevel {
                midi,
                ch,
                to_midi,
                to_ch,
                lv,
            } => (
                self.map
                    .path_for(self.off(midi), ch, Some((self.off(to_midi), to_ch)), Kind::SendLevel),
                Value::Number(db_from_wire(lv)),
            ),
            Msg::SendOn {
                midi,
                ch,
                to_midi,
                to_ch,
                on,
            } => (
                self.map
                    .path_for(self.off(midi), ch, Some((self.off(to_midi), to_ch)), Kind::SendOn),
                Value::Bool(on),
            ),
            Msg::Scene { .. } | Msg::Get { .. } => return,
        };
        if let Some(path) = path {
            let path = path.to_string();
            self.store(&path, value, Source::Device);
        }
    }
}

fn read_order(path: &str) -> u8 {
    match (
        path.starts_with("main/"),
        path.ends_with("/fader"),
        path.ends_with("/mute"),
        path.contains("/send/") || path.ends_with("/name"),
    ) {
        (true, _, _, _) => 0,
        (_, true, _, false) => 1,
        (_, _, true, _) => 2,
        (_, _, _, false) => 3,
        _ => 4,
    }
}

/// How one connection ended.
enum Ended {
    /// Nothing heard for too long, or the connection closed.
    Lost(String),
}

struct Queue {
    urgent: VecDeque<String>,
    bulk: VecDeque<String>,
    latest: HashMap<String, Vec<u8>>,
}

impl Queue {
    fn new() -> Self {
        Self {
            urgent: VecDeque::new(),
            bulk: VecDeque::new(),
            latest: HashMap::new(),
        }
    }

    fn accept(&mut self, o: Outgoing, shared: &Shared) {
        if self.latest.insert(o.key.clone(), o.bytes).is_some() {
            *shared.pending.lock().unwrap() -= 1; // coalesced: latest wins
        } else if o.key.starts_with("q ") {
            self.bulk.push_back(o.key);
        } else {
            self.urgent.push_back(o.key);
        }
    }

    fn is_empty(&self) -> bool {
        self.urgent.is_empty() && self.bulk.is_empty()
    }

    fn pop(&mut self) -> Option<Vec<u8>> {
        let key = self.urgent.pop_front().or_else(|| self.bulk.pop_front())?;
        self.latest.remove(&key)
    }

    fn clear(&mut self, shared: &Shared) {
        let n = self.latest.len();
        self.urgent.clear();
        self.bulk.clear();
        self.latest.clear();
        let mut p = shared.pending.lock().unwrap();
        *p = p.saturating_sub(n);
    }
}

async fn session(
    stream: TcpStream,
    shared: &Arc<Shared>,
    rx: &mut mpsc::UnboundedReceiver<Outgoing>,
    queue: &mut Queue,
    opts: &DliveOptions,
) -> Ended {
    let _ = stream.set_nodelay(true);
    let (mut rd, mut wr) = stream.into_split();
    let gap = Duration::from_secs_f64(1.0 / f64::from(opts.max_messages_per_second.max(1)));
    let mut parser = Parser::new();
    let mut buf = vec![0u8; 4096];
    let mut last_rx = Instant::now();
    let mut next_send = Instant::now();
    let mut beat = interval(opts.heartbeat);
    let alive = encode_get(shared.channel, 0, Get::Fader);
    loop {
        let has_work = !queue.is_empty();
        tokio::select! {
            r = rd.read(&mut buf) => match r {
                Ok(0) => return Ended::Lost("the console closed the connection".into()),
                Ok(n) => {
                    last_rx = Instant::now();
                    for e in parser.feed(&buf[..n]) {
                        shared.handle(e);
                    }
                }
                Err(e) => return Ended::Lost(e.to_string()),
            },
            o = rx.recv() => match o {
                Some(o) => {
                    queue.accept(o, shared);
                    while let Ok(o) = rx.try_recv() {
                        queue.accept(o, shared);
                    }
                }
                None => return Ended::Lost("stopped".into()),
            },
            _ = async { if has_work { sleep_until(next_send).await } else { std::future::pending::<()>().await } } => {
                if let Some(bytes) = queue.pop() {
                    let res = wr.write_all(&bytes).await;
                    *shared.pending.lock().unwrap() -= 1;
                    if let Err(e) = res {
                        return Ended::Lost(e.to_string());
                    }
                    let now = Instant::now();
                    next_send = next_send.max(now - gap) + gap;
                }
            }
            _ = beat.tick() => {
                if last_rx.elapsed() > opts.lost_after {
                    return Ended::Lost("no answer".into());
                }
                if wr.write_all(&alive).await.is_err() {
                    return Ended::Lost("write failed".into());
                }
            }
        }
    }
}

async fn connect_stream(addr: SocketAddr, opts: &DliveOptions) -> Option<TcpStream> {
    timeout(opts.connect_timeout, TcpStream::connect(addr)).await.ok()?.ok()
}

async fn supervise(
    first: TcpStream,
    addr: SocketAddr,
    shared: Arc<Shared>,
    mut rx: mpsc::UnboundedReceiver<Outgoing>,
    opts: DliveOptions,
) {
    let mut queue = Queue::new();
    let mut stream = Some(first);
    loop {
        if let Some(s) = stream.take() {
            let Ended::Lost(why) = session(s, &shared, &mut rx, &mut queue, &opts).await;
            if why == "stopped" {
                return;
            }
            // Sets queued while the console was away would be stale when it comes back.
            queue.clear(&shared);
            *shared.health.lock().unwrap() = Health::Lost;
            shared.emit(DriverEvent::Health(Health::Lost));
            shared.log(
                LogLevel::Warn,
                format!("Lost contact with the console ({why}). Retrying."),
            );
        }
        let mut attempt = 0usize;
        let s = loop {
            let wait = opts
                .backoff
                .get(attempt)
                .or(opts.backoff.last())
                .copied()
                .unwrap_or(Duration::from_secs(10));
            sleep(wait).await;
            attempt += 1;
            if let Some(s) = connect_stream(addr, &opts).await {
                break s;
            }
        };
        *shared.health.lock().unwrap() = Health::Connected;
        shared.emit(DriverEvent::Health(Health::Connected));
        shared.log(LogLevel::Info, "Reconnected to the console. Refreshing.");
        // Drain anything queued while we were away, then read everything again.
        while let Ok(o) = rx.try_recv() {
            drop(o);
            let mut p = shared.pending.lock().unwrap();
            *p = p.saturating_sub(1);
        }
        shared.query_all(None);
        stream = Some(s);
    }
}

/// The Allen and Heath SQ driver.
pub struct DliveDriver {
    opts: DliveOptions,
    shared: Option<Arc<Shared>>,
    task: Option<JoinHandle<()>>,
    empty_tree: Arc<ParamTree>,
}

impl DliveDriver {
    /// A new, unconnected driver.
    pub fn new(opts: DliveOptions) -> Self {
        Self {
            opts,
            shared: None,
            task: None,
            empty_tree: Arc::new(ParamTree::new()),
        }
    }

    fn shared(&self) -> Result<&Arc<Shared>> {
        self.shared.as_ref().ok_or(DriverError::NotConnected)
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

impl Default for DliveDriver {
    fn default() -> Self {
        Self::new(DliveOptions::default())
    }
}

#[async_trait]
impl Driver for DliveDriver {
    fn kind(&self) -> &'static str {
        "dlive"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            discovery: false,
            meters: false,
            scenes: true,
        }
    }

    async fn connect(&mut self, cfg: &DeviceConfig, sink: EventSink) -> Result<()> {
        self.disconnect().await?;
        let channel = self.opts.midi_channel.clamp(1, 12) - 1;
        let mut stream = connect_stream(cfg.address, &self.opts)
            .await
            .ok_or(DriverError::NoResponse(cfg.address))?;
        // The console must answer a get before we call it connected.
        stream.write_all(&encode_get(channel, 0, Get::Fader)).await?;
        let mut buf = [0u8; 256];
        let heard = timeout(self.opts.connect_timeout, async {
            let mut p = Parser::new();
            loop {
                let n = stream.read(&mut buf).await.ok()?;
                if n == 0 {
                    return None;
                }
                if p.feed(&buf[..n]).iter().any(|e| matches!(e, Msg::Fader { .. })) {
                    return Some(());
                }
            }
        })
        .await;
        if !matches!(heard, Ok(Some(()))) {
            return Err(DriverError::NoResponse(cfg.address));
        }
        let map = DliveMap::new(self.opts.layout);
        let tree = RwLock::new(Arc::new(map.build_tree(&HashMap::new())));
        let (out_tx, out_rx) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared {
            map,
            tree,
            names: Mutex::new(HashMap::new()),
            values: Mutex::new(HashMap::new()),
            sink,
            out: out_tx,
            pending: Mutex::new(0),
            health: Mutex::new(Health::Connected),
            channel,
        });
        shared.log(LogLevel::Info, "Connected to the console.");
        let rate = cfg.max_messages_per_second.unwrap_or(self.opts.max_messages_per_second);
        let mut opts = self.opts.clone();
        opts.max_messages_per_second = rate;
        self.task = Some(tokio::spawn(supervise(
            stream,
            cfg.address,
            shared.clone(),
            out_rx,
            opts,
        )));
        shared.emit(DriverEvent::Health(Health::Connected));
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
        let tree = s.tree.read().unwrap().clone();
        let def = tree.param(path).ok_or_else(|| DriverError::UnknownParam(path.into()))?;
        if def.readonly || def.kind == ParamKind::Trigger {
            return Err(DriverError::ReadOnly(def.name.clone()));
        }
        let b = s
            .map
            .by_path(path)
            .ok_or_else(|| DriverError::UnknownParam(path.into()))?;
        let midi = s.midi(b.midi);
        let msg = match (b.kind, &value) {
            (Kind::Name, Value::Text(t)) => {
                let t = clean_name(t);
                s.store(path, Value::Text(t.clone()), Source::Local);
                Msg::Name {
                    midi,
                    ch: b.ch,
                    text: t,
                }
            }
            (kind, _) => {
                let (wire, held) = to_wire(kind, &value).map_err(DriverError::BadValue)?;
                s.store(path, held, Source::Local);
                let to = b.to.map(|(m, c)| (s.midi(m), c));
                match (kind, to) {
                    (Kind::Fader, _) => Msg::Fader {
                        midi,
                        ch: b.ch,
                        lv: wire,
                    },
                    (Kind::Mute, _) => Msg::Mute {
                        midi,
                        ch: b.ch,
                        on: wire != 0,
                    },
                    (Kind::SendLevel, Some((to_midi, to_ch))) => Msg::SendLevel {
                        midi,
                        ch: b.ch,
                        to_midi,
                        to_ch,
                        lv: wire,
                    },
                    (Kind::SendOn, Some((to_midi, to_ch))) => Msg::SendOn {
                        midi,
                        ch: b.ch,
                        to_midi,
                        to_ch,
                        on: wire != 0,
                    },
                    _ => return Err(DriverError::BadValue(format!("{path} cannot be set."))),
                }
            }
        };
        s.enqueue(format!("s {path}"), encode_msg(&msg));
        Ok(())
    }

    async fn trigger(&self, path: &str) -> Result<()> {
        let s = self.shared()?;
        let b = s
            .map
            .by_path(path)
            .ok_or_else(|| DriverError::UnknownParam(path.into()))?;
        match b.kind {
            Kind::Scene(n) => {
                s.enqueue(format!("t {path}"), encode_scene(s.channel, n));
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
        Err(DriverError::Unsupported("meters on the dLive yet"))
    }
}

impl Drop for DliveDriver {
    fn drop(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
    }
}
