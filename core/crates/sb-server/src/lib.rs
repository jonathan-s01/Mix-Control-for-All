// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Switchboard server (spec sections 4.2 and 14): the engine plus a WebSocket listener,
//! pairing, snapshots and coalesced deltas.

pub mod clients;
mod dashboards;
#[cfg(feature = "streamdeck")]
pub mod deck_port;
pub mod drivers;
pub mod editor;
pub mod hardware;
#[cfg(feature = "midi")]
pub mod midi_port;
mod snapshots;

/// What a viewer is told when it tries to change something.
const VIEWER_REFUSAL: &str = "This device can only view. Ask an admin to change its role.";
pub mod speak;
pub mod surfaces;
pub mod web;
mod wizard;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sb_announce::{Announcement, Category, Priority, Target};
use sb_driver_api::{Health, Source};
use sb_engine::{Engine, EngineError, EngineEvent, Outcome};
use sb_model::{FormatOptions, ParamId, StepSize, speak_value};
use sb_sync::transport::{self, Connection};
use sb_sync::{
    Change, ChangeSource, DeviceInfo, HealthState, Message, NudgeSize, PROTOCOL_VERSION, Role, WireAnnouncement,
    compatible, now_ms, value_from_json, value_to_json,
};
use tokio::net::TcpListener;
use tokio::sync::broadcast::error::RecvError;

pub use clients::ClientStore;
pub use editor::{Editor, Files};

/// Deltas are sent at most this often per client (spec 14.4: up to 30 updates per second).
pub const DELTA_INTERVAL: Duration = Duration::from_millis(33);
/// Meter frames go to each client at most this often, carrying the peak since the last one.
pub const METER_INTERVAL: Duration = Duration::from_millis(100);

static NEXT_WATCHER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
/// Wrong pairing codes allowed per connection.
pub const PAIRING_ATTEMPTS: u32 = 5;
/// How long a pairing code is valid.
pub const PAIRING_TTL: Duration = Duration::from_secs(300);
/// How long a new connection may take to send its first message.
pub const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
/// Pairing codes shown across all connections within [`PAIRING_PROMPT_WINDOW`].
pub const PAIRING_PROMPTS: usize = 5;
/// The window for [`PAIRING_PROMPTS`].
pub const PAIRING_PROMPT_WINDOW: Duration = Duration::from_secs(60);
/// Wrong codes allowed across all connections within [`PAIRING_FAIL_WINDOW`].
pub const PAIRING_FAILS: usize = 10;
/// The window for [`PAIRING_FAILS`]. Once it is full, pairing is refused until it clears.
pub const PAIRING_FAIL_WINDOW: Duration = Duration::from_secs(300);

/// Server-wide limits on pairing, so one device on the network cannot flood the spoken codes
/// or keep guessing by reconnecting.
#[derive(Debug)]
struct PairingGuard {
    prompts: std::collections::VecDeque<Instant>,
    fails: std::collections::VecDeque<Instant>,
    max_prompts: usize,
    max_fails: usize,
}

impl PairingGuard {
    fn new() -> Self {
        Self {
            prompts: Default::default(),
            fails: Default::default(),
            max_prompts: PAIRING_PROMPTS,
            max_fails: PAIRING_FAILS,
        }
    }

    fn trim(q: &mut std::collections::VecDeque<Instant>, window: Duration) {
        while q.front().is_some_and(|t| t.elapsed() > window) {
            q.pop_front();
        }
    }

    /// Whether a new code may be shown now. Counts it if so.
    fn allow_prompt(&mut self) -> bool {
        Self::trim(&mut self.prompts, PAIRING_PROMPT_WINDOW);
        Self::trim(&mut self.fails, PAIRING_FAIL_WINDOW);
        if self.fails.len() >= self.max_fails || self.prompts.len() >= self.max_prompts {
            return false;
        }
        self.prompts.push_back(Instant::now());
        true
    }

    /// Counts a wrong code. Returns true once pairing is locked.
    fn fail(&mut self) -> bool {
        Self::trim(&mut self.fails, PAIRING_FAIL_WINDOW);
        self.fails.push_back(Instant::now());
        self.fails.len() >= self.max_fails
    }
}

