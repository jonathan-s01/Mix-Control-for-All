// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The Soundcraft driver: a WebSocket carrying `3:::` text lines, a state dump on connect,
//! keep-alive, reconnect, sets and changes made on other clients.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use sb_driver_api::{
    Capabilities, DeviceConfig, Driver, DriverError, DriverEvent, EventSink, Health, LogLevel, MeterRequest,
    RefreshScope, Result, Source,
};
use sb_model::{ParamKind, ParamTree, Value};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{Instant, interval, sleep, timeout};
use tokio_tungstenite::tungstenite::Message as Frame;
use tokio_tungstenite::{WebSocketStream, client_async};

use crate::map::{Conv, Schema, from_text, to_text};

type Ws = WebSocketStream<TcpStream>;

/// Timing. The keep-alive and reconnect times follow soundcraft-ui-connection; tests shorten them.
#[derive(Debug, Clone)]
pub struct SoundcraftOptions {
    /// How often to send `ALIVE`. The mixer closes the connection if these stop.
    pub keepalive: Duration,
    /// Silence longer than this means the mixer is lost.
    pub lost_after: Duration,
    /// Reconnect backoff steps; the last one repeats.
    pub backoff: Vec<Duration>,
    /// How long to wait to connect and for the state dump to start.
    pub connect_timeout: Duration,
    /// The dump is taken as complete when nothing arrives for this long.
    pub dump_settle: Duration,
    /// Minimum time between sets, so dragging a fader does not flood the mixer. VERIFY.
    pub min_gap: Duration,
    /// WebSocket path. The open source library uses the root.
    pub path: String,
}

impl Default for SoundcraftOptions {
    fn default() -> Self {
        Self {
            keepalive: Duration::from_secs(1),
            lost_after: Duration::from_secs(6),
            backoff: [2, 2, 5, 10].map(Duration::from_secs).to_vec(),
            connect_timeout: Duration::from_secs(5),
            dump_settle: Duration::from_millis(400),
            min_gap: Duration::from_millis(10),
            path: "/".into(),
        }
    }
}

struct Outgoing {
    key: String,
    line: String,
}

struct Shared {
    schema: Schema,
    tree: RwLock<Arc<ParamTree>>,
    values: Mutex<HashMap<String, Value>>,
    names: Mutex<HashMap<String, String>>,
    /// The mixer's mute group mask, kept so one group can change without touching the rest.
    mask: Mutex<i64>,
    sink: EventSink,
    out: mpsc::UnboundedSender<Outgoing>,
    pending: Mutex<usize>,
    health: Mutex<Health>,
}

impl Shared {
    fn emit(&self, e: DriverEvent) {
        let _ = self.sink.send(e);
    }

    fn log(&self, level: LogLevel, msg: impl Into<String>) {
        self.emit(DriverEvent::Log(level, msg.into()));
    }

    fn enqueue(&self, key: String, line: String) {
        *self.pending.lock().unwrap() += 1;
        let _ = self.out.send(Outgoing { key, line });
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
                let tree = self.schema.build_tree(&self.names.lock().unwrap());
                *self.tree.write().unwrap() = Arc::new(tree);
                self.emit(DriverEvent::TreeChanged);
            }
        }
    }

    /// Handles one line from the mixer (already without the `3:::` prefix).
    fn handle_line(&self, line: &str) {
        let mut parts = line.splitn(3, '^');
        let (Some(cmd), Some(key), Some(text)) = (parts.next(), parts.next(), parts.next()) else {
            return;
        };
        if cmd != "SETD" && cmd != "SETS" {
            return;
        }
        if key == "mgmask"
            && let Some(m) = crate::map::parse_number(text)
        {
            *self.mask.lock().unwrap() = m as i64;
        }
        for b in self.schema.by_key(key) {
            if let Some(v) = from_text(b.conv, text) {
                let path = b.path.clone();
                self.store(&path, v, Source::Device);
            }
        }
    }
}

/// Splits a frame into its lines, or nothing if it is not a `3:::` message.
fn lines(frame: &str) -> Vec<&str> {
    match frame.strip_prefix("3:::") {
        Some(rest) => rest
            .split('\n')
            .map(|l| l.trim_end_matches('\r'))
            .filter(|l| !l.is_empty())
            .collect(),
        None => Vec::new(),
    }
}

async fn dial(addr: SocketAddr, path: &str, wait: Duration) -> Option<Ws> {
    let stream = timeout(wait, TcpStream::connect(addr)).await.ok()?.ok()?;
    let url = format!("ws://{addr}{path}");
    timeout(wait, client_async(url, stream))
        .await
        .ok()?
        .ok()
        .map(|(ws, _)| ws)
}

