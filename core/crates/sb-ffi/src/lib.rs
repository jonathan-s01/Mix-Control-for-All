// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! UniFFI exports for Swift and Kotlin (spec section 4.1).
//!
//! Apps contain only UI and OS integration. Everything else, including speech formatting,
//! typed value entry, stepping, auto-panels and the sync protocol, comes from here so all
//! platforms behave the same.

pub mod editor;
pub mod panel;

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use sb_model::{FormatOptions, ParamKind, StepSize, Value, parse_entry, speak_db, speak_meter, speak_value};
use sb_sync::client::{ClientEvent, ClientOptions, Handshake, Pairing, Ready, Reply, SyncClient};
use sb_sync::{Caps, ChangeSource, HealthState, Role, value_from_json, value_to_json};
use tokio::sync::mpsc::UnboundedReceiver;

pub use panel::{
    ControlPage, ControlSection, ControlStyle, DeviceControl, DynamicsView, EqBandView, EqView, Page, Strip,
    StripControl, StripControlKind, StripSection, StripState, SwitchKind,
};

uniffi::setup_scaffolding!();

static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("switchboard-core")
        .enable_all()
        .build()
        .expect("tokio runtime")
});

/// Runs a future on the core's runtime and waits for it from any executor.
async fn on_runtime<T: Send + 'static>(f: impl Future<Output = T> + Send + 'static) -> Result<T, SwitchboardError> {
    RUNTIME.spawn(f).await.map_err(|e| fail(format!("Internal error: {e}")))
}

/// Errors. The text is meant to be shown and spoken as is.
#[derive(Debug, Clone, PartialEq, thiserror::Error, uniffi::Error)]
pub enum SwitchboardError {
    /// Something failed.
    #[error("{text}")]
    Failed {
        /// Speakable explanation.
        text: String,
    },
}

fn fail(text: impl Into<String>) -> SwitchboardError {
    SwitchboardError::Failed { text: text.into() }
}

/// How urgent an announcement is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AnnouncementPriority {
    /// Background.
    Low,
    /// Normal.
    Normal,
    /// Important.
    High,
    /// Safety or connection.
    Critical,
}

impl From<sb_announce::Priority> for AnnouncementPriority {
    fn from(p: sb_announce::Priority) -> Self {
        match p {
            sb_announce::Priority::Low => Self::Low,
            sb_announce::Priority::Normal => Self::Normal,
            sb_announce::Priority::High => Self::High,
            sb_announce::Priority::Critical => Self::Critical,
        }
    }
}

/// Events delivered to the app. Called on a background thread.
#[uniffi::export(callback_interface)]
pub trait EventListener: Send + Sync {
    /// A value changed. `from_elsewhere` is true when another app or the console changed it.
    fn on_value(&self, device: String, path: String, spoken: String, from_elsewhere: bool);
    /// Something to announce.
    fn on_announcement(&self, text: String, priority: AnnouncementPriority, interrupt: bool);
    /// A device's tree changed: reload pages and names.
    fn on_tree_changed(&self, device: String);
    /// A device's connection changed.
    fn on_health(&self, device: String, connected: bool, text: String);
    /// An error not tied to an action.
    fn on_error(&self, text: String);
    /// The connection to the server closed.
    fn on_disconnected(&self);
    /// Custom panels changed: reload them.
    fn on_panels_changed(&self);
    /// The performance lock turned on or off.
    fn on_lock_state(&self, locked: bool);
    /// Shared dashboard variables arrived: all of them after connecting, then only the changed
    /// ones. Values are text such as "3", "true" or "show".
    fn on_variables(&self, values: std::collections::HashMap<String, String>);
    /// Learn mode caught a parameter.
    fn on_learned(&self, device: String, path: String, name: String);
}