/// Called with (device name, code) when a client needs pairing, so the server can show and
/// speak the code.
pub type PairingDisplay = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// Shared server state.
pub struct Server {
    /// The engine.
    pub engine: Arc<Engine>,
    /// Paired clients.
    pub clients: Arc<Mutex<ClientStore>>,
    /// Shown to users.
    pub server_name: String,
    /// The current config, sent on config_get.
    pub config: Arc<Mutex<serde_json::Value>>,
    pairing_display: PairingDisplay,
    fixed_code: Mutex<Option<String>>,
    pairing_guard: Mutex<PairingGuard>,
    /// Panel editing and the performance lock.
    pub editor: Mutex<Editor>,
    /// Messages for every connected client: config changes and lock state.
    notices: tokio::sync::broadcast::Sender<Message>,
    /// Shared dashboard variables.
    vars: Mutex<std::collections::BTreeMap<String, serde_json::Value>>,
    /// Folder of dashboard files that thin clients can open, beside the config file.
    dashboards_dir: Mutex<Option<std::path::PathBuf>>,
    /// Folder of saved whole-system snapshots, beside the config file.
    snapshots_dir: Mutex<Option<std::path::PathBuf>>,
    /// Dashboards loaded from the config, so surfaces can follow their components.
    dashboards: Mutex<Vec<sb_ui::Dashboard>>,
}

impl Server {
    /// A server around an engine.
    pub fn new(
        engine: Engine,
        clients: ClientStore,
        server_name: impl Into<String>,
        display: PairingDisplay,
    ) -> Arc<Self> {
        Arc::new(Self {
            engine: Arc::new(engine),
            clients: Arc::new(Mutex::new(clients)),
            server_name: server_name.into(),
            config: Arc::new(Mutex::new(serde_json::json!({}))),
            pairing_display: display,
            fixed_code: Mutex::new(None),
            pairing_guard: Mutex::new(PairingGuard::new()),
            editor: Mutex::new(Editor::default()),
            notices: tokio::sync::broadcast::channel(256).0,
            vars: Mutex::new(std::collections::BTreeMap::new()),
            dashboards_dir: Mutex::new(None),
            snapshots_dir: Mutex::new(None),
            dashboards: Mutex::new(Vec::new()),
        })
    }

    /// Saves panels, edit history and lock state to these files, loading any saved history
    /// and lock first. Without this, editing state lives in memory only.
    pub fn set_files(&self, files: Files) {
        if let Some(dir) = files.config.as_ref().and_then(|c| c.parent()) {
            *self.dashboards_dir.lock().unwrap() = Some(dir.join("dashboards"));
            *self.snapshots_dir.lock().unwrap() = Some(dir.join("snapshots"));
        }
        *self.editor.lock().unwrap() = Editor::open(files);
    }

    /// Messages for every client (config, lock and variable changes). Surfaces listen too.
    pub fn notices(&self) -> tokio::sync::broadcast::Receiver<Message> {
        self.notices.subscribe()
    }

    /// Gives surfaces these dashboards to follow components in. Returns a spoken problem for
    /// each one that is not valid JSON for a dashboard.
    pub fn set_dashboards_json(&self, files: &[String]) -> Vec<String> {
        let mut problems = Vec::new();
        let mut all = Vec::new();
        for (i, t) in files.iter().enumerate() {
            match serde_json::from_str::<sb_ui::Dashboard>(t) {
                Ok(d) => all.push(d),
                Err(e) => problems.push(format!("Dashboard {} is not valid: {e}", i + 1)),
            }
        }
        *self.dashboards.lock().unwrap() = all;
        problems
    }

    /// Reads dashboard files for surfaces mapped to components. Returns a spoken problem for
    /// each file that could not be read.
    pub fn load_dashboards(&self, paths: &[String]) -> Vec<String> {
        let mut problems = Vec::new();
        let mut all = Vec::new();
        for p in paths {
            match std::fs::read_to_string(p) {
                Ok(t) => match serde_json::from_str::<sb_ui::Dashboard>(&t) {
                    Ok(d) => all.push(d),
                    Err(e) => problems.push(format!("Dashboard file {p} is not valid: {e}")),
                },
                Err(e) => problems.push(format!("Dashboard file {p} could not be read: {e}")),
            }
        }
        *self.dashboards.lock().unwrap() = all;
        problems
    }

    /// Sets a shared dashboard variable and tells every client, if it changed. The value is
    /// text: a number, true or false, or words.
    pub fn set_var(&self, name: &str, value: &str) {
        let v = match value.trim() {
            "true" => serde_json::json!(true),
            "false" => serde_json::json!(false),
            t => t
                .parse::<f64>()
                .map_or_else(|_| serde_json::json!(value), |n| serde_json::json!(n)),
        };
        let changed = self.vars.lock().unwrap().insert(name.to_string(), v.clone()).as_ref() != Some(&v);
        if changed {
            self.notify(Message::Vars {
                values: std::collections::BTreeMap::from([(name.to_string(), v)]),
            });
        }
    }

