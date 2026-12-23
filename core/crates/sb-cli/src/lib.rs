// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! sb, the Switchboard text client (spec section 15).
//!
//! Output is plain text: one fact per line, no tables drawn with characters, no colour.
//! It can run the core locally and talk to a console directly, or connect to a Switchboard
//! server over the sync protocol.

pub mod state;

use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use sb_driver_api::{DeviceConfig, Driver, DriverEvent, Health, LogLevel, MeterRequest, RefreshScope, Source};
use sb_driver_mock::{MockX32, MockX32Options};
use sb_driver_x32::{X32Driver, X32Options};
use sb_model::{
    Danger, FormatOptions, ParamDef, ParamId, ParamKind, ParamTree, Role, StepSize, Value, parse_entry, speak_meter,
    speak_value, step_value,
};
use sb_sync::client::{ClientEvent, ClientOptions, Handshake, Pairing, Ready, Reply, SyncClient};
use sb_sync::{Caps, ChangeSource, DEFAULT_PORT, HealthState, Message, value_from_json, value_to_json};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::time::Instant;

/// Default X32 OSC port.
pub const X32_PORT: u16 = 10023;
/// How long a dangerous action waits for its confirmation (spec 12).
pub const CONFIRM_WINDOW: Duration = Duration::from_secs(3);

/// What a command asks the caller to do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Flow {
    /// Keep going.
    Continue,
    /// Stop the program.
    Quit,
}

struct Pending {
    path: String,
    action: Action,
    at: Instant,
    /// Server confirmation token, in server mode.
    token: Option<String>,
}

#[derive(Clone, PartialEq)]
enum Action {
    Set(Value),
    Trigger,
}

/// Something that happened, to report with [`Session::describe_event`].
#[derive(Debug, Clone, PartialEq)]
pub enum SessionEvent {
    /// From a local driver.
    Driver(DriverEvent),
    /// From a server.
    Remote(ClientEvent),
}

enum Backend {
    None,
    Local {
        driver: Box<X32Driver>,
        events: UnboundedReceiver<DriverEvent>,
    },
    Remote {
        client: SyncClient,
        events: UnboundedReceiver<ClientEvent>,
    },
}

/// A connection plus the user's settings.
pub struct Session {
    device_id: String,
    backend: Backend,
    mock: Option<MockX32>,
    fmt: FormatOptions,
    watches: Vec<String>,
    pending: Option<Pending>,
    pairing: Option<(Pairing, String)>,
    /// Skip confirmation for dangerous actions (the --yes flag). Local mode only: a server
    /// always asks.
    pub assume_yes: bool,
    opts: X32Options,
    state: state::StateFile,
    /// Events read while waiting for meters, handed out by `next_event` first.
    backlog: std::collections::VecDeque<SessionEvent>,
    /// A surface setup in progress: every line is an answer until it ends.
    wizard: Option<sb_surface::wizard::Wizard>,
}

/// Parses "192.168.1.50" or "host:port" into a socket address, with a default port.
pub fn parse_host_port(s: &str, default_port: u16) -> Result<SocketAddr, String> {
    let with_port = if s.contains(':') && !s.starts_with('[') && s.matches(':').count() == 1 {
        s.to_string()
    } else if s.parse::<std::net::Ipv6Addr>().is_ok() {
        format!("[{s}]:{default_port}")
    } else if s.contains("]:") {
        s.to_string()
    } else {
        format!("{s}:{default_port}")
    };
    with_port
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.next())
        .ok_or_else(|| format!("Could not find the address {s}."))
}

/// Parses an X32 address.
pub fn parse_host(s: &str) -> Result<SocketAddr, String> {
    parse_host_port(s, X32_PORT)
}

/// Turns a server address into a WebSocket URL.
pub fn server_url(s: &str) -> Result<String, String> {
    if s.starts_with("ws://") || s.starts_with("wss://") {
        return Ok(s.to_string());
    }
    let a = parse_host_port(s, DEFAULT_PORT)?;
    Ok(format!("ws://{a}"))
}

fn question_lines(w: &sb_surface::wizard::Wizard) -> Vec<String> {
    let Some(q) = w.question() else { return vec![] };
    let mut out = vec![q.text];
    out.extend(q.options.iter().enumerate().map(|(i, o)| format!("{}: {o}", i + 1)));
    out
}

const HELP: &[&str] = &[
    "Commands. ID means a parameter or group, like ch/01/fader or x32-main:ch/01.",
    "connect HOST: connect straight to an X32 at HOST, optionally with :PORT. connect mock starts a fake console.",
    "connect server HOST: connect to a Switchboard server. The first time, it asks for a pairing code.",
    "pair CODE: give the pairing code shown on the server.",
    "discover: look for Switchboard servers on the network.",
    "devices: list devices. use DEVICE: choose which device commands act on.",
    "info: device name, model, firmware and connection state.",
    "params: every parameter of the device in a compact text list, to paste into an AI that is writing a layout.",
    "ls [GROUP]: list groups and parameters. With no group, lists the top level.",
    "get ID: speak a value, or every value in a group.",
    "set ID VALUE: set a value, for example set ch/01/fader -6, set ch/01/pan L30, set ch/01/fader off.",
    "up ID [COUNT] and down ID [COUNT]: step by the fine step. Add coarse at the end for coarse steps.",
    "mute ID, unmute ID, solo ID, unsolo ID: ID can be a channel, like ch/01.",
    "watch [PREFIX]: report changes made elsewhere under PREFIX. unwatch stops all watches.",
    "scenes: list scenes with names. recall NUMBER: recall a scene.",
    "setup surface: a guided setup for a control surface, one question at a time.",
    "snapshot list, snapshot save NAME, snapshot plan NAME, snapshot recall NAME, snapshot delete NAME: whole-system snapshots, on a server.",
    "meter ID: speak a strip's peak level over the last second, for example meter ch/01.",
    "short on, short off: short spoken form, for example minus 12 instead of minus 12.5 dB.",
    "Panels, with a server: panels lists custom panels. panel ID reads one out, in order.",
    "templates lists templates. template ID [GROUP] makes a panel from one, for example template monitor-mix bus/03.",
    "copy NAME copies the device's automatic pages into a new custom panel called NAME.",
    "edit JSON applies one edit operation written as JSON. undo and redo step through edits.",
    "learn: the next control moved on the console is reported. Stop with learn off.",
    "lock PIN [ALLOW...]: performance lock. Only ALLOW (IDs, or panel:ID) keeps working. unlock PIN ends it.",
    "quit: leave.",
];

