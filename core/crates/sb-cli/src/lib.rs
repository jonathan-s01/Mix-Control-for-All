// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! sb, the Switchboard text client (spec section 15).
//!
//! Output is plain text: one fact per line, no tables drawn with characters, no colour.
//! In milestone M1 it runs the core locally and talks to the console directly. Talking to a
//! server arrives with the server in M2.

use std::net::{SocketAddr, ToSocketAddrs};
use std::time::Duration;

use sb_driver_api::{DeviceConfig, Driver, DriverEvent, Health, LogLevel, RefreshScope, Source};
use sb_driver_mock::{MockX32, MockX32Options};
use sb_driver_x32::{X32Driver, X32Options};
use sb_model::{
    Danger, FormatOptions, ParamDef, ParamId, ParamKind, Role, StepSize, Value, parse_entry, speak_value, step_value,
};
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
}

#[derive(Clone, PartialEq)]
enum Action {
    Set(Value),
    Trigger,
}

/// A connection to one device plus the user's settings.
pub struct Session {
    device_id: String,
    driver: Option<X32Driver>,
    events: Option<UnboundedReceiver<DriverEvent>>,
    mock: Option<MockX32>,
    fmt: FormatOptions,
    watches: Vec<String>,
    pending: Option<Pending>,
    /// Skip confirmation for dangerous actions (the --yes flag).
    pub assume_yes: bool,
    opts: X32Options,
}

/// Parses "192.168.1.50" or "host:port" into a socket address.
pub fn parse_host(s: &str) -> Result<SocketAddr, String> {
    let with_port = if s.contains(':') && !s.starts_with('[') && s.matches(':').count() == 1 {
        s.to_string()
    } else if s.parse::<std::net::Ipv6Addr>().is_ok() {
        format!("[{s}]:{X32_PORT}")
    } else if s.contains("]:") {
        s.to_string()
    } else {
        format!("{s}:{X32_PORT}")
    };
    with_port
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.next())
        .ok_or_else(|| format!("Could not find the address {s}."))
}

const HELP: &[&str] = &[
    "Commands. ID means a parameter or group, like ch/01/fader or x32-main:ch/01.",
    "connect HOST: connect to an X32 at HOST, optionally with :PORT. connect mock starts a fake console.",
    "info: console name, model, firmware and connection state.",
    "ls [GROUP]: list groups and parameters. With no group, lists the top level.",
    "get ID: speak a value, or every value in a group.",
    "set ID VALUE: set a value, for example set ch/01/fader -6, set ch/01/pan L30, set ch/01/fader off.",
    "up ID [COUNT] and down ID [COUNT]: step by the fine step. Add coarse at the end for coarse steps.",
    "mute ID, unmute ID, solo ID, unsolo ID: ID can be a channel, like ch/01.",
    "watch [PREFIX]: report changes made on the console under PREFIX. unwatch stops all watches.",
    "scenes: list scenes with names. recall NUMBER: recall a scene.",
    "meter ID: speak a level meter. Not available yet.",
    "short on, short off: short spoken form, for example minus 12 instead of minus 12.5 dB.",
    "quit: leave.",
];

impl Session {
    /// A session with no device yet.
    pub fn new(device_id: impl Into<String>) -> Self {
        Self {
            device_id: device_id.into(),
            driver: None,
            events: None,
            mock: None,
            fmt: FormatOptions::default(),
            watches: Vec::new(),
            pending: None,
            assume_yes: false,
            opts: X32Options::default(),
        }
    }

    /// Overrides driver timing (tests use short timings).
    pub fn with_driver_options(mut self, opts: X32Options) -> Self {
        self.opts = opts;
        self
    }

    /// True when connected.
    pub fn connected(&self) -> bool {
        self.driver.is_some()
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

    /// Connects. With `load` set to a scope, reads those values before returning.
    pub async fn connect(&mut self, addr: SocketAddr, load: Option<RefreshScope>) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(mut d) = self.driver.take() {
            let _ = d.disconnect().await;
        }
        let (tx, rx) = unbounded_channel();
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
        let mut rx = rx;
        while rx.try_recv().is_ok() {}
        self.driver = Some(d);
        self.events = Some(rx);
        out
    }

    /// Takes the next driver event, waiting for one. Returns None when not connected.
    pub async fn next_event(&mut self) -> Option<DriverEvent> {
        match &mut self.events {
            Some(rx) => rx.recv().await,
            None => std::future::pending().await,
        }
    }

    /// Lines to print for a driver event: health changes always, watched remote changes.
    pub fn describe_event(&self, e: &DriverEvent) -> Vec<String> {
        let Some(d) = &self.driver else { return vec![] };
        match e {
            DriverEvent::Health(Health::Lost) => vec!["Lost contact with the console. Retrying.".into()],
            DriverEvent::Health(Health::Connected) => vec![],
            DriverEvent::Health(Health::Degraded) => vec!["The console connection is unreliable.".into()],
            DriverEvent::Log(LogLevel::Info, m) if m.starts_with("Reconnected") => vec![m.clone()],
            DriverEvent::ValueChanged {
                path,
                value,
                source: Source::Device,
            } => {
                let watched = self
                    .watches
                    .iter()
                    .any(|w| w.is_empty() || path == w || path.starts_with(&format!("{w}/")));
                if !watched {
                    return vec![];
                }
                match d.tree().param(path) {
                    Some(def) => vec![self.line(def, value)],
                    None => vec![],
                }
            }
            _ => vec![],
        }
    }