    /// Changes how many codes may be shown and how many wrong codes are allowed within their
    /// windows. For tests.
    pub fn set_pairing_limits(&self, prompts: usize, fails: usize) {
        let mut g = self.pairing_guard.lock().unwrap();
        g.max_prompts = prompts;
        g.max_fails = fails;
    }

    fn notify(&self, m: Message) {
        let _ = self.notices.send(m);
    }

    /// Uses the same pairing code every time. For automated tests only: never on a real
    /// network.
    pub fn set_fixed_pairing_code(&self, code: Option<String>) {
        *self.fixed_code.lock().unwrap() = code;
    }

    /// Accepts connections forever.
    pub async fn serve(self: Arc<Self>, listener: TcpListener) {
        loop {
            let Ok((stream, peer)) = listener.accept().await else {
                continue;
            };
            let me = self.clone();
            tokio::spawn(async move {
                let Some(stream) = web::route(stream).await else { return };
                match transport::accept(stream).await {
                    Ok(conn) => me.handle(conn).await,
                    Err(e) => tracing::warn!("WebSocket handshake with {peer} failed: {e}"),
                }
            });
        }
    }

    fn server_id(&self) -> String {
        self.clients.lock().unwrap().server_id().to_string()
    }

    fn device_infos(&self, scope: &HashSet<String>) -> Vec<DeviceInfo> {
        self.engine
            .devices()
            .into_iter()
            .filter(|d| scope.is_empty() || scope.contains(&d.id))
            .map(|d| {
                let (model, firmware) = self.driver_info(&d.id);
                DeviceInfo {
                    id: d.id,
                    kind: d.kind,
                    name: d.name,
                    model,
                    firmware,
                    health: health(d.health),
                }
            })
            .collect()
    }

    fn driver_info(&self, _device: &str) -> (Option<String>, Option<String>) {
        // Driver-specific details arrive through a capability query in a later milestone.
        (None, None)
    }

    fn snapshot(&self, scope: &HashSet<String>) -> Message {
        let devices = self.device_infos(scope);
        let mut trees = BTreeMap::new();
        let mut values = BTreeMap::new();
        for d in &devices {
            if let Ok(t) = self.engine.tree(&d.id) {
                trees.insert(d.id.clone(), (*t).clone());
            }
            for (id, v) in self.engine.values(&d.id) {
                values.insert(id.to_string(), value_to_json(&v));
            }
        }
        Message::Snapshot {
            devices,
            trees,
            values,
            config: None,
        }
    }

    /// Runs one client connection to the end.
    pub async fn handle(self: Arc<Self>, mut conn: Connection) {
        let first = tokio::time::timeout(HELLO_TIMEOUT, conn.rx.recv()).await.ok().flatten();
        let Some(Ok(Message::Hello {
            protocol,
            client_id,
            device_name,
            token,
            ..
        })) = first
        else {
            let _ = conn.tx.send(Message::error(
                "expected_hello",
                "The first message must be hello.",
                None,
            ));
            return;
        };
        if !compatible(&protocol) {
            let _ = conn.tx.send(Message::error(
                "protocol_mismatch",
                format!(
                    "This server speaks protocol version {PROTOCOL_VERSION} and the app speaks {protocol}. Update whichever is older."
                ),
                None,
            ));
            return;
        }
        let known = token
            .as_deref()
            .and_then(|t| self.clients.lock().unwrap().check(t).map(|c| c.role));
        let role = match known {
            Some(r) => r,
            None => match self.pair(&mut conn, &client_id, &device_name).await {
                Some(r) => r,
                None => return,
            },
        };
        let _ = conn.tx.send(Message::Welcome {
            server_id: self.server_id(),
            protocol: PROTOCOL_VERSION.into(),
            role,
            config_rev: self.editor.lock().unwrap().rev,
        });
        tracing::info!("{device_name} connected as {role:?}");
        ClientSession {
            server: self.clone(),
            client_id: client_id.clone(),
            conn,
            role,
            scope: None,
            pending: BTreeMap::new(),
            own: HashMap::new(),
            watcher: NEXT_WATCHER.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            meters: None,
            meter_peaks: BTreeMap::new(),
            learning: false,
            dash: dashboards::DashSession::default(),
            wizard: None,
            started: Instant::now(),
        }
        .run()
        .await;
        tracing::info!("{device_name} disconnected");
    }