/// Connection settings.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ConnectOptions {
    /// Server address: host, host:port, or a ws:// URL.
    pub address: String,
    /// This app install's stable ID.
    pub client_id: String,
    /// Name shown on the server, for example "Jonathan's iPad".
    pub device_name: String,
    /// Token from an earlier pairing with this server, if any.
    pub token: Option<String>,
    /// True if a screen reader is running.
    pub screen_reader_active: bool,
    /// Platform name, for example ipados.
    pub platform: String,
}

/// Result of connecting.
#[derive(uniffi::Enum)]
pub enum ConnectOutcome {
    /// Connected.
    Ready {
        /// The client.
        client: Arc<SwitchboardClient>,
        /// The URL to store the token under.
        url: String,
    },
    /// The server wants a pairing code.
    NeedsPairing {
        /// Finish with the code.
        pairing: Arc<PendingPairing>,
        /// What to show and speak.
        text: String,
        /// The URL to store the token under.
        url: String,
    },
}

/// Result of sending a pairing code.
#[derive(uniffi::Enum)]
pub enum PairOutcome {
    /// Paired. Store the token for this server.
    Paired {
        /// The client.
        client: Arc<SwitchboardClient>,
        /// Long-lived token; keep it in the keychain.
        token: String,
        /// Role, spoken: admin, operator or viewer.
        role: String,
    },
    /// Wrong code; try again with the same pairing.
    WrongCode {
        /// What to show and speak.
        text: String,
    },
}

/// Result of an action.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum ActionResult {
    /// Done.
    Done {
        /// What happened, for example "Vocal 1 fader: minus 6 dB".
        spoken: String,
    },
    /// Dangerous: ask the user, then call `confirm` with the token within 3 seconds.
    NeedsConfirmation {
        /// Token for `confirm`.
        token: String,
        /// Prompt, for example "Main stereo mute. Activate again to confirm."
        text: String,
    },
}

/// A device on the server.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DeviceSummary {
    /// Device ID.
    pub id: String,
    /// Name.
    pub name: String,
    /// Driver kind.
    pub kind: String,
    /// Connected and responding.
    pub connected: bool,
    /// Spoken state: connected, unreliable, or lost, retrying.
    pub status: String,
}

/// A scene. (Named SceneEntry so it does not clash with SwiftUI's Scene.)
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SceneEntry {
    /// Scene number.
    pub number: u32,
    /// Name, possibly empty.
    pub name: String,
    /// Path of its recall action.
    pub recall: String,
}

/// Normalises an address to a WebSocket URL with the default port.
#[uniffi::export]
pub fn server_url(address: String) -> String {
    let a = address.trim();
    if a.starts_with("ws://") || a.starts_with("wss://") {
        return a.to_string();
    }
    if a.contains(':') && !a.contains("]:") && a.matches(':').count() > 1 {
        return format!("ws://[{a}]:{}", sb_sync::DEFAULT_PORT);
    }
    if a.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok()) {
        return format!("ws://{a}");
    }
    format!("ws://{a}:{}", sb_sync::DEFAULT_PORT)
}

/// Speaks a dB value the same way everywhere, for example "minus 12.5 dB".
#[uniffi::export]
pub fn spoken_db(db: f64, short_form: bool) -> String {
    speak_db(db, FormatOptions { short_form })
}

/// The core's version, for an about screen.
#[uniffi::export]
pub fn core_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// Connects to a server.
#[uniffi::export]
pub async fn connect(options: ConnectOptions) -> Result<ConnectOutcome, SwitchboardError> {
    let url = server_url(options.address.clone());
    let opts = ClientOptions {
        url: url.clone(),
        client_id: options.client_id,
        device_name: options.device_name,
        token: options.token,
        caps: Caps {
            screen_reader_active: Some(options.screen_reader_active),
            tts_available: Some(true),
            platform: Some(options.platform),
        },
    };
    let r = on_runtime(SyncClient::connect(opts)).await?;
    match r {
        Ok(Handshake::Ready(ready)) => Ok(ConnectOutcome::Ready {
            client: SwitchboardClient::wrap(ready),
            url,
        }),
        Ok(Handshake::NeedsPairing(p)) => Ok(ConnectOutcome::NeedsPairing {
            text: p.text.clone(),
            pairing: Arc::new(PendingPairing {
                inner: Mutex::new(Some(p)),
            }),
            url,
        }),
        Err(e) => Err(fail(format!("Could not connect to the server. {e}"))),
    }
}