    fn line(&self, def: &ParamDef, v: &Value) -> String {
        format!("{}: {}", def.name, speak_value(def, v, self.fmt))
    }

    /// Resolves user input to a path on our device.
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

    fn driver(&self) -> Result<&X32Driver, String> {
        self.driver
            .as_ref()
            .ok_or_else(|| "Not connected. Use connect HOST, or connect mock.".to_string())
    }

    /// Finds a parameter: the path itself, or a group's role parameter.
    fn param_or_role(&self, path: &str, role: Role) -> Result<ParamDef, String> {
        let tree = self.driver()?.tree();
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
        if def.dangerous == Danger::Confirm && !self.assume_yes {
            let confirmed = matches!(&self.pending, Some(p) if p.path == def.path && p.action == action && p.at.elapsed() <= CONFIRM_WINDOW);
            if !confirmed {
                self.pending = Some(Pending {
                    path: def.path.clone(),
                    action,
                    at: Instant::now(),
                });
                return vec![format!(
                    "{} needs confirmation. Repeat the command within 3 seconds to confirm.",
                    def.name
                )];
            }
        }
        self.pending = None;
        let d = match self.driver() {
            Ok(d) => d,
            Err(e) => return vec![e],
        };
        match action {
            Action::Set(v) => match d.set(&def.path, v).await {
                Ok(()) => {
                    let held = d.value(&def.path).unwrap_or(Value::Trigger);
                    vec![self.line(def, &held)]
                }
                Err(e) => vec![e.to_string()],
            },
            Action::Trigger => match d.trigger(&def.path).await {
                Ok(()) => vec![format!("{}: done.", def.name)],
                Err(e) => vec![e.to_string()],
            },
        }
    }

    /// Reads values under `path` if any are missing (for one-shot use).
    async fn ensure_loaded(&self, path: &str) {
        let Ok(d) = self.driver() else { return };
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
        let out = match (cmd.as_str(), args) {
            ("help" | "?", _) => HELP.iter().map(|s| s.to_string()).collect(),
            ("quit" | "exit" | "q", _) => return (Flow::Quit, vec!["Goodbye.".into()]),
            ("connect", [host]) => {
                let addr = if host.eq_ignore_ascii_case("mock") {
                    self.start_mock().await
                } else {
                    parse_host(host)
                };
                match addr {
                    Ok(a) => self.connect(a, Some(RefreshScope::All)).await,
                    Err(e) => vec![e],
                }
            }
            ("connect", _) => vec!["Say which console, for example connect 192.168.1.50, or connect mock.".into()],
            ("info", _) => self.info(),
            ("short", [onoff]) => {
                self.fmt.short_form = onoff.eq_ignore_ascii_case("on");
                vec![format!(
                    "Short form {}.",
                    if self.fmt.short_form { "on" } else { "off" }
                )]
            }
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
                let what = if p.is_empty() {
                    "everything".to_string()
                } else {
                    p.clone()
                };
                self.watches.push(p);
                vec![format!(
                    "Watching {what}. Changes made on the console will be reported. Use unwatch to stop."
                )]
            }
            ("unwatch", _) => {
                self.watches.clear();
                vec!["Stopped watching.".into()]
            }
            ("meter", _) => vec!["Meters are not available yet. They arrive in a later milestone.".into()],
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

    fn info(&self) -> Vec<String> {
        let Ok(d) = self.driver() else {
            return vec!["Not connected.".into()];
        };
        let mut out = Vec::new();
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
        out
    }

    async fn ls(&self, raw: &str) -> Vec<String> {
        let path = match self.resolve(raw) {
            Ok(p) => p,
            Err(e) => return vec![e],
        };
        let Ok(d) = self.driver() else {
            return vec!["Not connected.".into()];
        };
        let tree = d.tree();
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
            out.push(match d.value(&p.path) {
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
        let Ok(d) = self.driver() else {
            return vec!["Not connected.".into()];
        };
        self.ensure_loaded(&path).await;
        let tree = d.tree();
        if let Some(p) = tree.param(&path) {
            return vec![match d.value(&path) {
                Some(v) => self.line(p, &v),
                None => format!("{}: unknown. The console did not answer.", p.name),
            }];
        }
        if tree.group(&path).is_some() {
            let out: Vec<String> = tree
                .params()
                .iter()
                .filter(|p| p.group == path && p.kind != ParamKind::Trigger)
                .map(|p| match d.value(&p.path) {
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
        let Some(cur) = self.driver.as_ref().and_then(|d| d.value(&def.path)) else {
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
        let Ok(d) = self.driver() else {
            return vec!["Not connected.".into()];
        };
        self.ensure_loaded("scene").await;
        let tree = d.tree();
        let out: Vec<String> = tree
            .params_under("scene")
            .filter(|p| p.path.ends_with("/name"))
            .filter_map(|p| match d.value(&p.path) {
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