    /// Starts pairing a piece of hardware: shows a code to the people at the server and
    /// returns it, or says why not. The second value is true for the fixed test code.
    pub(crate) fn device_code(&self, name: &str) -> Result<(String, bool), &'static str> {
        let fixed = self.fixed_code.lock().unwrap().is_some();
        if !fixed && !self.pairing_guard.lock().unwrap().allow_prompt() {
            return Err("Too many pairing attempts. Wait a few minutes and try again.");
        }
        let code = self
            .fixed_code
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(clients::pairing_code);
        (self.pairing_display)(name, &code);
        Ok((code, fixed))
    }

    /// Counts a wrong code. True if too many wrong codes have locked pairing for a while.
    pub(crate) fn device_wrong_code(&self, fixed: bool) -> bool {
        !fixed && self.pairing_guard.lock().unwrap().fail()
    }

    /// Pairs hardware as an operator.
    pub(crate) fn device_paired(&self, id: &str, name: &str) -> std::io::Result<String> {
        self.clients
            .lock()
            .unwrap()
            .pair_as(id, name, Role::Operator)
            .map(|(t, _)| t)
    }

    /// The role of the paired client that holds this token, if the token belongs to `id`.
    pub(crate) fn device_token(&self, token: &str, id: &str) -> Option<Role> {
        let c = self.clients.lock().unwrap();
        c.check(token).filter(|p| p.client_id == id).map(|p| p.role)
    }

    async fn pair(&self, conn: &mut Connection, client_id: &str, device_name: &str) -> Option<Role> {
        // A fixed code exists only for automated tests, which pair again and again.
        let fixed = self.fixed_code.lock().unwrap().is_some();
        if !fixed && !self.pairing_guard.lock().unwrap().allow_prompt() {
            let _ = conn.tx.send(Message::error(
                "pairing_busy",
                "Too many pairing attempts. Wait a few minutes and try again.",
                None,
            ));
            return None;
        }
        let code = self
            .fixed_code
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(clients::pairing_code);
        (self.pairing_display)(device_name, &code);
        let _ = conn.tx.send(Message::PairingRequired {
            text: format!("Enter the 6-digit pairing code shown on {}.", self.server_name),
        });
        let started = Instant::now();
        let mut left = PAIRING_ATTEMPTS;
        while let Some(left_time) = PAIRING_TTL.checked_sub(started.elapsed()) {
            let Ok(Some(m)) = tokio::time::timeout(left_time, conn.rx.recv()).await else {
                break;
            };
            if started.elapsed() > PAIRING_TTL {
                let _ = conn.tx.send(Message::error(
                    "pairing_expired",
                    "The pairing code expired. Connect again for a new one.",
                    None,
                ));
                return None;
            }
            match m {
                Ok(Message::Pair { code: c }) if c.trim() == code => {
                    let paired = self.clients.lock().unwrap().pair(client_id, device_name);
                    return match paired {
                        Ok((token, role)) => {
                            let _ = conn.tx.send(Message::Paired { token, role });
                            Some(role)
                        }
                        Err(e) => {
                            let _ = conn.tx.send(Message::error(
                                "server_error",
                                format!("The server could not save the pairing: {e}"),
                                None,
                            ));
                            None
                        }
                    };
                }
                Ok(Message::Pair { .. }) => {
                    left -= 1;
                    let locked = !fixed && self.pairing_guard.lock().unwrap().fail();
                    if locked || left == 0 {
                        let _ = conn.tx.send(Message::error(
                            "pairing_failed",
                            "Too many wrong codes. Connect again for a new code.",
                            None,
                        ));
                        return None;
                    }
                    let tries = if left == 1 {
                        "1 try".to_string()
                    } else {
                        format!("{left} tries")
                    };
                    let _ = conn.tx.send(Message::error(
                        "bad_code",
                        format!("That code is not right. {tries} left."),
                        None,
                    ));
                }
                _ => {
                    let _ = conn.tx.send(Message::error(
                        "pairing_required",
                        "Pair first by sending the code.",
                        None,
                    ));
                }
            }
        }
        None
    }
}

fn health(h: Health) -> HealthState {
    match h {
        Health::Connected => HealthState::Connected,
        Health::Degraded => HealthState::Degraded,
        Health::Lost => HealthState::Lost,
    }
}

fn error_code(e: &EngineError) -> &'static str {
    match e {
        EngineError::UnknownDevice(_) | EngineError::UnknownParam(_) => "not_found",
        EngineError::NotSteppable(_) | EngineError::NoValue(_) => "bad_request",
        EngineError::Driver(_) => "device_error",
    }
}