/// Reads the state dump: lines until nothing arrives for `settle`. Returns every line.
async fn read_dump(ws: &mut Ws, opts: &SoundcraftOptions) -> Option<Vec<String>> {
    let mut all = Vec::new();
    let mut wait = opts.connect_timeout;
    loop {
        match timeout(wait, ws.next()).await {
            Ok(Some(Ok(Frame::Text(t)))) => {
                all.extend(lines(&t).into_iter().map(String::from));
                wait = opts.dump_settle;
            }
            Ok(Some(Ok(_))) => {}
            Ok(Some(Err(_)) | None) => return None,
            Err(_) => return if all.is_empty() { None } else { Some(all) },
        }
    }
}

async fn session(
    mut ws: Ws,
    shared: &Arc<Shared>,
    rx: &mut mpsc::UnboundedReceiver<Outgoing>,
    latest: &mut HashMap<String, String>,
    order: &mut Vec<String>,
    opts: &SoundcraftOptions,
) -> String {
    let mut beat = interval(opts.keepalive);
    let mut last_rx = Instant::now();
    let mut next_send = Instant::now();
    loop {
        let has_work = !order.is_empty();
        tokio::select! {
            f = ws.next() => match f {
                Some(Ok(Frame::Text(t))) => {
                    last_rx = Instant::now();
                    if t.as_str() == "2::" {
                        // A socket.io heartbeat: answer with the same line.
                        let _ = ws.send(Frame::Text("2::".into())).await;
                    }
                    for l in lines(&t) {
                        shared.handle_line(l);
                    }
                }
                Some(Ok(Frame::Close(_))) | None => return "the mixer closed the connection".into(),
                Some(Ok(_)) => last_rx = Instant::now(),
                Some(Err(e)) => return e.to_string(),
            },
            o = rx.recv() => match o {
                Some(o) => {
                    accept(o, latest, order, shared);
                    while let Ok(o) = rx.try_recv() {
                        accept(o, latest, order, shared);
                    }
                }
                None => return "stopped".into(),
            },
            _ = async { if has_work { tokio::time::sleep_until(next_send).await } else { std::future::pending::<()>().await } } => {
                let key = order.remove(0);
                if let Some(line) = latest.remove(&key) {
                    let res = ws.send(Frame::Text(format!("3:::{line}").into())).await;
                    *shared.pending.lock().unwrap() -= 1;
                    if let Err(e) = res {
                        return e.to_string();
                    }
                }
                next_send = Instant::now() + opts.min_gap;
            }
            _ = beat.tick() => {
                if last_rx.elapsed() > opts.lost_after {
                    return "no answer".into();
                }
                if ws.send(Frame::Text("3:::ALIVE".into())).await.is_err() {
                    return "write failed".into();
                }
            }
        }
    }
}

fn accept(o: Outgoing, latest: &mut HashMap<String, String>, order: &mut Vec<String>, shared: &Shared) {
    if latest.insert(o.key.clone(), o.line).is_some() {
        *shared.pending.lock().unwrap() -= 1; // coalesced: latest wins
    } else {
        order.push(o.key);
    }
}

async fn supervise(
    first: Ws,
    addr: SocketAddr,
    shared: Arc<Shared>,
    mut rx: mpsc::UnboundedReceiver<Outgoing>,
    opts: SoundcraftOptions,
) {
    let mut latest = HashMap::new();
    let mut order = Vec::new();
    let mut ws = Some(first);
    loop {
        if let Some(w) = ws.take() {
            let why = session(w, &shared, &mut rx, &mut latest, &mut order, &opts).await;
            if why == "stopped" {
                return;
            }
            // Sets queued while the mixer was away would be stale when it comes back.
            {
                let mut p = shared.pending.lock().unwrap();
                *p = p.saturating_sub(order.len());
            }
            latest.clear();
            order.clear();
            *shared.health.lock().unwrap() = Health::Lost;
            shared.emit(DriverEvent::Health(Health::Lost));
            shared.log(
                LogLevel::Warn,
                format!("Lost contact with the mixer ({why}). Retrying."),
            );
        }
        let mut attempt = 0usize;
        let mut w = loop {
            let wait = opts
                .backoff
                .get(attempt)
                .or(opts.backoff.last())
                .copied()
                .unwrap_or(Duration::from_secs(10));
            sleep(wait).await;
            attempt += 1;
            if let Some(w) = dial(addr, &opts.path, opts.connect_timeout).await {
                break w;
            }
        };
        // The mixer sends everything again on a new connection.
        if let Some(dump) = read_dump(&mut w, &opts).await {
            for l in dump {
                shared.handle_line(&l);
            }
        }
        *shared.health.lock().unwrap() = Health::Connected;
        shared.emit(DriverEvent::Health(Health::Connected));
        shared.log(LogLevel::Info, "Reconnected to the mixer.");
        ws = Some(w);
    }
}