/// A connection waiting for its pairing code.
#[derive(uniffi::Object)]
pub struct PendingPairing {
    inner: Mutex<Option<Pairing>>,
}

#[uniffi::export]
impl PendingPairing {
    /// Sends the code the server shows.
    pub async fn pair(&self, code: String) -> Result<PairOutcome, SwitchboardError> {
        let p = self
            .inner
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| fail("This pairing has ended. Connect again."))?;
        let digits: String = code.chars().filter(char::is_ascii_digit).collect();
        match on_runtime(async move { p.pair(&digits).await }).await? {
            Ok(ready) => {
                let token = ready.new_token.clone().unwrap_or_default();
                let role = role_text(ready.client.role()).to_string();
                Ok(PairOutcome::Paired {
                    client: SwitchboardClient::wrap(ready),
                    token,
                    role,
                })
            }
            Err((Some(p), e)) => {
                *self.inner.lock().unwrap() = Some(p);
                Ok(PairOutcome::WrongCode { text: e.to_string() })
            }
            Err((None, e)) => Err(fail(e.to_string())),
        }
    }
}

fn role_text(r: Role) -> &'static str {
    match r {
        Role::Admin => "admin",
        Role::Operator => "operator",
        Role::Viewer => "viewer",
    }
}

fn health_text(h: HealthState) -> &'static str {
    match h {
        HealthState::Connected => "connected",
        HealthState::Degraded => "unreliable",
        HealthState::Lost => "lost, retrying",
    }
}

#[derive(Clone)]
enum Pending {
    Set(serde_json::Value),
    Trigger,
}

/// A connected client.
#[derive(uniffi::Object)]
pub struct SwitchboardClient {
    inner: Arc<SyncClient>,
    events: Mutex<Option<UnboundedReceiver<ClientEvent>>>,
    fmt: Arc<Mutex<FormatOptions>>,
    confirms: Mutex<HashMap<String, (String, Pending)>>,
    listener: Mutex<Option<tokio::task::JoinHandle<()>>>,
    sink: Arc<Mutex<Option<Arc<dyn EventListener>>>>,
    adjust_tx: tokio::sync::mpsc::UnboundedSender<(String, serde_json::Value)>,
    /// The meter being streamed: its ID, when streaming started, and the last request.
    meter_watch: MeterWatch,
    /// In direct mode, the built-in engine and server.
    local: Mutex<Option<direct::LocalCore>>,
    /// Test mode: actions say what they would do instead of doing it.
    test_mode: std::sync::atomic::AtomicBool,
    /// Snapshot and setup calls waiting for the server's answer.
    replies: snapshots::Replies,
}

type MeterWatch = Arc<Mutex<Option<(String, Instant, Instant)>>>;

/// How long meters keep streaming after the last spoken-meter request.
const METER_LINGER: Duration = Duration::from_secs(10);

impl SwitchboardClient {
    fn wrap(r: Ready) -> Arc<Self> {
        Arc::new(Self::build(r))
    }

