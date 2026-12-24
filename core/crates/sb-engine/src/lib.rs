// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Engine: the registry of devices, current values, change events and safety
//! (spec sections 4, 6 and 12).
//!
//! M2 covers the registry, change fan-out, health announcements and dangerous-action
//! confirmation. Bindings, layers, performance lock and undo arrive in M5 and M6.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sb_announce::{Announcement, Category, Priority};
use sb_driver_api::{DeviceConfig, Driver, DriverError, DriverEvent, Health, LogLevel, MeterRequest, Source};
use sb_model::{Danger, ParamId, ParamKind, ParamTree, StepSize, Value, step_value};
use tokio::sync::{broadcast, mpsc};

/// How long a confirmation token stays valid (spec 12: within 3 seconds).
pub const CONFIRM_WINDOW: Duration = Duration::from_secs(3);

/// Something that happened, for every listener.
#[derive(Debug, Clone, PartialEq)]
pub enum EngineEvent {
    /// A value changed.
    Value {
        /// Parameter.
        id: ParamId,
        /// New value.
        value: Value,
        /// Where it came from. `Local` means a set through this engine.
        source: Source,
    },
    /// A device's tree changed (names).
    TreeChanged {
        /// Device ID.
        device: String,
    },
    /// A device's health changed.
    Health {
        /// Device ID.
        device: String,
        /// New state.
        health: Health,
    },
    /// Something to say.
    Announce(Announcement),
    /// Meter levels: strip group paths and dBFS (None is silence). Only while watched.
    Meters {
        /// Device ID.
        device: String,
        /// Levels.
        frame: Vec<(String, Option<f64>)>,
    },
}

/// Result of a set or trigger.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Done. For sets, the value the device now holds.
    Done(Option<Value>),
    /// Dangerous: ask the user, then repeat with this token.
    NeedsConfirm {
        /// Token to send back.
        token: String,
        /// Speakable prompt.
        text: String,
    },
}

/// Engine errors; messages are speakable.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// No such device.
    #[error("There is no device called {0}.")]
    UnknownDevice(String),
    /// No such parameter.
    #[error("There is no parameter called {0}.")]
    UnknownParam(String),
    /// Cannot be stepped.
    #[error("{0} cannot be stepped.")]
    NotSteppable(String),
    /// Value not known yet.
    #[error("The current value of {0} is not known yet.")]
    NoValue(String),
    /// Driver failure.
    #[error(transparent)]
    Driver(#[from] DriverError),
}

/// Static information about a device.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceSummary {
    /// Device ID.
    pub id: String,
    /// Driver kind.
    pub kind: String,
    /// User-facing name.
    pub name: String,
    /// Health.
    pub health: Health,
}

struct Device {
    name: String,
    driver: Box<dyn Driver>,
    health: Arc<Mutex<Health>>,
}

#[derive(Clone, PartialEq)]
enum PendingAction {
    Set(Value),
    Trigger,
}

struct PendingConfirm {
    id: ParamId,
    action: PendingAction,
    at: Instant,
}