fn health_text(h: HealthState) -> &'static str {
    match h {
        HealthState::Connected => "connected",
        HealthState::Degraded => "unreliable",
        HealthState::Lost => "lost, retrying",
    }
}

impl Session {
    /// A session with no connection yet, keeping pairing tokens in `state`.
    pub fn new(device_id: impl Into<String>) -> Self {
        Self::with_state(device_id, state::StateFile::in_memory())
    }

    /// A session that keeps pairing tokens in the given state file.
    pub fn with_state(device_id: impl Into<String>, state: state::StateFile) -> Self {
        Self {
            device_id: device_id.into(),
            backend: Backend::None,
            mock: None,
            fmt: FormatOptions::default(),
            watches: Vec::new(),
            pending: None,
            pairing: None,
            assume_yes: false,
            opts: X32Options::default(),
            state,
            backlog: Default::default(),
            wizard: None,
        }
    }

    /// Overrides driver timing (tests use short timings).
    pub fn with_driver_options(mut self, opts: X32Options) -> Self {
        self.opts = opts;
        self
    }

    /// True when connected.
    pub fn connected(&self) -> bool {
        !matches!(self.backend, Backend::None)
    }

    /// True while a server is waiting for a pairing code.
    pub fn awaiting_pairing(&self) -> bool {
        self.pairing.is_some()
    }

    /// Starts an in-process fake console and returns its address.
    pub async fn start_mock(&mut self) -> Result<SocketAddr, String> {
        let m = MockX32::start(MockX32Options {
            demo_names: true,
            ..Default::default()
        })
        .await
        .map_err(|e| format!("Could not start the mock console: {e}"))?;
        let addr = m.addr();
        self.mock = Some(m);
        Ok(addr)
    }

    async fn disconnect(&mut self) {
        if let Backend::Local { driver, .. } = &mut self.backend {
            let _ = driver.disconnect().await;
        }
        self.backend = Backend::None;
        self.pairing = None;
        self.pending = None;
    }

    /// Connects straight to a console. With `load`, reads those values before returning.
    pub async fn connect(&mut self, addr: SocketAddr, load: Option<RefreshScope>) -> Vec<String> {
        self.disconnect().await;
        let mut out = Vec::new();
        let (tx, mut rx) = unbounded_channel();
        let mut d = X32Driver::new(self.opts.clone());
        let cfg = DeviceConfig {
            device_id: self.device_id.clone(),
            address: addr,
            max_messages_per_second: None,
        };
        if let Err(e) = d.connect(&cfg, tx).await {
            out.push(e.to_string());
            return out;
        }
        if let Some(i) = d.info() {
            out.push(format!(
                "Connected to {}, model {}, firmware {}.",
                i.name, i.model, i.firmware
            ));
        }
        if load.is_none() {
            // Even a single command should speak console names, so read just the names.
            let tree = d.tree();
            for p in tree
                .params()
                .iter()
                .filter(|p| p.path.ends_with("/name") && !p.path.starts_with("scene/"))
            {
                let _ = d.refresh(RefreshScope::Prefix(p.path.clone())).await;
            }
            d.wait_idle(Duration::from_millis(150), Duration::from_secs(10)).await;
        }
        if let Some(scope) = load {
            let all = scope == RefreshScope::All;
            let _ = d.refresh(scope).await;
            if all {
                out.push("Loading values.".into());
            }
            let ok = d.wait_idle(Duration::from_millis(300), Duration::from_secs(60)).await;
            if all {
                out.push(if ok {
                    format!("Loaded {} values.", d.loaded_count())
                } else {
                    format!("Still loading. {} values so far.", d.loaded_count())
                });
            }
        }
        // Values read while loading are not news; drop those events.
        while rx.try_recv().is_ok() {}
        self.backend = Backend::Local {
            driver: Box::new(d),
            events: rx,
        };
        out
    }

    /// Connects to a Switchboard server. If it needs pairing, the next `pair` command (or
    /// a line with just the code) finishes the connection.
    pub async fn connect_server(&mut self, url: &str) -> Vec<String> {
        self.disconnect().await;
        let opts = ClientOptions {
            url: url.to_string(),
            client_id: self.state.client_id().to_string(),
            device_name: self.state.device_name(),
            token: self.state.token(url),
            caps: Caps {
                screen_reader_active: None,
                tts_available: Some(false),
                platform: Some("cli".into()),
            },
        };
        match SyncClient::connect(opts).await {
            Ok(Handshake::Ready(r)) => self.ready(r, url),
            Ok(Handshake::NeedsPairing(p)) => {
                let text = format!("{} Type pair followed by the code.", p.text);
                self.pairing = Some((p, url.to_string()));
                vec![text]
            }
            Err(e) => vec![format!("Could not connect to the server: {e}")],
        }
    }