    pub(crate) fn build(r: Ready) -> Self {
        let inner = Arc::new(r.client);
        // Fetch custom panels once; later changes arrive as events.
        let _ = inner.send(sb_sync::Message::ConfigGet);
        let sink: Arc<Mutex<Option<Arc<dyn EventListener>>>> = Arc::default();
        // Adjustments are sent one at a time, in order, so fast swipes never arrive reversed.
        let (adjust_tx, mut adjust_rx) = tokio::sync::mpsc::unbounded_channel::<(String, serde_json::Value)>();
        let (c, k) = (inner.clone(), sink.clone());
        RUNTIME.spawn(async move {
            while let Some((param, value)) = adjust_rx.recv().await {
                let err = match c.set(&param, value, None).await {
                    Ok(Reply::NeedsConfirm { text, .. }) => Some(text),
                    Ok(_) => None,
                    Err(e) => Some(e.to_string()),
                };
                if let (Some(text), Some(l)) = (err, k.lock().unwrap().clone()) {
                    l.on_error(text);
                }
            }
        });
        Self {
            sink,
            adjust_tx,
            inner,
            events: Mutex::new(Some(r.events)),
            fmt: Arc::new(Mutex::new(FormatOptions::default())),
            confirms: Mutex::new(HashMap::new()),
            listener: Mutex::new(None),
            meter_watch: Arc::default(),
            local: Mutex::new(None),
            test_mode: std::sync::atomic::AtomicBool::new(false),
            replies: snapshots::Replies::default(),
        }
    }

    fn fmt(&self) -> FormatOptions {
        *self.fmt.lock().unwrap()
    }

    fn value_of(&self, device: &str, path: &str) -> Option<Value> {
        let tree = self.inner.tree(device)?;
        let def = tree.param(path)?;
        value_from_json(def, &self.inner.value(&format!("{device}:{path}"))?).ok()
    }

    fn spoken(&self, device: &str, path: &str, json: &serde_json::Value) -> String {
        let Some(tree) = self.inner.tree(device) else {
            return String::new();
        };
        let Some(def) = tree.param(path) else {
            return String::new();
        };
        match value_from_json(def, json) {
            Ok(v) => format!("{}: {}", def.name, speak_value(def, &v, self.fmt())),
            Err(_) => format!("{}: done", def.name),
        }
    }

    fn result(&self, device: &str, path: &str, reply: Reply, pending: Pending) -> ActionResult {
        match reply {
            Reply::Applied(j) => ActionResult::Done {
                spoken: self.spoken(device, path, &j),
            },
            Reply::Done => {
                let name = self
                    .inner
                    .tree(device)
                    .and_then(|t| t.param(path).map(|p| p.name.clone()))
                    .unwrap_or_default();
                ActionResult::Done {
                    spoken: format!("{name}: done."),
                }
            }
            Reply::NeedsConfirm { token, text } => {
                self.confirms
                    .lock()
                    .unwrap()
                    .insert(token.clone(), (format!("{device}:{path}"), pending));
                ActionResult::NeedsConfirmation { token, text }
            }
        }
    }

    async fn send(
        &self,
        device: &str,
        path: &str,
        pending: Pending,
        token: Option<String>,
    ) -> Result<ActionResult, SwitchboardError> {
        if self.test_mode.load(std::sync::atomic::Ordering::Relaxed) {
            let def = self.def(device, path)?;
            let spoken = match &pending {
                Pending::Set(j) => match value_from_json(&def, j) {
                    Ok(v) => format!(
                        "Test mode. Would set {} to {}.",
                        def.name,
                        speak_value(&def, &v, self.fmt())
                    ),
                    Err(e) => e,
                },
                Pending::Trigger => format!("Test mode. Would run {}.", def.name),
            };
            return Ok(ActionResult::Done { spoken });
        }
        let c = self.inner.clone();
        let param = format!("{device}:{path}");
        let p = pending.clone();
        let reply = on_runtime(async move {
            match p {
                Pending::Set(j) => c.set(&param, j, token).await,
                Pending::Trigger => c.trigger(&param, token).await,
            }
        })
        .await?
        .map_err(|e| fail(e.to_string()))?;
        Ok(self.result(device, path, reply, pending))
    }

    fn def(&self, device: &str, path: &str) -> Result<sb_model::ParamDef, SwitchboardError> {
        self.inner
            .tree(device)
            .and_then(|t| t.param(path).cloned())
            .ok_or_else(|| fail(format!("There is no parameter called {path}.")))
    }
}