/// The Soundcraft Ui driver.
pub struct SoundcraftDriver {
    opts: SoundcraftOptions,
    shared: Option<Arc<Shared>>,
    task: Option<JoinHandle<()>>,
    empty_tree: Arc<ParamTree>,
}

impl SoundcraftDriver {
    /// A new, unconnected driver.
    pub fn new(opts: SoundcraftOptions) -> Self {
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

    /// Waits until every queued set is sent, or until `max` passes. Returns true if it settled.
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

impl Default for SoundcraftDriver {
    fn default() -> Self {
        Self::new(SoundcraftOptions::default())
    }
}

#[async_trait]
impl Driver for SoundcraftDriver {
    fn kind(&self) -> &'static str {
        "soundcraft"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            discovery: false,
            meters: false,
            scenes: false,
        }
    }

    async fn connect(&mut self, cfg: &DeviceConfig, sink: EventSink) -> Result<()> {
        self.disconnect().await?;
        let mut ws = dial(cfg.address, &self.opts.path, self.opts.connect_timeout)
            .await
            .ok_or(DriverError::NoResponse(cfg.address))?;
        let dump = read_dump(&mut ws, &self.opts)
            .await
            .ok_or(DriverError::NoResponse(cfg.address))?;
        // The keys in the dump say what this mixer has.
        let keys: Vec<&str> = dump
            .iter()
            .filter_map(|l| {
                let mut p = l.splitn(3, '^');
                match (p.next(), p.next()) {
                    (Some("SETD" | "SETS"), Some(k)) => Some(k),
                    _ => None,
                }
            })
            .collect();
        let schema = Schema::from_keys(keys);
        if schema.is_empty() {
            return Err(DriverError::BadValue(
                "That device did not report any channels. Is it a Soundcraft Ui mixer?".into(),
            ));
        }
        let tree = Arc::new(schema.build_tree(&HashMap::new()));
        let (out_tx, out_rx) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared {
            schema,
            tree: RwLock::new(tree),
            values: Mutex::new(HashMap::new()),
            names: Mutex::new(HashMap::new()),
            mask: Mutex::new(0),
            sink,
            out: out_tx,
            pending: Mutex::new(0),
            health: Mutex::new(Health::Connected),
        });
        for l in &dump {
            shared.handle_line(l);
        }
        shared.log(LogLevel::Info, "Connected to the mixer.");
        self.task = Some(tokio::spawn(supervise(
            ws,
            cfg.address,
            shared.clone(),
            out_rx,
            self.opts.clone(),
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
        let tree = self.tree();
        let def = tree.param(path).ok_or_else(|| DriverError::UnknownParam(path.into()))?;
        if def.readonly || def.kind == ParamKind::Trigger {
            return Err(DriverError::ReadOnly(def.name.clone()));
        }
        let b = s
            .schema
            .by_path(path)
            .ok_or_else(|| DriverError::UnknownParam(path.into()))?;
        match (b.conv, &value) {
            (Conv::MuteGroup(bit), Value::Bool(on)) => {
                let mask = {
                    let mut m = s.mask.lock().unwrap();
                    *m = if *on { *m | (1 << bit) } else { *m & !(1 << bit) };
                    *m
                };
                s.store(path, value, Source::Local);
                s.enqueue("s mgmask".into(), format!("SETD^mgmask^{mask}"));
            }
            (conv, _) => {
                let (text, held) = to_text(conv, &value).map_err(DriverError::BadValue)?;
                s.store(path, held, Source::Local);
                let cmd = if conv == Conv::Name { "SETS" } else { "SETD" };
                s.enqueue(format!("s {}", b.key), format!("{cmd}^{}^{text}", b.key));
            }
        }
        Ok(())
    }

    async fn trigger(&self, path: &str) -> Result<()> {
        Err(DriverError::BadValue(format!("{path} is not an action.")))
    }

    async fn refresh(&self, _scope: RefreshScope) -> Result<()> {
        // The mixer pushes every change; there is nothing to ask for.
        Ok(())
    }

    async fn meters(&self, _req: MeterRequest) -> Result<()> {
        Err(DriverError::Unsupported("meters on the Soundcraft Ui yet"))
    }
}

impl Drop for SoundcraftDriver {
    fn drop(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
    }
}