struct ClientSession {
    server: Arc<Server>,
    /// The client's ID, for announcements aimed at one device.
    client_id: String,
    conn: Connection,
    role: Role,
    /// Device IDs this client subscribed to. `None` before subscribe; empty set means all.
    scope: Option<HashSet<String>>,
    pending: BTreeMap<String, Change>,
    /// This client's own recent sets, so the broadcast copy is not sent back to it.
    own: HashMap<String, (serde_json::Value, Instant)>,
    /// This client's ID as a meter watcher.
    watcher: u64,
    /// Device and path prefixes this client meters, if any.
    meters: Option<(String, Vec<String>)>,
    /// Peak per meter since the last frame sent.
    meter_peaks: BTreeMap<String, Option<f64>>,
    /// Learn mode: report the next parameter moved on a device.
    learning: bool,
    /// Rules of the dashboard this client is showing.
    dash: dashboards::DashSession,
    /// A surface setup in progress for this client.
    wizard: Option<sb_surface::wizard::Wizard>,
    /// For the rules' clock.
    started: Instant,
}

impl ClientSession {
    fn send(&self, m: Message) {
        let _ = self.conn.tx.send(m);
    }

    fn in_scope(&self, device: &str) -> bool {
        matches!(&self.scope, Some(s) if s.is_empty() || s.contains(device))
    }

    async fn run(mut self) {
        self.serve().await;
        if self.meters.is_some() {
            let _ = self.server.engine.watch_meters(self.watcher, None).await;
        }
    }