#[uniffi::export]
impl SwitchboardClient {
    /// This app's role on the server: admin, operator or viewer.
    pub fn role(&self) -> String {
        role_text(self.inner.role()).into()
    }

    /// Devices on the server.
    pub fn devices(&self) -> Vec<DeviceSummary> {
        self.inner
            .devices()
            .into_iter()
            .map(|d| DeviceSummary {
                connected: d.health == HealthState::Connected,
                status: health_text(d.health).into(),
                id: d.id,
                name: d.name,
                kind: d.kind,
            })
            .collect()
    }

    /// Auto-panel pages for a device.
    pub fn pages(&self, device: String) -> Vec<Page> {
        self.inner.tree(&device).map(|t| panel::pages(&t)).unwrap_or_default()
    }

    /// Pages for a device's other controls: everything that is not a strip or a scene.
    pub fn control_pages(&self, device: String) -> Vec<ControlPage> {
        self.inner
            .tree(&device)
            .map(|t| panel::control_pages(&t))
            .unwrap_or_default()
    }

    /// Current label and value of a strip.
    pub fn strip_state(&self, device: String, strip: Strip) -> StripState {
        let tree = self.inner.tree(&device).unwrap_or_default();
        panel::strip_state(&tree, &strip, &|p: &str| self.value_of(&device, p), self.fmt())
    }

    /// Scenes, including unnamed ones.
    pub fn scenes(&self, device: String) -> Vec<SceneEntry> {
        let Some(tree) = self.inner.tree(&device) else {
            return vec![];
        };
        tree.params_under("scene")
            .filter(|p| p.kind == ParamKind::Trigger)
            .map(|p| {
                let number: u32 = p.group.rsplit('/').next().and_then(|n| n.parse().ok()).unwrap_or(0);
                let name = match self.value_of(&device, &format!("{}/name", p.group)) {
                    Some(Value::Text(t)) => t.trim().to_string(),
                    _ => String::new(),
                };
                SceneEntry {
                    number,
                    name,
                    recall: p.path.clone(),
                }
            })
            .collect()
    }

    /// A parameter's spoken name.
    pub fn param_name(&self, device: String, path: String) -> Option<String> {
        self.inner.tree(&device)?.param(&path).map(|p| p.name.clone())
    }

    /// A parameter's spoken value, for example "minus 6 dB" or "muted".
    pub fn value_text(&self, device: String, path: String) -> Option<String> {
        let tree = self.inner.tree(&device)?;
        let def = tree.param(&path)?;
        Some(speak_value(def, &self.value_of(&device, &path)?, self.fmt()))
    }

    /// What can be typed, for a value entry field, for example "Enter a level from off to
    /// plus 10 dB."
    pub fn entry_hint(&self, device: String, path: String) -> String {
        match self.def(&device, &path) {
            Ok(def) => match parse_entry(&def, "\u{1}") {
                Err(e) => e.0,
                Ok(_) => String::new(),
            },
            Err(e) => e.to_string(),
        }
    }

    /// Uses the short spoken form, for example "minus 12" instead of "minus 12.5 dB".
    pub fn set_short_form(&self, enabled: bool) {
        self.fmt.lock().unwrap().short_form = enabled;
    }

    /// Sets a value from typed text, for example "-6", "off", "centre", "L30".
    pub async fn set_text(&self, device: String, path: String, text: String) -> Result<ActionResult, SwitchboardError> {
        let def = self.def(&device, &path)?;
        let v = parse_entry(&def, &text).map_err(|e| fail(e.0))?;
        self.send(&device, &path, Pending::Set(value_to_json(&v)), None).await
    }