    /// Sends a pairing code.
    pub async fn pair(&mut self, code: &str) -> Vec<String> {
        let Some((p, url)) = self.pairing.take() else {
            return vec!["No server is waiting for a pairing code. Use connect server HOST first.".into()];
        };
        match p.pair(code).await {
            Ok(r) => {
                let mut out = vec![format!("Paired as {}.", role_text(r.client.role()))];
                out.extend(self.ready(r, &url));
                out
            }
            Err((Some(p), e)) => {
                self.pairing = Some((p, url));
                vec![e.to_string()]
            }
            Err((None, e)) => vec![e.to_string()],
        }
    }

    fn ready(&mut self, r: Ready, url: &str) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(t) = &r.new_token
            && let Err(e) = self.state.set_token(url, t)
        {
            out.push(format!(
                "Could not save the pairing, so you will need to pair again next time: {e}"
            ));
        }
        let devices = r.client.devices();
        out.push(format!(
            "Connected to the server. {} device{}.",
            devices.len(),
            if devices.len() == 1 { "" } else { "s" }
        ));
        if !devices.iter().any(|d| d.id == self.device_id)
            && let Some(d) = devices.first()
        {
            self.device_id = d.id.clone();
        }
        if let Some(d) = devices.iter().find(|d| d.id == self.device_id) {
            out.push(format!("Using {}, device ID {}.", d.name, d.id));
        } else {
            out.push("The server has no devices yet.".into());
        }
        self.backend = Backend::Remote {
            client: r.client,
            events: r.events,
        };
        out
    }

    /// Takes the next event, waiting for one. Never returns while not connected.
    pub async fn next_event(&mut self) -> Option<SessionEvent> {
        if let Some(e) = self.backlog.pop_front() {
            return Some(e);
        }
        match &mut self.backend {
            Backend::Local { events, .. } => events.recv().await.map(SessionEvent::Driver),
            Backend::Remote { events, .. } => events.recv().await.map(SessionEvent::Remote),
            Backend::None => std::future::pending().await,
        }
    }

    fn watched(&self, path: &str) -> bool {
        self.watches
            .iter()
            .any(|w| w.is_empty() || path == w || path.starts_with(&format!("{w}/")))
    }

    /// Lines to print for an event: connection changes and announcements always, and
    /// changes made elsewhere when watched.
    pub fn describe_event(&self, e: &SessionEvent) -> Vec<String> {
        match e {
            SessionEvent::Driver(e) => match e {
                DriverEvent::Health(Health::Lost) => vec!["Lost contact with the console. Retrying.".into()],
                DriverEvent::Health(Health::Degraded) => vec!["The console connection is unreliable.".into()],
                DriverEvent::Log(LogLevel::Info, m) if m.starts_with("Reconnected") => vec![m.clone()],
                DriverEvent::ValueChanged {
                    path,
                    value,
                    source: Source::Device,
                } if self.watched(path) => match self.tree().and_then(|t| t.param(path).cloned()) {
                    Some(def) => vec![self.line(&def, value)],
                    None => vec![],
                },
                _ => vec![],
            },
            SessionEvent::Remote(e) => match e {
                ClientEvent::Value { param, value, source } => {
                    let Ok(id) = param.parse::<ParamId>() else {
                        return vec![];
                    };
                    if id.device != self.device_id || !self.watched(&id.path) {
                        return vec![];
                    }
                    let Some(def) = self.tree().and_then(|t| t.param(&id.path).cloned()) else {
                        return vec![];
                    };
                    let Ok(v) = value_from_json(&def, value) else {
                        return vec![];
                    };
                    let line = self.line(&def, &v);
                    // Say who changed it only when it was not the console itself.
                    if *source == ChangeSource::Device {
                        vec![line]
                    } else {
                        vec![format!("{line}, from another app")]
                    }
                }
                ClientEvent::Announce(a) => vec![a.text.clone()],
                ClientEvent::Error(m) => vec![m.clone()],
                ClientEvent::Disconnected => vec!["The connection to the server closed.".into()],
                ClientEvent::Vars(_) => vec![],
                ClientEvent::Snapshot { text, .. } => vec![text.clone()],
                ClientEvent::Wizard(_) => vec![],
                ClientEvent::LockState { locked: true, .. } => vec!["The controls are locked.".into()],
                ClientEvent::LockState { locked: false, .. } => vec!["The controls are unlocked.".into()],
                ClientEvent::Learned { param, name } => vec![format!("Learned {name}: {param}")],
                ClientEvent::Health { .. }
                | ClientEvent::TreeChanged(_)
                | ClientEvent::Meters(_)
                | ClientEvent::Config { .. }
                | ClientEvent::ConfigChanged { .. } => vec![],
            },
        }
    }

    fn line(&self, def: &ParamDef, v: &Value) -> String {
        format!("{}: {}", def.name, speak_value(def, v, self.fmt))
    }

    /// Resolves user input to a path on the current device.
    fn resolve(&self, raw: &str) -> Result<String, String> {
        if raw.contains(':') {
            let id: ParamId = raw.parse().map_err(|e: sb_model::IdError| e.to_string())?;
            if id.device != self.device_id {
                return Err(format!(
                    "There is no device called {}. The device is {}.",
                    id.device, self.device_id
                ));
            }
            Ok(id.path)
        } else {
            Ok(raw.trim_matches('/').to_string())
        }
    }

    fn not_connected() -> String {
        "Not connected. Use connect HOST, connect server HOST, or connect mock.".to_string()
    }

    fn tree(&self) -> Option<Arc<ParamTree>> {
        match &self.backend {
            Backend::Local { driver, .. } => Some(driver.tree()),
            Backend::Remote { client, .. } => client.tree(&self.device_id),
            Backend::None => None,
        }
    }

    fn value(&self, path: &str) -> Option<Value> {
        match &self.backend {
            Backend::Local { driver, .. } => driver.value(path),
            Backend::Remote { client, .. } => {
                let tree = client.tree(&self.device_id)?;
                let def = tree.param(path)?;
                let j = client.value(&format!("{}:{path}", self.device_id))?;
                value_from_json(def, &j).ok()
            }
            Backend::None => None,
        }
    }

    /// Finds a parameter: the path itself, or a group's role parameter.
    fn param_or_role(&self, path: &str, role: Role) -> Result<ParamDef, String> {
        let tree = self.tree().ok_or_else(Self::not_connected)?;
        if let Some(p) = tree.param(path) {
            return Ok(p.clone());
        }
        if let Some(g) = tree.group(path) {
            if let Some(p) = g.roles.get(&role).and_then(|r| tree.param(r)) {
                return Ok(p.clone());
            }
            return Err(format!("{} has no {}.", g.name, format!("{role:?}").to_lowercase()));
        }
        Err(format!("There is nothing called {path}. Try ls."))
    }

    async fn apply(&mut self, def: &ParamDef, action: Action) -> Vec<String> {
        let repeat = matches!(&self.pending, Some(p) if p.path == def.path && p.action == action && p.at.elapsed() <= CONFIRM_WINDOW);
        let pending = self.pending.take();
        match &self.backend {
            Backend::None => vec![Self::not_connected()],
            Backend::Local { driver, .. } => {
                if def.dangerous == Danger::Confirm && !self.assume_yes && !repeat {
                    self.pending = Some(Pending {
                        path: def.path.clone(),
                        action,
                        at: Instant::now(),
                        token: None,
                    });
                    return vec![format!(
                        "{} needs confirmation. Repeat the command within 3 seconds to confirm.",
                        def.name
                    )];
                }
                match action {
                    Action::Set(v) => match driver.set(&def.path, v).await {
                        Ok(()) => vec![self.line(def, &driver.value(&def.path).unwrap_or(Value::Trigger))],
                        Err(e) => vec![e.to_string()],
                    },
                    Action::Trigger => match driver.trigger(&def.path).await {
                        Ok(()) => vec![format!("{}: done.", def.name)],
                        Err(e) => vec![e.to_string()],
                    },
                }
            }
            Backend::Remote { client, .. } => {
                let param = format!("{}:{}", self.device_id, def.path);
                let token = if repeat { pending.and_then(|p| p.token) } else { None };
                let reply = match &action {
                    Action::Set(v) => client.set(&param, value_to_json(v), token).await,
                    Action::Trigger => client.trigger(&param, token).await,
                };
                match reply {
                    Ok(Reply::Applied(j)) => match value_from_json(def, &j) {
                        Ok(v) => vec![self.line(def, &v)],
                        Err(_) => vec![format!("{}: done.", def.name)],
                    },
                    Ok(Reply::Done) => vec![format!("{}: done.", def.name)],
                    Ok(Reply::NeedsConfirm { token, text }) => {
                        self.pending = Some(Pending {
                            path: def.path.clone(),
                            action,
                            at: Instant::now(),
                            token: Some(token),
                        });
                        vec![format!("{text} Repeat the command within 3 seconds.")]
                    }
                    Err(e) => vec![e.to_string()],
                }
            }
        }
    }

    /// Reads values under `path` if any are missing (local one-shot use).
    async fn ensure_loaded(&self, path: &str) {
        let Backend::Local { driver: d, .. } = &self.backend else {
            return;
        };
        let tree = d.tree();
        let missing = tree
            .params_under(path)
            .any(|p| p.kind != ParamKind::Trigger && d.value(&p.path).is_none());
        if missing {
            let _ = d.refresh(RefreshScope::Prefix(path.to_string())).await;
            d.wait_idle(Duration::from_millis(200), Duration::from_secs(10)).await;
        }
    }

    /// Runs one command line and returns the lines to print.
    pub async fn run(&mut self, line: &str) -> (Flow, Vec<String>) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some((&cmd, args)) = words.split_first() else {
            return (Flow::Continue, vec![]);
        };
        let cmd = cmd.to_lowercase();
        // Accept "sb get ..." as typed from the spec examples.
        if cmd == "sb" {
            return Box::pin(self.run(&args.join(" "))).await;
        }
        if self.wizard.is_some() {
            return (Flow::Continue, self.wizard_line(line.trim()));
        }
        // While pairing, a line with only the code is the code.
        if self.pairing.is_some() && args.is_empty() && cmd.chars().all(|c| c.is_ascii_digit()) {
            return (Flow::Continue, self.pair(&cmd).await);
        }
        let out = match (cmd.as_str(), args) {
            ("help" | "?", _) => HELP.iter().map(|s| s.to_string()).collect(),
            ("quit" | "exit" | "q", _) => return (Flow::Quit, vec!["Goodbye.".into()]),
            ("connect", ["server", host]) => match server_url(host) {
                Ok(url) => self.connect_server(&url).await,
                Err(e) => vec![e],
            },
            ("connect", [host]) => {
                let addr = if host.eq_ignore_ascii_case("mock") { self.start_mock().await } else { parse_host(host) };
                match addr {
                    Ok(a) => self.connect(a, Some(RefreshScope::All)).await,
                    Err(e) => vec![e],
                }
            }
            ("connect", _) => vec!["Say what to connect to, for example connect 192.168.1.50, connect server 192.168.1.20, or connect mock.".into()],
            ("pair", code) if !code.is_empty() => self.pair(&code.join("")).await,
            ("discover", _) => discover(Duration::from_secs(3)).await,
            ("devices", _) => self.devices(),
            ("setup", ["surface"]) => self.start_wizard(),
            ("setup", _) => vec!["Say setup surface to be asked about a control surface, one question at a time.".into()],
            ("use", [dev]) => self.use_device(dev),
            ("info", _) => self.info(),
            ("short", [onoff]) => {
                self.fmt.short_form = onoff.eq_ignore_ascii_case("on");
                vec![format!("Short form {}.", if self.fmt.short_form { "on" } else { "off" })]
            }
            ("params", _) => match self.tree() {
                Some(t) => sb_model::param_list(&self.device_id, &t).lines().map(String::from).collect(),
                None => vec![Self::not_connected()],
            },
            ("ls", rest) => self.ls(rest.first().copied().unwrap_or("")).await,
            ("get", [id]) => self.get(id).await,
            ("set", [id, value @ ..]) if !value.is_empty() => {
                let text = value.join(" ");
                match self.resolve(id).and_then(|p| self.param_or_role(&p, Role::Fader)) {
                    Ok(def) => match parse_entry(&def, &text) {
                        Ok(v) => self.apply(&def, Action::Set(v)).await,
                        Err(e) => vec![e.to_string()],
                    },
                    Err(e) => vec![e],
                }
            }
            ("up" | "down", [id, rest @ ..]) => self.nudge(cmd == "up", id, rest).await,
            ("mute" | "unmute", [id]) => self.toggle(id, Role::Mute, cmd == "mute").await,
            ("solo" | "unsolo", [id]) => self.toggle(id, Role::Solo, cmd == "solo").await,
            ("watch", rest) => {
                let p = match rest.first() {
                    Some(id) => match self.resolve(id) {
                        Ok(p) => p,
                        Err(e) => return (Flow::Continue, vec![e]),
                    },
                    None => String::new(),
                };
                let what = if p.is_empty() { "everything".to_string() } else { p.clone() };
                self.watches.push(p);
                vec![format!("Watching {what}. Changes made elsewhere will be reported. Use unwatch to stop.")]
            }
            ("unwatch", _) => {
                self.watches.clear();
                vec!["Stopped watching.".into()]
            }
            ("meter", [id]) => self.meter(id).await,
            ("panels", _) => self.panels(None).await,
            ("panel", [id]) => self.panels(Some(id)).await,
            ("templates", _) => sb_panel::builtin()
                .iter()
                .map(|t| {
                    let args: Vec<String> = t.args.iter().map(|a| format!(" Needs a {}.", a.category)).collect();
                    format!("{}: {}. {}{}", t.id, t.name, t.description, args.join(""))
                })
                .collect(),
            ("template", [id, rest @ ..]) => self.template(id, rest).await,
            ("copy", name) if !name.is_empty() => {
                let name = name.join(" ");
                match self.tree() {
                    Some(t) => {
                        let p = sb_panel::auto_panel(&t, &self.device_id, &name);
                        self.edit(vec![sb_panel::Op::AddPanel { panel: p, index: None }]).await
                    }
                    None => vec![Self::not_connected()],
                }
            }
            ("edit", json) if !json.is_empty() => match serde_json::from_str::<sb_panel::Op>(&json.join(" ")) {
                Ok(op) => self.edit(vec![op]).await,
                Err(e) => vec![format!("That edit is not understood. {e}")],
            },
            ("undo", _) => self.remote_send(Message::Undo),
            ("redo", _) => self.remote_send(Message::Redo),
            ("learn", [off]) if off.eq_ignore_ascii_case("off") => self.remote_send(Message::Learn { on: false }),
            ("learn", _) => self.remote_send(Message::Learn { on: true }),
            ("lock", [pin, allow @ ..]) => {
                let allow = allow
                    .iter()
                    .map(|a| {
                        if a.starts_with("panel:") || a.contains(':') {
                            a.to_string()
                        } else {
                            format!("{}:{a}", self.device_id)
                        }
                    })
                    .collect();
                self.remote_send(Message::Lock {
                    pin: pin.to_string(),
                    allow,
                })
            }
            ("snapshot", [action @ ("list" | "save" | "plan" | "recall" | "delete"), name @ ..]) => {
                self.remote_send(Message::SnapshotCmd {
                    req: 0,
                    action: action.to_string(),
                    name: name.join(" "),
                    scope: None,
                })
            }
            ("snapshot", _) => vec!["Say list, save, plan, recall or delete, then the snapshot name.".into()],
            ("unlock", pin) => self.remote_send(Message::Unlock { pin: pin.join("") }),
            ("meter", _) => vec!["Say which strip, for example meter ch/01.".into()],
            ("scenes", _) => self.scenes().await,
            ("recall", [n]) => match n.parse::<u32>() {
                Ok(n) => match self.param_or_role(&format!("scene/{n:03}/recall"), Role::Fader) {
                    Ok(def) => self.apply(&def, Action::Trigger).await,
                    Err(_) => vec![format!("There is no scene {n}.")],
                },
                Err(_) => vec!["Give a scene number, for example recall 3.".into()],
            },
            _ => vec![format!("I don't know the command {line}. Type help for the list.")],
        };
        (Flow::Continue, out)
    }

    fn remote_send(&self, m: Message) -> Vec<String> {
        match &self.backend {
            Backend::Remote { client, .. } => match client.send(m) {
                Ok(()) => vec![],
                Err(e) => vec![e.to_string()],
            },
            _ => vec!["Panels, learn mode and the lock need a server. Use connect server HOST.".into()],
        }
    }

    /// Waits up to 3 seconds for an event that `want` picks, keeping others for later.
    async fn wait_for(&mut self, want: impl Fn(&ClientEvent) -> bool) -> Option<ClientEvent> {
        let Backend::Remote { events, .. } = &mut self.backend else {
            return None;
        };
        let end = tokio::time::Instant::now() + Duration::from_secs(3);
        while let Ok(Some(e)) = tokio::time::timeout_at(end, events.recv()).await {
            if want(&e) {
                return Some(e);
            }
            self.backlog.push_back(SessionEvent::Remote(e));
        }
        None
    }

    async fn config(&mut self) -> Result<(serde_json::Value, u64), String> {
        if let Some(v) = self.remote_send(Message::ConfigGet).pop() {
            return Err(v);
        }
        match self.wait_for(|e| matches!(e, ClientEvent::Config { .. })).await {
            Some(ClientEvent::Config { config, rev }) => Ok((config, rev)),
            _ => Err("The server did not send its config.".into()),
        }
    }

    /// Applies edits and waits for the server's spoken result.
    async fn edit(&mut self, ops: Vec<sb_panel::Op>) -> Vec<String> {
        let rev = match self.config().await {
            Ok((_, rev)) => rev,
            Err(e) => return vec![e],
        };
        let ops = ops.iter().filter_map(|o| serde_json::to_value(o).ok()).collect();
        if let Some(e) = self.remote_send(Message::ConfigApply { ops, base_rev: rev }).pop() {
            return vec![e];
        }
        match self
            .wait_for(|e| matches!(e, ClientEvent::Announce(_) | ClientEvent::Error(_)))
            .await
        {
            Some(ClientEvent::Announce(a)) => vec![a.text],
            Some(ClientEvent::Error(e)) => vec![e],
            _ => vec!["The server did not answer.".into()],
        }
    }

    async fn panels(&mut self, which: Option<&str>) -> Vec<String> {
        let config = match self.config().await {
            Ok((c, _)) => c,
            Err(e) => return vec![e],
        };
        let panels: Vec<sb_panel::Panel> = config
            .get("panels")
            .and_then(|p| serde_json::from_value(p.clone()).ok())
            .unwrap_or_default();
        match which {
            None if panels.is_empty() => {
                vec!["There are no custom panels yet. Use templates, or copy NAME to start one.".into()]
            }
            None => panels
                .iter()
                .map(|p| {
                    let controls: usize = p.pages.iter().flat_map(|g| &g.sections).map(|s| s.controls.len()).sum();
                    format!("{}: {}, {} pages, {} controls", p.id, p.name, p.pages.len(), controls)
                })
                .collect(),
            Some(id) => match panels.iter().find(|p| p.id == id) {
                None => vec![format!("There is no panel called {id}.")],
                Some(p) => {
                    let mut out = vec![p.name.clone()];
                    for page in &p.pages {
                        out.push(format!("Page {}, ID {}", page.title, page.id));
                        for s in &page.sections {
                            out.push(format!("Section {}, ID {}", s.title, s.id));
                            for c in &s.controls {
                                out.push(format!(
                                    "{}, {:?}, ID {}, controls {}",
                                    c.title(),
                                    c.kind,
                                    c.id,
                                    c.binding.targets.join(" and ")
                                ));
                            }
                        }
                    }
                    out
                }
            },
        }
    }

    async fn template(&mut self, id: &str, rest: &[&str]) -> Vec<String> {
        let Some(t) = sb_panel::builtin().into_iter().find(|t| t.id == id) else {
            return vec![format!(
                "There is no template called {id}. Type templates for the list."
            )];
        };
        let Some(tree) = self.tree() else {
            return vec![Self::not_connected()];
        };
        let args = t
            .args
            .iter()
            .zip(rest.iter())
            .map(|(a, v)| (a.name.clone(), v.to_string()))
            .collect();
        match sb_panel::instantiate(&t, &tree, &self.device_id, &args) {
            Ok(p) => self.edit(vec![sb_panel::Op::AddPanel { panel: p, index: None }]).await,
            Err(e) => vec![e],
        }
    }

    /// Speaks a strip's peak over about one second (spec 7.4).
    async fn meter(&mut self, raw: &str) -> Vec<String> {
        let path = match self.resolve(raw) {
            Ok(p) => p,
            Err(e) => return vec![e],
        };
        // A meter belongs to a strip: the first two parts of the path, such as ch/01.
        let group: String = path.split('/').take(2).collect::<Vec<_>>().join("/");
        let name = self
            .tree()
            .and_then(|t| t.group(&group).map(|g| g.name.clone()))
            .unwrap_or_else(|| group.clone());
        let window = Duration::from_millis(1000);
        let peak = match &mut self.backend {
            Backend::None => return vec![Self::not_connected()],
            Backend::Local { driver, events } => {
                if let Err(e) = driver.meters(MeterRequest::Start(vec![group.clone()])).await {
                    return vec![e.to_string()];
                }
                let end = tokio::time::Instant::now() + window + Duration::from_millis(150);
                let mut any = false;
                let mut peak: Option<f64> = None;
                while let Ok(Some(e)) = tokio::time::timeout_at(end, events.recv()).await {
                    match e {
                        DriverEvent::MeterFrame(f) => {
                            for (p, db) in f {
                                if p == group {
                                    any = true;
                                    peak = match (peak, db) {
                                        (Some(a), Some(b)) => Some(a.max(b)),
                                        (a, b) => a.or(b),
                                    };
                                }
                            }
                        }
                        other => self.backlog.push_back(SessionEvent::Driver(other)),
                    }
                }
                let _ = driver.meters(MeterRequest::Stop).await;
                any.then_some(peak)
            }
            Backend::Remote { client, .. } => {
                let id = format!("{}:{group}", self.device_id);
                if let Err(e) = client.watch_meters(vec![id.clone()]) {
                    return vec![e.to_string()];
                }
                tokio::time::sleep(window + Duration::from_millis(250)).await;
                let peak = client.meter_peak(&id, window);
                let _ = client.watch_meters(vec![]);
                peak
            }
        };
        match peak {
            Some(p) => vec![speak_meter(&name, p)],
            None => vec![format!("No meter readings arrived for {name}.")],
        }
    }

    fn start_wizard(&mut self) -> Vec<String> {
        let devices = match &self.backend {
            Backend::Remote { client, .. } => client
                .devices()
                .iter()
                .map(|d| (d.id.clone(), d.name.clone()))
                .collect(),
            Backend::Local { .. } => vec![(self.device_id.clone(), self.device_id.clone())],
            Backend::None => return vec![Self::not_connected()],
        };
        let w = sb_surface::wizard::Wizard::new(devices, Vec::new());
        let mut out = vec!["Surface setup. Type back to go back, or cancel to stop.".to_string()];
        out.extend(question_lines(&w));
        self.wizard = Some(w);
        out
    }

    fn wizard_line(&mut self, line: &str) -> Vec<String> {
        let Some(w) = &mut self.wizard else { return vec![] };
        match line.to_lowercase().as_str() {
            "cancel" => {
                self.wizard = None;
                return vec!["Setup cancelled.".into()];
            }
            "back" => {
                if !w.back() {
                    return vec!["This is the first question.".into()];
                }
            }
            _ => {
                if let Err(e) = w.answer(line) {
                    let mut out = vec![e];
                    out.extend(question_lines(w));
                    return out;
                }
            }
        }
        if let Some(c) = w.finish() {
            self.wizard = None;
            return match sb_surface::text::to_text(&c) {
                Ok(t) => {
                    let mut out = vec![
                        "Done. Save these lines to a file and add it to the server config as a mapping file:"
                            .to_string(),
                    ];
                    out.extend(t.lines().map(String::from));
                    out
                }
                Err(_) => {
                    let mut out = vec!["Done. Add this to the surfaces list in the server config:".to_string()];
                    out.extend(
                        serde_json::to_string_pretty(&c)
                            .unwrap_or_default()
                            .lines()
                            .map(String::from),
                    );
                    out
                }
            };
        }
        question_lines(w)
    }

    fn devices(&self) -> Vec<String> {
        match &self.backend {
            Backend::Remote { client, .. } => {
                let mut out: Vec<String> = client
                    .devices()
                    .iter()
                    .map(|d| format!("{}: {}, {}", d.id, d.name, health_text(d.health)))
                    .collect();
                if out.is_empty() {
                    out.push("The server has no devices.".into());
                }
                out
            }
            Backend::Local { .. } => vec![format!("{}: connected directly", self.device_id)],
            Backend::None => vec![Self::not_connected()],
        }
    }

    fn use_device(&mut self, dev: &str) -> Vec<String> {
        match &self.backend {
            Backend::Remote { client, .. } => match client.devices().iter().find(|d| d.id == dev) {
                Some(d) => {
                    self.device_id = d.id.clone();
                    vec![format!("Using {}.", d.name)]
                }
                None => vec![format!("There is no device called {dev}. Type devices for the list.")],
            },
            _ => vec!["Choosing a device works when connected to a server.".into()],
        }
    }

    fn info(&self) -> Vec<String> {
        let mut out = Vec::new();
        match &self.backend {
            Backend::None => return vec!["Not connected.".into()],
            Backend::Local { driver: d, .. } => {
                if let Some(i) = d.info() {
                    out.push(format!("Name: {}", i.name));
                    out.push(format!("Model: {}", i.model));
                    out.push(format!("Firmware: {}", i.firmware));
                }
                out.push(format!("Device ID: {}", self.device_id));
                let state = match d.health() {
                    Some(Health::Connected) => "connected",
                    Some(Health::Degraded) => "unreliable",
                    Some(Health::Lost) => "lost, retrying",
                    None => "not connected",
                };
                out.push(format!("Connection: {state}"));
                out.push(format!("Values loaded: {}", d.loaded_count()));
            }
            Backend::Remote { client, .. } => {
                out.push(format!("Server ID: {}", client.server_id()));
                out.push(format!("Role: {}", role_text(client.role())));
                if let Some(d) = client.devices().iter().find(|d| d.id == self.device_id) {
                    out.push(format!("Device: {}", d.name));
                    out.push(format!("Device ID: {}", d.id));
                    out.push(format!("Connection: {}", health_text(d.health)));
                }
                out.push(format!("Values loaded: {}", client.value_count()));
            }
        }
        out
    }

    async fn ls(&self, raw: &str) -> Vec<String> {
        let path = match self.resolve(raw) {
            Ok(p) => p,
            Err(e) => return vec![e],
        };
        let Some(tree) = self.tree() else {
            return vec![Self::not_connected()];
        };
        let parent = if path.is_empty() { None } else { Some(path.as_str()) };
        if parent.is_some() && tree.group(&path).is_none() && tree.param(&path).is_none() {
            return vec![format!("There is nothing called {path}. Try ls.")];
        }
        self.ensure_loaded(&path).await;
        let mut out: Vec<String> = tree
            .children(parent)
            .map(|g| format!("{}: {}", g.path, g.name))
            .collect();
        for p in tree.params().iter().filter(|p| p.group == path || p.path == path) {
            out.push(match self.value(&p.path) {
                Some(v) if p.kind != ParamKind::Trigger => format!("{}: {}", p.path, self.line(p, &v)),
                _ => format!("{}: {}", p.path, p.name),
            });
        }
        if out.is_empty() {
            out.push("Nothing here.".into());
        }
        out
    }

    async fn get(&self, raw: &str) -> Vec<String> {
        let path = match self.resolve(raw) {
            Ok(p) => p,
            Err(e) => return vec![e],
        };
        if self.tree().is_none() {
            return vec![Self::not_connected()];
        }
        self.ensure_loaded(&path).await;
        let tree = self.tree().expect("connected");
        if let Some(p) = tree.param(&path) {
            return vec![match self.value(&path) {
                Some(v) => self.line(p, &v),
                None => format!("{}: unknown. The device did not answer.", p.name),
            }];
        }
        if tree.group(&path).is_some() {
            let out: Vec<String> = tree
                .params()
                .iter()
                .filter(|p| p.group == path && p.kind != ParamKind::Trigger)
                .map(|p| match self.value(&p.path) {
                    Some(v) => self.line(p, &v),
                    None => format!("{}: unknown", p.name),
                })
                .collect();
            if !out.is_empty() {
                return out;
            }
            return vec![format!("{path} is a group. Use ls {path} to see what is in it.")];
        }
        vec![format!("There is nothing called {path}. Try ls.")]
    }

    async fn nudge(&mut self, up: bool, raw: &str, rest: &[&str]) -> Vec<String> {
        let mut count: i32 = 1;
        let mut size = StepSize::Fine;
        for w in rest {
            if w.eq_ignore_ascii_case("coarse") {
                size = StepSize::Coarse;
            } else if let Ok(n) = w.parse::<i32>() {
                count = n.clamp(1, 1000);
            }
        }
        let steps = if up { count } else { -count };
        let def = match self.resolve(raw).and_then(|p| self.param_or_role(&p, Role::Fader)) {
            Ok(d) => d,
            Err(e) => return vec![e],
        };
        self.ensure_loaded(&def.path).await;
        let Some(cur) = self.value(&def.path) else {
            return vec![format!("{}: the current value is not known yet.", def.name)];
        };
        match step_value(&def, &cur, steps, size) {
            Some(v) => self.apply(&def, Action::Set(v)).await,
            None => vec![format!("{} cannot be stepped.", def.name)],
        }
    }

    async fn toggle(&mut self, raw: &str, role: Role, on: bool) -> Vec<String> {
        match self.resolve(raw).and_then(|p| self.param_or_role(&p, role)) {
            Ok(def) if def.kind == ParamKind::Toggle => self.apply(&def, Action::Set(Value::Bool(on))).await,
            Ok(def) => vec![format!("{} is not a switch.", def.name)],
            Err(e) => vec![e],
        }
    }

    async fn scenes(&self) -> Vec<String> {
        let Some(tree) = self.tree() else {
            return vec![Self::not_connected()];
        };
        self.ensure_loaded("scene").await;
        let out: Vec<String> = tree
            .params_under("scene")
            .filter(|p| p.path.ends_with("/name"))
            .filter_map(|p| match self.value(&p.path) {
                Some(Value::Text(t)) if !t.trim().is_empty() => {
                    let n: u32 = p.path[6..9].parse().unwrap_or(0);
                    Some(format!("Scene {n}: {}", t.trim()))
                }
                _ => None,
            })
            .collect();
        if out.is_empty() {
            vec!["No scenes have names.".into()]
        } else {
            out
        }
    }
}