/// The engine.
pub struct Engine {
    devices: BTreeMap<String, Device>,
    events: broadcast::Sender<EngineEvent>,
    confirms: Mutex<HashMap<String, PendingConfirm>>,
    /// Who wants meters: watcher ID to device and path prefixes (empty = all).
    meter_watchers: tokio::sync::Mutex<HashMap<u64, (String, Vec<String>)>>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

fn token() -> String {
    let mut b = [0u8; 12];
    getrandom::fill(&mut b).expect("system random source");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Passes a driver's message on to the log, with the device's name.
fn log(level: LogLevel, device: &str, text: &str) {
    match level {
        LogLevel::Debug => tracing::debug!("{device}: {text}"),
        LogLevel::Info => tracing::info!("{device}: {text}"),
        LogLevel::Warn => tracing::warn!("{device}: {text}"),
        LogLevel::Error => tracing::error!("{device}: {text}"),
    }
}

impl Engine {
    /// An empty engine.
    pub fn new() -> Self {
        let (events, _) = broadcast::channel(4096);
        Self {
            devices: BTreeMap::new(),
            events,
            confirms: Mutex::new(HashMap::new()),
            meter_watchers: tokio::sync::Mutex::new(HashMap::new()),
        }
    }

    /// Sends an announcement to every listener; each decides from its target whether to speak.
    pub fn announce(&self, a: Announcement) {
        let _ = self.events.send(EngineEvent::Announce(a));
    }

    /// Listens for events. Slow listeners miss old events rather than block the engine.
    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.events.subscribe()
    }

    /// Connects a driver and adds it under `cfg.device_id`.
    pub async fn add_device(
        &mut self,
        name: impl Into<String>,
        mut driver: Box<dyn Driver>,
        cfg: DeviceConfig,
    ) -> Result<(), EngineError> {
        let (tx, mut rx) = mpsc::unbounded_channel();
        driver.connect(&cfg, tx).await?;
        let name = name.into();
        let device = cfg.device_id.clone();
        let health = Arc::new(Mutex::new(Health::Connected));
        let events = self.events.clone();
        let h = health.clone();
        let dname = name.clone();
        tokio::spawn(async move {
            while let Some(e) = rx.recv().await {
                let out = match e {
                    DriverEvent::ValueChanged { path, value, source } => match ParamId::new(device.clone(), path) {
                        Ok(id) => EngineEvent::Value { id, value, source },
                        Err(_) => continue,
                    },
                    DriverEvent::TreeChanged => EngineEvent::TreeChanged { device: device.clone() },
                    DriverEvent::Health(state) => {
                        let prev = std::mem::replace(&mut *h.lock().unwrap(), state);
                        let _ = events.send(EngineEvent::Health {
                            device: device.clone(),
                            health: state,
                        });
                        let ann = match (prev, state) {
                            (Health::Connected | Health::Degraded, Health::Lost) => Some(
                                Announcement::new(
                                    format!("Lost contact with {dname}. Retrying."),
                                    Priority::Critical,
                                    Category::Connection,
                                )
                                .coalesce(format!("health:{device}")),
                            ),
                            (Health::Lost, Health::Connected) => Some(
                                Announcement::new(
                                    format!("Reconnected to {dname}."),
                                    Priority::High,
                                    Category::Connection,
                                )
                                .coalesce(format!("health:{device}")),
                            ),
                            _ => None,
                        };
                        match ann {
                            Some(a) => EngineEvent::Announce(a),
                            None => continue,
                        }
                    }
                    DriverEvent::MeterFrame(frame) => EngineEvent::Meters {
                        device: device.clone(),
                        frame,
                    },
                    DriverEvent::Log(level, text) => {
                        log(level, &dname, &text);
                        continue;
                    }
                };
                let _ = events.send(out);
            }
        });
        self.devices.insert(cfg.device_id, Device { name, driver, health });
        Ok(())
    }

    /// Sets what one watcher (a client or a surface) wants metered: a device and path
    /// prefixes (empty means every meter), or None to stop. Meters stream from a device only
    /// while someone watches it (spec 7.4).
    pub async fn watch_meters(&self, watcher: u64, want: Option<(String, Vec<String>)>) -> Result<(), EngineError> {
        if let Some((device, _)) = &want {
            let d = self.dev(device)?;
            if !d.driver.capabilities().meters {
                return Err(EngineError::Driver(DriverError::Unsupported("meters")));
            }
        }
        let mut w = self.meter_watchers.lock().await;
        let before: Vec<String> = w.values().map(|(d, _)| d.clone()).collect();
        match want {
            Some(x) => w.insert(watcher, x),
            None => w.remove(&watcher),
        };
        // Per device: None means every meter, otherwise the union of prefixes.
        let mut wanted: BTreeMap<String, Option<Vec<String>>> = BTreeMap::new();
        for (device, prefixes) in w.values() {
            let e = wanted.entry(device.clone()).or_insert_with(|| Some(Vec::new()));
            if prefixes.is_empty() {
                *e = None;
            } else if let Some(v) = e {
                v.extend(prefixes.iter().cloned());
            }
        }
        for (device, prefixes) in &wanted {
            let mut list = prefixes.clone().unwrap_or_default();
            list.sort();
            list.dedup();
            self.dev(device)?.driver.meters(MeterRequest::Start(list)).await?;
        }
        for device in before {
            if !wanted.contains_key(&device)
                && let Ok(d) = self.dev(&device)
            {
                d.driver.meters(MeterRequest::Stop).await?;
            }
        }
        Ok(())
    }

    /// All devices.
    pub fn devices(&self) -> Vec<DeviceSummary> {
        self.devices
            .iter()
            .map(|(id, d)| DeviceSummary {
                id: id.clone(),
                kind: d.driver.kind().to_string(),
                name: d.name.clone(),
                health: *d.health.lock().unwrap(),
            })
            .collect()
    }

    /// The driver for a device, for driver-specific calls.
    pub fn driver(&self, device: &str) -> Option<&dyn Driver> {
        self.devices.get(device).map(|d| d.driver.as_ref())
    }

    fn dev(&self, device: &str) -> Result<&Device, EngineError> {
        self.devices
            .get(device)
            .ok_or_else(|| EngineError::UnknownDevice(device.into()))
    }

    /// A device's tree.
    pub fn tree(&self, device: &str) -> Result<Arc<ParamTree>, EngineError> {
        Ok(self.dev(device)?.driver.tree())
    }

    /// Current value.
    pub fn value(&self, id: &ParamId) -> Option<Value> {
        self.devices.get(&id.device)?.driver.value(&id.path)
    }

    /// Every known value on a device.
    pub fn values(&self, device: &str) -> Vec<(ParamId, Value)> {
        let Some(d) = self.devices.get(device) else {
            return vec![];
        };
        let tree = d.driver.tree();
        tree.params()
            .iter()
            .filter_map(|p| {
                let v = d.driver.value(&p.path)?;
                Some((ParamId::new(device, p.path.clone()).ok()?, v))
            })
            .collect()
    }

    fn check_confirm(&self, id: &ParamId, action: PendingAction, token: Option<&str>, name: &str) -> Option<Outcome> {
        let mut confirms = self.confirms.lock().unwrap();
        confirms.retain(|_, p| p.at.elapsed() <= CONFIRM_WINDOW);
        if let Some(t) = token
            && let Some(p) = confirms.get(t)
            && p.id == *id
            && p.action == action
        {
            confirms.remove(t);
            return None;
        }
        let t = token_for(&mut confirms, id, action);
        Some(Outcome::NeedsConfirm {
            token: t,
            text: format!("{name}. Activate again to confirm."),
        })
    }

    /// Sets a value. Dangerous parameters need a confirmation token from a first attempt.
    pub async fn set(&self, id: &ParamId, value: Value, confirm: Option<&str>) -> Result<Outcome, EngineError> {
        let d = self.dev(&id.device)?;
        let tree = d.driver.tree();
        let def = tree
            .param(&id.path)
            .ok_or_else(|| EngineError::UnknownParam(id.to_string()))?;
        if def.dangerous == Danger::Confirm
            && let Some(o) = self.check_confirm(id, PendingAction::Set(value.clone()), confirm, &def.name)
        {
            return Ok(o);
        }
        d.driver.set(&id.path, value).await?;
        Ok(Outcome::Done(d.driver.value(&id.path)))
    }

    /// Steps a value by fine or coarse steps.
    pub async fn nudge(
        &self,
        id: &ParamId,
        steps: i32,
        size: StepSize,
        confirm: Option<&str>,
    ) -> Result<Outcome, EngineError> {
        let d = self.dev(&id.device)?;
        let tree = d.driver.tree();
        let def = tree
            .param(&id.path)
            .ok_or_else(|| EngineError::UnknownParam(id.to_string()))?;
        let cur = d
            .driver
            .value(&id.path)
            .ok_or_else(|| EngineError::NoValue(def.name.clone()))?;
        let next = step_value(def, &cur, steps, size).ok_or_else(|| EngineError::NotSteppable(def.name.clone()))?;
        self.set(id, next, confirm).await
    }

    /// Fires a trigger. Dangerous triggers need a confirmation token.
    pub async fn trigger(&self, id: &ParamId, confirm: Option<&str>) -> Result<Outcome, EngineError> {
        let d = self.dev(&id.device)?;
        let tree = d.driver.tree();
        let def = tree
            .param(&id.path)
            .ok_or_else(|| EngineError::UnknownParam(id.to_string()))?;
        if def.kind != ParamKind::Trigger {
            return Err(EngineError::Driver(DriverError::BadValue(format!(
                "{} is not an action.",
                def.name
            ))));
        }
        if def.dangerous == Danger::Confirm
            && let Some(o) = self.check_confirm(id, PendingAction::Trigger, confirm, &def.name)
        {
            return Ok(o);
        }
        d.driver.trigger(&id.path).await?;
        Ok(Outcome::Done(None))
    }
}

fn token_for(confirms: &mut HashMap<String, PendingConfirm>, id: &ParamId, action: PendingAction) -> String {
    let t = token();
    confirms.insert(
        t.clone(),
        PendingConfirm {
            id: id.clone(),
            action,
            at: Instant::now(),
        },
    );
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use sb_driver_mock::{MockX32, MockX32Options};
    use sb_driver_x32::{X32Driver, X32Options};

    async fn engine() -> (MockX32, Engine) {
        let mock = MockX32::start(MockX32Options::default()).await.unwrap();
        let mut e = Engine::new();
        let cfg = DeviceConfig {
            device_id: "x32-main".into(),
            address: mock.addr(),
            max_messages_per_second: Some(5000),
        };
        e.add_device("Main X32", Box::new(X32Driver::new(X32Options::default())), cfg)
            .await
            .unwrap();
        (mock, e)
    }

    fn id(s: &str) -> ParamId {
        s.parse().unwrap()
    }

    #[tokio::test]
    async fn sets_fan_out_as_events() {
        let (_m, e) = engine().await;
        let mut rx = e.subscribe();
        let out = e
            .set(&id("x32-main:ch/01/mute"), Value::Bool(true), None)
            .await
            .unwrap();
        assert_eq!(out, Outcome::Done(Some(Value::Bool(true))));
        let ev = loop {
            let ev = rx.recv().await.unwrap();
            if matches!(ev, EngineEvent::Value { .. }) {
                break ev;
            }
        };
        assert_eq!(
            ev,
            EngineEvent::Value {
                id: id("x32-main:ch/01/mute"),
                value: Value::Bool(true),
                source: Source::Local
            }
        );
        assert_eq!(e.devices()[0].name, "Main X32");
    }

    #[tokio::test]
    async fn dangerous_set_needs_matching_token() {
        let (m, e) = engine().await;
        let main = id("x32-main:main/st/mute");
        let Outcome::NeedsConfirm { token, text } = e.set(&main, Value::Bool(true), None).await.unwrap() else {
            panic!("expected confirmation")
        };
        assert_eq!(text, "Main stereo mute. Activate again to confirm.");
        // Wrong action with the token does not confirm.
        assert!(matches!(
            e.set(&main, Value::Bool(false), Some(&token)).await.unwrap(),
            Outcome::NeedsConfirm { .. }
        ));
        assert!(matches!(
            e.set(&main, Value::Bool(true), Some("nonsense")).await.unwrap(),
            Outcome::NeedsConfirm { .. }
        ));
        let Outcome::NeedsConfirm { token, .. } = e.set(&main, Value::Bool(true), None).await.unwrap() else {
            panic!()
        };
        assert_eq!(
            e.set(&main, Value::Bool(true), Some(&token)).await.unwrap(),
            Outcome::Done(Some(Value::Bool(true)))
        );
        // A token works once.
        assert!(matches!(
            e.set(&main, Value::Bool(true), Some(&token)).await.unwrap(),
            Outcome::NeedsConfirm { .. }
        ));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(m.get("/main/st/mix/on"), Some(vec![rosc_int(0)]));
    }

    fn rosc_int(i: i32) -> sb_driver_mock::x32::OscArg {
        sb_driver_mock::x32::OscArg::Int(i)
    }

    #[tokio::test]
    async fn scene_trigger_needs_confirmation() {
        let (m, e) = engine().await;
        let s = id("x32-main:scene/002/recall");
        let Outcome::NeedsConfirm { token, .. } = e.trigger(&s, None).await.unwrap() else {
            panic!()
        };
        assert_eq!(e.trigger(&s, Some(&token)).await.unwrap(), Outcome::Done(None));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(m.recalled_scenes(), vec![2]);
    }

    #[tokio::test]
    async fn health_changes_are_announced() {
        let mock = MockX32::start(MockX32Options::default()).await.unwrap();
        let mut e = Engine::new();
        let opts = X32Options {
            heartbeat: Duration::from_millis(50),
            lost_after: Duration::from_millis(200),
            backoff: vec![Duration::from_millis(50)],
            ..Default::default()
        };
        let cfg = DeviceConfig {
            device_id: "x32-main".into(),
            address: mock.addr(),
            max_messages_per_second: None,
        };
        e.add_device("Main X32", Box::new(X32Driver::new(opts)), cfg)
            .await
            .unwrap();
        let mut rx = e.subscribe();
        mock.set_online(false);
        let lost = loop {
            if let EngineEvent::Announce(a) = rx.recv().await.unwrap() {
                break a;
            }
        };
        assert_eq!(lost.text, "Lost contact with Main X32. Retrying.");
        assert_eq!(lost.priority, Priority::Critical);
        mock.set_online(true);
        let back = loop {
            if let EngineEvent::Announce(a) = rx.recv().await.unwrap() {
                break a;
            }
        };
        assert_eq!(back.text, "Reconnected to Main X32.");
    }
}