    /// Steps by fine or coarse steps. Negative steps go down.
    pub async fn nudge(
        &self,
        device: String,
        path: String,
        steps: i32,
        coarse: bool,
    ) -> Result<ActionResult, SwitchboardError> {
        // Done locally so the step logic is the core's, then sent as a set.
        let def = self.def(&device, &path)?;
        let cur = self
            .value_of(&device, &path)
            .ok_or_else(|| fail(format!("The value of {} is not known yet.", def.name)))?;
        let size = if coarse { StepSize::Coarse } else { StepSize::Fine };
        let next = sb_model::step_value(&def, &cur, steps, size)
            .ok_or_else(|| fail(format!("{} cannot be stepped.", def.name)))?;
        self.send(&device, &path, Pending::Set(value_to_json(&next)), None)
            .await
    }

    /// Flips a switch such as a mute.
    pub async fn toggle(&self, device: String, path: String) -> Result<ActionResult, SwitchboardError> {
        let def = self.def(&device, &path)?;
        let cur = self.value_of(&device, &path).and_then(|v| v.as_bool()).unwrap_or(false);
        if def.kind != ParamKind::Toggle {
            return Err(fail(format!("{} is not a switch.", def.name)));
        }
        self.send(&device, &path, Pending::Set(serde_json::Value::Bool(!cur)), None)
            .await
    }

    /// Sets a switch to a given state.
    pub async fn set_switch(&self, device: String, path: String, on: bool) -> Result<ActionResult, SwitchboardError> {
        self.send(&device, &path, Pending::Set(serde_json::Value::Bool(on)), None)
            .await
    }

    /// Fires an action such as a scene recall.
    pub async fn trigger(&self, device: String, path: String) -> Result<ActionResult, SwitchboardError> {
        self.send(&device, &path, Pending::Trigger, None).await
    }

    /// Confirms a dangerous action with the token from `NeedsConfirmation`.
    pub async fn confirm(&self, token: String) -> Result<ActionResult, SwitchboardError> {
        let (param, pending) = self
            .confirms
            .lock()
            .unwrap()
            .remove(&token)
            .ok_or_else(|| fail("That confirmation has expired. Try again."))?;
        let (device, path) = param
            .split_once(':')
            .map(|(d, p)| (d.to_string(), p.to_string()))
            .unwrap_or_default();
        self.send(&device, &path, pending, Some(token)).await
    }

    /// Steps a level or number straight away and sends it in the background, so a screen
    /// reader reads the new value as soon as this returns. Errors arrive as `on_error`.
    /// Dangerous parameters are refused here: use `nudge` for those.
    ///
    /// Returns a sentence to speak, or empty. A number with no value yet (a device that cannot
    /// be asked) has no place to step from: with a range the first step up starts from the
    /// lowest value and the first step down from the highest, and the sentence says so; with no
    /// range nothing is sent and the sentence says to type a value first.
    pub fn adjust(&self, device: String, path: String, steps: i32, coarse: bool) -> Result<String, SwitchboardError> {
        let def = self.def(&device, &path)?;
        if def.dangerous != sb_model::Danger::None {
            return Err(fail(format!(
                "{} needs confirmation. Use the action instead.",
                def.name
            )));
        }
        let param = format!("{device}:{path}");
        let Some(cur) = self.value_of(&device, &path) else {
            if !matches!(def.kind, sb_model::ParamKind::Level | sb_model::ParamKind::Number) || def.readonly {
                return Err(fail(format!("The value of {} is not known yet.", def.name)));
            }
            // A range the control did not state itself (generic devices) is no place to start.
            let Some(range) = def.range.filter(|_| !def.tags.iter().any(|t| t == "open-range")) else {
                return Ok("No value yet. Type a value first.".into());
            };
            if steps == 0 {
                return Ok(String::new());
            }
            let (v, which) = if steps > 0 {
                (range.min, "lowest")
            } else {
                (range.max, "highest")
            };
            let start = Value::Number(v);
            let said = speak_value(&def, &start, self.fmt());
            let json = value_to_json(&start);
            self.inner.set_local(&param, json.clone());
            self.adjust_tx
                .send((param, json))
                .map_err(|_| fail("The connection to the server closed."))?;
            return Ok(format!("No value yet. Starting from the {which}, {said}."));
        };
        let size = if coarse { StepSize::Coarse } else { StepSize::Fine };
        let next = sb_model::step_value(&def, &cur, steps, size)
            .ok_or_else(|| fail(format!("{} cannot be stepped.", def.name)))?;
        let json = value_to_json(&next);
        self.inner.set_local(&param, json.clone());
        self.adjust_tx
            .send((param, json))
            .map_err(|_| fail("The connection to the server closed."))?;
        Ok(String::new())
    }