    async fn serve(&mut self) {
        let mut events = self.server.engine.subscribe();
        let mut notices = self.server.notices.subscribe();
        let mut tick = tokio::time::interval(DELTA_INTERVAL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut meter_tick = tokio::time::interval(METER_INTERVAL);
        meter_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                m = self.conn.rx.recv() => match m {
                    Some(Ok(m)) => self.on_message(m).await,
                    Some(Err(e)) => self.send(Message::error("bad_message", e, None)),
                    None => return,
                },
                e = events.recv() => match e {
                    Ok(e) => self.on_event(e),
                    Err(RecvError::Lagged(_)) => {
                        // Too far behind: start again from a fresh snapshot.
                        self.pending.clear();
                        if let Some(s) = &self.scope {
                            self.send(self.server.snapshot(s));
                        }
                    }
                    Err(RecvError::Closed) => return,
                },
                _ = tick.tick() => {
                    if !self.pending.is_empty() {
                        let changes = std::mem::take(&mut self.pending).into_values().collect();
                        self.send(Message::Delta { changes });
                    }
                }
                n = notices.recv() => {
                    if let Ok(n) = n && self.scope.is_some() {
                        self.send(n);
                    }
                }
                _ = meter_tick.tick() => {
                    if !self.meter_peaks.is_empty() {
                        let frames = std::mem::take(&mut self.meter_peaks)
                            .into_iter()
                            .map(|(param, db)| sb_sync::MeterFrame { param, db })
                            .collect();
                        self.send(Message::Meters { frames });
                    }
                }
            }
            if self.conn.tx.is_closed() {
                return;
            }
        }
    }

    fn on_event(&mut self, e: EngineEvent) {
        match e {
            EngineEvent::Value { id, value, source } => {
                if !self.in_scope(&id.device) {
                    return;
                }
                if self.learning && source == Source::Device {
                    self.learning = false;
                    let name = self
                        .server
                        .engine
                        .tree(&id.device)
                        .ok()
                        .and_then(|t| t.param(&id.path).map(|p| p.name.clone()))
                        .unwrap_or_else(|| id.to_string());
                    self.send(Message::Learned {
                        param: id.to_string(),
                        name: name.clone(),
                    });
                    self.say(format!("Learned {name}."));
                }
                let key = id.to_string();
                let json = value_to_json(&value);
                if let Some((v, at)) = self.own.get(&key)
                    && *v == json
                    && at.elapsed() < Duration::from_secs(1)
                {
                    self.own.remove(&key);
                    return;
                }
                let source = match source {
                    Source::Local => ChangeSource::Client,
                    Source::Device => ChangeSource::Device,
                };
                self.pending.insert(
                    key.clone(),
                    Change {
                        param: key,
                        value: json,
                        source,
                        ts: now_ms(),
                        txn: None,
                    },
                );
            }
            EngineEvent::TreeChanged { device } => {
                if self.in_scope(&device) {
                    let only: HashSet<String> = [device].into_iter().collect();
                    self.send(self.server.snapshot(&only));
                }
            }
            EngineEvent::Health { device, health: h } => {
                if self.in_scope(&device) {
                    self.send(Message::Health {
                        device,
                        state: health(h),
                    });
                }
            }
            EngineEvent::Meters { device, frame } => {
                let Some((want, prefixes)) = &self.meters else { return };
                if *want != device {
                    return;
                }
                for (path, db) in frame {
                    if !prefixes.is_empty()
                        && !prefixes
                            .iter()
                            .any(|p| path == *p || path.starts_with(&format!("{p}/")))
                    {
                        continue;
                    }
                    let e = self.meter_peaks.entry(format!("{device}:{path}")).or_insert(None);
                    *e = match (*e, db) {
                        (Some(a), Some(b)) => Some(a.max(b)),
                        (a, b) => a.or(b),
                    };
                }
            }
            EngineEvent::Announce(a) => {
                // Surfaces speak through their announcer only (spec 10.4). Users are not yet
                // tied to clients, so a user target reaches everyone.
                let mine = match &a.target {
                    Target::All | Target::User(_) => true,
                    Target::Client(c) => *c == self.client_id,
                    Target::ServerAudio => false,
                };
                if mine && self.scope.is_some() {
                    self.send(Message::Announce {
                        announcement: WireAnnouncement::from(&a),
                    });
                }
            }
        }
    }

    async fn watch_meters(&mut self, params: Vec<String>) {
        let want = if params.is_empty() {
            None
        } else {
            let mut device = None;
            let mut prefixes = Vec::new();
            for p in &params {
                let (d, path) = p.split_once(':').unwrap_or((p.as_str(), ""));
                if device.get_or_insert_with(|| d.to_string()) != d {
                    self.send(Message::error(
                        "bad_request",
                        "Meters can be watched on one device at a time.",
                        None,
                    ));
                    return;
                }
                if path.is_empty() {
                    prefixes.clear();
                    break;
                }
                prefixes.push(path.to_string());
            }
            device.map(|d| (d, prefixes))
        };
        match self.server.engine.watch_meters(self.watcher, want.clone()).await {
            Ok(()) => {
                self.meters = want;
                self.meter_peaks.clear();
            }
            Err(e) => self.send(Message::error(error_code(&e), e.to_string(), None)),
        }
    }

    fn say(&self, text: impl Into<String>) {
        let a = Announcement::new(text, Priority::Normal, Category::Action);
        self.send(Message::Announce {
            announcement: WireAnnouncement::from(&a),
        });
    }

    /// Refuses a change while the performance lock blocks it.
    fn lock_allows(&self, id: &ParamId, txn: &Option<String>) -> bool {
        let def = self
            .server
            .engine
            .tree(&id.device)
            .ok()
            .and_then(|t| t.param(&id.path).cloned());
        let lockable = def.as_ref().is_some_and(|d| d.dangerous == sb_model::Danger::Lockable);
        if self.server.editor.lock().unwrap().allows(&id.to_string(), lockable) {
            return true;
        }
        let name = def.map(|d| d.name).unwrap_or_else(|| id.to_string());
        self.send(Message::error(
            "locked",
            format!("The controls are locked, so {name} cannot be changed. Unlock to change it."),
            txn.clone(),
        ));
        false
    }

    fn is_admin(&self, what: &str) -> bool {
        if self.role != Role::Admin {
            self.send(Message::error(
                "forbidden",
                format!("Only an admin can {what}. Ask an admin to change this device's role."),
                None,
            ));
            return false;
        }
        true
    }

    fn edited(&self, r: Result<(u64, Vec<serde_json::Value>, String), (&'static str, String)>) {
        match r {
            Ok((rev, ops, spoken)) => {
                self.server.notify(Message::ConfigChanged { rev, ops });
                self.say(spoken);
            }
            Err((code, text)) => self.send(Message::error(code, text, None)),
        }
    }

    fn notify_lock(&self) {
        let (locked, allow) = self.server.editor.lock().unwrap().lock_state();
        self.server.notify(Message::LockState { locked, allow });
    }

    fn can_control(&self, txn: &Option<String>) -> bool {
        if self.role == Role::Viewer {
            self.send(Message::error("forbidden", VIEWER_REFUSAL, txn.clone()));
            return false;
        }
        true
    }

    fn parse_id(&self, param: &str, txn: &Option<String>) -> Option<ParamId> {
        match param.parse::<ParamId>() {
            Ok(id) => Some(id),
            Err(e) => {
                self.send(Message::error("bad_request", e.to_string(), txn.clone()));
                None
            }
        }
    }

    fn reply(&mut self, id: &ParamId, result: Result<Outcome, EngineError>, txn: Option<String>) {
        match result {
            Ok(Outcome::Done(Some(v))) => {
                let json = value_to_json(&v);
                self.own.insert(id.to_string(), (json.clone(), Instant::now()));
                self.pending.remove(&id.to_string());
                self.send(Message::Delta {
                    changes: vec![Change {
                        param: id.to_string(),
                        value: json,
                        source: ChangeSource::Client,
                        ts: now_ms(),
                        txn,
                    }],
                });
            }
            Ok(Outcome::Done(None)) => {
                // Triggers: confirm completion with an announcement to this client.
                let name = self
                    .server
                    .engine
                    .tree(&id.device)
                    .ok()
                    .and_then(|t| t.param(&id.path).map(|p| p.name.clone()))
                    .unwrap_or_else(|| id.to_string());
                let mut a = WireAnnouncement::from(&Announcement::new(
                    format!("{name}: done."),
                    Priority::Normal,
                    Category::Action,
                ));
                a.coalesce_key = txn;
                self.send(Message::Announce { announcement: a });
            }
            Ok(Outcome::NeedsConfirm { token, text }) => {
                self.send(Message::ConfirmRequired {
                    action: id.to_string(),
                    confirm_token: token,
                    text,
                    txn,
                });
            }
            Err(e) => self.send(Message::error(error_code(&e), e.to_string(), txn)),
        }
    }

    async fn on_message(&mut self, m: Message) {
        let engine = self.server.engine.clone();
        match m {
            Message::Subscribe { scopes } => {
                let s: HashSet<String> = scopes.into_iter().filter(|s| s != "*").collect();
                self.send(self.server.snapshot(&s));
                self.scope = Some(s);
                let (locked, allow) = self.server.editor.lock().unwrap().lock_state();
                if locked {
                    self.send(Message::LockState { locked, allow });
                }
                let values = self.server.vars.lock().unwrap().clone();
                if !values.is_empty() {
                    self.send(Message::Vars { values });
                }
            }
            Message::VarSet { name, value } => {
                if self.role == Role::Viewer {
                    self.send(Message::error(
                        "forbidden",
                        "Viewers cannot change shared variables.",
                        None,
                    ));
                    return;
                }
                let ok = !name.trim().is_empty()
                    && !name.contains([':', '{', '}', ' '])
                    && (value.is_number() || value.is_boolean() || value.is_string());
                if !ok {
                    self.send(Message::error(
                        "bad_request",
                        "A shared variable needs a name without spaces, braces or colons, and a value that is a number, true or false, or text.",
                        None,
                    ));
                    return;
                }
                let changed = {
                    let mut v = self.server.vars.lock().unwrap();
                    v.insert(name.clone(), value.clone()).as_ref() != Some(&value)
                };
                if changed {
                    self.server.notify(Message::Vars {
                        values: std::collections::BTreeMap::from([(name, value)]),
                    });
                }
            }
            Message::Set {
                param,
                value,
                txn,
                confirm_token,
            } => {
                if !self.can_control(&txn) {
                    return;
                }
                let Some(id) = self.parse_id(&param, &txn) else { return };
                if !self.lock_allows(&id, &txn) {
                    return;
                }
                let def = engine.tree(&id.device).ok().and_then(|t| t.param(&id.path).cloned());
                let Some(def) = def else {
                    self.send(Message::error(
                        "not_found",
                        format!("There is no parameter called {param}."),
                        txn,
                    ));
                    return;
                };
                let v = match value_from_json(&def, &value) {
                    Ok(v) => v,
                    Err(e) => {
                        self.send(Message::error("bad_value", e, txn));
                        return;
                    }
                };
                let r = engine.set(&id, v, confirm_token.as_deref()).await;
                self.reply(&id, r, txn);
            }
            Message::Nudge {
                param,
                steps,
                size,
                txn,
                confirm_token,
            } => {
                if !self.can_control(&txn) {
                    return;
                }
                let Some(id) = self.parse_id(&param, &txn) else { return };
                if !self.lock_allows(&id, &txn) {
                    return;
                }
                let size = match size {
                    Some(NudgeSize::Coarse) => StepSize::Coarse,
                    _ => StepSize::Fine,
                };
                let r = engine.nudge(&id, steps, size, confirm_token.as_deref()).await;
                self.reply(&id, r, txn);
            }
            Message::Trigger {
                param,
                action,
                confirm_token,
                txn,
            } => {
                if !self.can_control(&txn) {
                    return;
                }
                let Some(p) = param.or(action) else {
                    self.send(Message::error("bad_request", "Say which action to trigger.", txn));
                    return;
                };
                let Some(id) = self.parse_id(&p, &txn) else { return };
                if !self.lock_allows(&id, &txn) {
                    return;
                }
                let r = engine.trigger(&id, confirm_token.as_deref()).await;
                self.reply(&id, r, txn);
            }
            Message::Preview { param } => {
                let Some(id) = self.parse_id(&param, &None) else { return };
                let def = engine.tree(&id.device).ok().and_then(|t| t.param(&id.path).cloned());
                let text = match (def, engine.value(&id)) {
                    (Some(d), Some(v)) => format!("{}, {}", d.name, speak_value(&d, &v, FormatOptions::default())),
                    (Some(d), None) => format!("{}, value not known yet", d.name),
                    _ => format!("There is no parameter called {param}."),
                };
                let a = Announcement::new(text, Priority::Normal, Category::Preview).coalesce("preview");
                self.send(Message::Announce {
                    announcement: WireAnnouncement::from(&a),
                });
            }
            Message::WhereAmI { .. } => {
                let a = Announcement::new(
                    "No surfaces or layers are set up yet.",
                    Priority::Normal,
                    Category::Layer,
                );
                self.send(Message::Announce {
                    announcement: WireAnnouncement::from(&a),
                });
            }
            Message::ConfigGet => {
                let config = self.server.config.lock().unwrap().clone();
                let rev = self.server.editor.lock().unwrap().rev;
                self.send(Message::Config { config, rev });
            }
            Message::ConfigApply { ops, base_rev } => {
                if self.is_admin("edit panels") {
                    let r = {
                        let mut cfg = self.server.config.lock().unwrap();
                        self.server.editor.lock().unwrap().apply(&mut cfg, ops, base_rev)
                    };
                    self.edited(r);
                }
            }
            Message::Undo | Message::Redo => {
                if self.is_admin("edit panels") {
                    let redo = matches!(m, Message::Redo);
                    let r = {
                        let mut cfg = self.server.config.lock().unwrap();
                        self.server.editor.lock().unwrap().undo_redo(&mut cfg, redo)
                    };
                    self.edited(r);
                }
            }
            Message::Lock { pin, allow } => {
                if !self.can_control(&None) {
                    return;
                }
                let r = {
                    let cfg = self.server.config.lock().unwrap();
                    self.server.editor.lock().unwrap().lock(&cfg, &pin, allow)
                };
                match r {
                    Ok(text) => {
                        self.notify_lock();
                        self.say(text);
                    }
                    Err(e) => self.send(Message::error("bad_request", e, None)),
                }
            }
            Message::Unlock { pin } => {
                let r = self
                    .server
                    .editor
                    .lock()
                    .unwrap()
                    .unlock(&pin, self.role == Role::Admin);
                match r {
                    Ok(text) => {
                        self.notify_lock();
                        self.say(text);
                    }
                    Err(e) => self.send(Message::error("bad_pin", e, None)),
                }
            }
            Message::DashList => self.send(self.server.dash_items()),
            Message::WizardCmd { req, action, text } => {
                if self.role == Role::Viewer {
                    // Answer the request, so the app can say why instead of waiting.
                    self.send(Message::WizardReply {
                        req,
                        ok: false,
                        message: VIEWER_REFUSAL.into(),
                        question: String::new(),
                        options: vec![],
                        done: false,
                        mapping: String::new(),
                    });
                    return;
                }
                let reply = self.wizard_cmd(req, &action, &text);
                self.send(reply);
            }
            Message::DashGraph {
                req,
                device,
                strip,
                section,
            } => {
                let answer = self.server.dash_graph(req, &device, &strip, &section);
                self.send(answer);
            }
            Message::SnapshotCmd {
                req,
                action,
                name,
                scope,
            } => {
                if action != "list" && action != "plan" && self.role == Role::Viewer {
                    self.send(Message::SnapshotReply {
                        req,
                        ok: false,
                        text: VIEWER_REFUSAL.into(),
                        names: vec![],
                    });
                    return;
                }
                let reply = self.server.snapshot_cmd(req, &action, &name, scope).await;
                self.send(reply);
            }
            Message::DashEdit { req, action } => {
                let admin = self.role == Role::Admin;
                let answer = self.server.dash_edit(&mut self.dash, admin, req, &action);
                self.send(answer);
            }
            Message::DashView {
                req,
                source,
                theme,
                screen,
                view,
                variables,
                pages,
            } => {
                let now = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
                let answer = self.server.dash_view(
                    &mut self.dash,
                    req,
                    &source,
                    theme,
                    &screen,
                    &view,
                    &variables,
                    &pages,
                    now,
                );
                if let Message::DashResolved { effects, .. } = &answer {
                    for e in effects {
                        if e["kind"] == "announce"
                            && let Some(t) = e["value"].as_str()
                        {
                            self.say(t.to_string());
                        }
                    }
                }
                self.send(answer);
            }
            Message::Learn { on } => {
                self.learning = on;
                self.say(if on {
                    "Learn mode. Move a control on the device."
                } else {
                    "Learn mode off."
                });
            }
            Message::CapsUpdate { .. } => {}
            Message::MeterWatch { params } => self.watch_meters(params).await,
            Message::Hello { .. } | Message::Pair { .. } => {
                self.send(Message::error("bad_request", "Already connected.", None));
            }
            _ => self.send(Message::error(
                "bad_request",
                "Servers do not accept that message.",
                None,
            )),
        }
    }
}