fn role_text(r: sb_sync::Role) -> &'static str {
    match r {
        sb_sync::Role::Admin => "admin",
        sb_sync::Role::Operator => "operator",
        sb_sync::Role::Viewer => "viewer",
    }
}

/// Looks for servers advertised with mDNS.
pub async fn discover(wait: Duration) -> Vec<String> {
    let daemon = match mdns_sd::ServiceDaemon::new() {
        Ok(d) => d,
        Err(e) => return vec![format!("Could not search the network: {e}")],
    };
    let rx = match daemon.browse(sb_sync::MDNS_SERVICE) {
        Ok(r) => r,
        Err(e) => return vec![format!("Could not search the network: {e}")],
    };
    let mut found = Vec::new();
    let deadline = Instant::now() + wait;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match tokio::time::timeout(left, rx.recv_async()).await {
            Ok(Ok(mdns_sd::ServiceEvent::ServiceResolved(info))) => {
                let name = info
                    .get_fullname()
                    .trim_end_matches(sb_sync::MDNS_SERVICE)
                    .trim_end_matches('.')
                    .to_string();
                let addr = info
                    .get_addresses()
                    .iter()
                    .find(|a| a.is_ipv4())
                    .or(info.get_addresses().iter().next())
                    .map(|a| a.to_string());
                if let Some(a) = addr {
                    let line = format!("{name} at {a}:{}", info.get_port());
                    if !found.contains(&line) {
                        found.push(line);
                    }
                }
            }
            Ok(Ok(_)) => {}
            _ => break,
        }
    }
    let _ = daemon.shutdown();
    if found.is_empty() {
        found.push("No servers found. You can still connect with connect server and an address.".into());
    } else {
        found.push("Connect with connect server and the address.".into());
    }
    found
}