    /// Speaks a strip's meter: the peak over the last second, for example "Vocal 1, peak
    /// minus 18" (spec 7.4). The first request takes about a second while meters start;
    /// meters keep streaming for 10 seconds after the last request, so repeats are instant.
    pub async fn speak_meter(&self, device: String, strip: Strip) -> Result<String, SwitchboardError> {
        let Some(meter) = strip.meter.clone() else {
            return Ok(format!("{} has no meter.", strip.name));
        };
        let id = format!("{device}:{meter}");
        let window = Duration::from_secs(1);
        let fresh = {
            let mut w = self.meter_watch.lock().unwrap();
            let fresh = w
                .as_ref()
                .is_none_or(|(cur, since, _)| *cur != id || since.elapsed() < window);
            let since = match w.as_ref() {
                Some((cur, since, _)) if *cur == id => *since,
                _ => Instant::now(),
            };
            *w = Some((id.clone(), since, Instant::now()));
            fresh
        };
        if fresh {
            self.inner
                .watch_meters(vec![id.clone()])
                .map_err(|e| fail(e.to_string()))?;
            on_runtime(async move { tokio::time::sleep(window + Duration::from_millis(250)).await }).await?;
        }
        // Stop streaming 10 seconds after the last request.
        let inner = self.inner.clone();
        let watch = self.meter_watch.clone();
        RUNTIME.spawn(async move {
            tokio::time::sleep(METER_LINGER).await;
            let mut w = watch.lock().unwrap();
            if w.as_ref().is_some_and(|(_, _, last)| last.elapsed() >= METER_LINGER) {
                *w = None;
                let _ = inner.watch_meters(vec![]);
            }
        });
        Ok(match self.inner.meter_peak(&id, window) {
            Some(peak) => speak_meter(&strip.name, peak),
            None => format!("No meter readings arrived for {}.", strip.name),
        })
    }

    /// One channel's sends to every bus, for the "open sends" action.
    pub fn channel_sends(&self, device: String, channel: String) -> Option<Page> {
        panel::channel_sends(&*self.inner.tree(&device)?, &channel)
    }

    /// Preamp, high-pass, gate, compressor and EQ controls of one strip, in sections.
    pub fn channel_strip(&self, device: String, strip: String) -> Vec<StripSection> {
        self.inner
            .tree(&device)
            .map(|t| panel::channel_strip(&t, &strip))
            .unwrap_or_default()
    }

    /// The whole EQ of one strip, the same for every mixer. None if the strip has no EQ.
    pub fn eq_view(&self, device: String, strip: String) -> Option<EqView> {
        let tree = self.inner.tree(&device)?;
        panel::eq_view(&tree, &strip, &|p: &str| self.value_of(&device, p), self.fmt())
    }

    /// The compressor (`section` "dyn") or gate ("gate") of one strip, with its transfer curve.
    /// None if the strip has none.
    pub fn dynamics_view(&self, device: String, strip: String, section: String) -> Option<DynamicsView> {
        let tree = self.inner.tree(&device)?;
        panel::dynamics_view(
            &tree,
            &strip,
            &section,
            &|p: &str| self.value_of(&device, p),
            self.fmt(),
        )
    }

    /// Starts delivering events to the app. Call once.
    pub fn set_listener(&self, listener: Box<dyn EventListener>) {
        let listener: Arc<dyn EventListener> = Arc::from(listener);
        *self.sink.lock().unwrap() = Some(listener.clone());
        let Some(mut rx) = self.events.lock().unwrap().take() else {
            return;
        };
        let inner = self.inner.clone();
        let fmt = self.fmt.clone();
        let replies = self.replies.clone();
        let handle = RUNTIME.spawn(async move {
            while let Some(e) = rx.recv().await {
                match e {
                    ClientEvent::Value { param, value, source } => {
                        let Some((device, path)) = param.split_once(':') else {
                            continue;
                        };
                        let spoken = inner
                            .tree(device)
                            .and_then(|t| {
                                let def = t.param(path)?;
                                let v = value_from_json(def, &value).ok()?;
                                Some(format!("{}: {}", def.name, speak_value(def, &v, *fmt.lock().unwrap())))
                            })
                            .unwrap_or_default();
                        let elsewhere = source != ChangeSource::Local;
                        listener.on_value(device.into(), path.into(), spoken, elsewhere);
                    }
                    ClientEvent::Announce(a) => listener.on_announcement(a.text, a.priority.into(), a.interrupt),
                    ClientEvent::TreeChanged(d) => listener.on_tree_changed(d),
                    ClientEvent::Health { device, state } => {
                        listener.on_health(device, state == HealthState::Connected, health_text(state).into())
                    }
                    ClientEvent::Error(t) => listener.on_error(t),
                    ClientEvent::Meters(_) => {}
                    ClientEvent::Config { .. } => listener.on_panels_changed(),
                    ClientEvent::ConfigChanged { .. } => {
                        // Fetch the new config; on_panels_changed fires when it arrives.
                        let _ = inner.send(sb_sync::Message::ConfigGet);
                    }
                    ClientEvent::Snapshot { req, ok, text, names } => {
                        replies.deliver(req, snapshots::Routed::Snapshot { ok, text, names })
                    }
                    ClientEvent::Wizard(m) => {
                        if let sb_sync::Message::WizardReply { req, .. } = &m {
                            replies.deliver(*req, snapshots::Routed::Wizard(m))
                        }
                    }
                    ClientEvent::LockState { locked, .. } => listener.on_lock_state(locked),
                    ClientEvent::Vars(values) => listener.on_variables(
                        values
                            .into_iter()
                            .map(|(k, v)| {
                                let t = match v {
                                    serde_json::Value::String(s) => s,
                                    other => other.to_string(),
                                };
                                (k, t)
                            })
                            .collect(),
                    ),
                    ClientEvent::Learned { param, name } => {
                        if let Some((d, p)) = param.split_once(':') {
                            listener.on_learned(d.into(), p.into(), name);
                        }
                    }
                    ClientEvent::Disconnected => {
                        listener.on_disconnected();
                        break;
                    }
                }
            }
        });
        *self.listener.lock().unwrap() = Some(handle);
    }
}

impl Drop for SwitchboardClient {
    fn drop(&mut self) {
        if let Some(h) = self.listener.lock().unwrap().take() {
            h.abort();
        }
    }
}

mod custom;
mod dashboard;
mod direct;
mod snapshots;
mod surface;
mod ump;
pub use custom::{CustomControl, CustomPage, CustomPanel, CustomSection, GroupChoice, TemplateInfo};
pub use dashboard::{
    ThemeInfo, builtin_dashboard, check_dashboard, dashboard_themes, fader_position, layout_report, mapping_report,
    profile_report,
};
pub use direct::{DirectOptions, connect_direct, connect_direct_mixer, direct_mixer_types};
pub use snapshots::{SnapshotReply, WizardStep};
pub use surface::{SurfaceHandle, SurfaceSink, surface_config_json};
pub use ump::{midi_to_ump, ump_to_midi};

#[cfg(test)]
mod tests;
