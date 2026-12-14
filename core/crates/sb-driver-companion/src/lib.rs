// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Bridge to Bitfocus Companion (spec M8): chosen buttons are triggers and chosen variables
//! are read-only text, over Companion's HTTP remote control API (on by default, port 8000).
//!
//! That API cannot list buttons or push changes, so both are named in the options and
//! variables are polled. A press is never retried: a button that fires twice is worse than
//! one that reports an error.
//!
//! [`satellite`] is a second way in, which follows whole pages and reads out the labels and
//! colours of their buttons. It needs a setting turned on in Companion.

pub mod http;
pub mod satellite;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use sb_driver_api::{
    Capabilities, DeviceConfig, Driver, DriverError, DriverEvent, EventSink, Health, LogLevel, MeterRequest,
    RefreshScope, Result, Source,
};
use sb_model::{Danger, Group, GroupKind, ParamDef, ParamKind, ParamTree, Value};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

/// Companion's default port.
pub const DEFAULT_PORT: u16 = 8000;
/// Waits between attempts after the connection is lost (spec 6.3). The last one repeats.
pub const BACKOFF: [Duration; 4] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
];
/// Spoken value of a variable Companion does not have, or that has no value yet.
pub const NOT_AVAILABLE: &str = "not available";

/// A Companion button, shown as a trigger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Button {
    /// ID used in the parameter path: lowercase letters, digits and hyphens.
    pub id: String,
    /// Spoken name, for example "Start stream".
    pub name: String,
    /// Companion page, from 1.
    pub page: u32,
    /// Row, from 0 at the top. Companion allows negative rows.
    pub row: i32,
    /// Column, from 0 at the left. Companion allows negative columns.
    pub column: i32,
    /// Ask before pressing.
    #[serde(default)]
    pub confirm: bool,
}

/// A Companion variable, shown as read-only text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variable {
    /// ID used in the parameter path: lowercase letters, digits and hyphens.
    pub id: String,
    /// Spoken name, for example "Stream status".
    pub name: String,
    /// Connection label and variable name, as in Companion's $(obs:streaming) but without the
    /// dollar sign and brackets: `obs:streaming`. Custom variables are `custom:name`.
    pub variable: String,
}

/// Driver options from the config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanionOptions {
    /// Buttons.
    #[serde(default)]
    pub buttons: Vec<Button>,
    /// Variables.
    #[serde(default)]
    pub variables: Vec<Variable>,
    /// Milliseconds between polls, at least 100.
    #[serde(default = "default_poll_ms")]
    pub poll_ms: u64,
}

fn default_poll_ms() -> u64 {
    1000
}

impl Default for CompanionOptions {
    fn default() -> Self {
        Self {
            buttons: Vec::new(),
            variables: Vec::new(),
            poll_ms: default_poll_ms(),
        }
    }
}

/// The parameter tree for these options. Errors name the entry at fault.
pub fn build(opts: &CompanionOptions) -> std::result::Result<ParamTree, String> {
    let mut t = ParamTree::new();
    for (path, name) in [("button", "Buttons"), ("variable", "Variables")] {
        t.add_group(Group {
            path: path.into(),
            name: name.into(),
            kind: GroupKind::Device,
            parent: None,
            roles: BTreeMap::new(),
        });
    }
    for b in &opts.buttons {
        if b.page == 0 {
            return Err(format!("{}: Companion pages start at 1.", b.name));
        }
        let mut d = ParamDef::new(path(&t, "button", &b.id, &b.name)?, ParamKind::Trigger, &b.name);
        if b.confirm {
            d.dangerous = Danger::Confirm;
        }
        t.add_param(d);
    }
    for v in &opts.variables {
        if variable_url(&v.variable).is_none() {
            return Err(format!(
                "{}: write the variable as connection, colon, name, for example obs:streaming.",
                v.name
            ));
        }
        let mut d = ParamDef::new(path(&t, "variable", &v.id, &v.name)?, ParamKind::Text, &v.name);
        d.readonly = true;
        t.add_param(d);
    }
    Ok(t)
}

fn path(t: &ParamTree, group: &str, id: &str, name: &str) -> std::result::Result<String, String> {
    let ok = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    if id.is_empty() || !id.chars().all(ok) {
        return Err(format!(
            "{name}: the ID can only use lowercase letters, digits and hyphens."
        ));
    }
    let p = format!("{group}/{id}");
    if t.param(&p).is_some() {
        return Err(format!("Two {group}s have the ID {id}."));
    }
    Ok(p)
}

/// URL path that reads a variable, or None if it is not written as `connection:name`.
fn variable_url(variable: &str) -> Option<String> {
    let (connection, name) = variable.split_once(':')?;
    if connection.is_empty() || name.is_empty() || variable.contains(['$', '(', ')']) {
        return None;
    }
    let name = http::encode(name);
    Some(if connection == "custom" {
        format!("/api/custom-variable/{name}/value")
    } else {
        format!("/api/variable/{}/{name}/value", http::encode(connection))
    })
}

struct Shared {
    opts: CompanionOptions,
    address: SocketAddr,
    tree: Arc<ParamTree>,
    values: Mutex<HashMap<String, Value>>,
    /// Variables already reported as missing, so the log says it once.
    missing: Mutex<HashSet<String>>,
    poll_now: Notify,
    sink: EventSink,
}

impl Shared {
    async fn request(&self, method: &str, path: &str) -> Result<http::Answer> {
        let a = http::request(self.address, method, path)
            .await
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::InvalidData => DriverError::Io(e),
                _ => DriverError::NoResponse(self.address),
            })?;
        if a.status == 403 {
            return Err(DriverError::BadValue(
                "Companion's HTTP API is turned off. Turn it on in Companion's settings.".into(),
            ));
        }
        Ok(a)
    }

    /// Reads every variable once. An error means Companion cannot be used at the moment.
    async fn poll(&self) -> Result<()> {
        if self.opts.variables.is_empty() {
            // Any answer will do: versions before this route existed answer 404.
            self.request("GET", "/api/connections").await?;
        }
        for v in &self.opts.variables {
            let Some(url) = variable_url(&v.variable) else { continue };
            let a = self.request("GET", &url).await?;
            let found = a.status == 200;
            self.note_missing(v, !found);
            let text = a.body.trim();
            let text = if found && !text.is_empty() { text } else { NOT_AVAILABLE };
            let path = format!("variable/{}", v.id);
            let value = Value::Text(text.into());
            let old = self.values.lock().unwrap().insert(path.clone(), value.clone());
            if old.as_ref() != Some(&value) {
                self.emit(DriverEvent::ValueChanged {
                    path,
                    value,
                    source: Source::Device,
                });
            }
        }
        Ok(())
    }

    fn note_missing(&self, v: &Variable, missing: bool) {
        let mut set = self.missing.lock().unwrap();
        if !missing {
            set.remove(&v.id);
        } else if set.insert(v.id.clone()) {
            self.emit(DriverEvent::Log(
                LogLevel::Warn,
                format!("Companion has no variable {} for {}.", v.variable, v.name),
            ));
        }
    }

    fn emit(&self, e: DriverEvent) {
        let _ = self.sink.send(e);
    }
}

async fn poll_loop(s: Arc<Shared>) {
    let every = Duration::from_millis(s.opts.poll_ms.max(100));
    let mut failures = 0;
    loop {
        let wait = match failures {
            0 => every,
            n => BACKOFF[(n - 1).min(BACKOFF.len() - 1)],
        };
        let _ = tokio::time::timeout(wait, s.poll_now.notified()).await;
        match s.poll().await {
            Ok(()) => {
                if failures > 0 {
                    s.emit(DriverEvent::Health(Health::Connected));
                }
                failures = 0;
            }
            Err(e) => {
                if failures == 0 {
                    s.emit(DriverEvent::Log(LogLevel::Error, e.to_string()));
                    s.emit(DriverEvent::Health(Health::Lost));
                }
                failures += 1;
            }
        }
    }
}

/// The Companion driver.
pub struct CompanionDriver {
    opts: CompanionOptions,
    shared: Option<Arc<Shared>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl CompanionDriver {
    /// A driver with these options.
    pub fn new(opts: CompanionOptions) -> Self {
        Self {
            opts,
            shared: None,
            task: None,
        }
    }

    fn shared(&self) -> Result<&Arc<Shared>> {
        self.shared.as_ref().ok_or(DriverError::NotConnected)
    }

    fn stop(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
        self.shared = None;
    }
}

#[async_trait]
impl Driver for CompanionDriver {
    fn kind(&self) -> &'static str {
        "companion"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    async fn connect(&mut self, cfg: &DeviceConfig, sink: EventSink) -> Result<()> {
        self.stop();
        let tree = build(&self.opts).map_err(DriverError::BadValue)?;
        let shared = Arc::new(Shared {
            opts: self.opts.clone(),
            address: cfg.address,
            tree: Arc::new(tree),
            values: Mutex::default(),
            missing: Mutex::default(),
            poll_now: Notify::new(),
            sink,
        });
        shared.poll().await?;
        shared.emit(DriverEvent::Health(Health::Connected));
        self.task = Some(tokio::spawn(poll_loop(shared.clone())));
        self.shared = Some(shared);
        Ok(())
    }

    async fn disconnect(&mut self) -> Result<()> {
        self.stop();
        Ok(())
    }

    fn tree(&self) -> Arc<ParamTree> {
        self.shared
            .as_ref()
            .map_or_else(|| Arc::new(build(&self.opts).unwrap_or_default()), |s| s.tree.clone())
    }

    fn value(&self, path: &str) -> Option<Value> {
        self.shared.as_ref()?.values.lock().unwrap().get(path).cloned()
    }

    async fn set(&self, path: &str, _value: Value) -> Result<()> {
        let def = self
            .shared()?
            .tree
            .param(path)
            .ok_or_else(|| DriverError::UnknownParam(path.into()))?;
        Err(match def.kind {
            ParamKind::Trigger => DriverError::BadValue(format!("{} is an action and has no value.", def.name)),
            _ => DriverError::ReadOnly(def.name.clone()),
        })
    }

    async fn trigger(&self, path: &str) -> Result<()> {
        let s = self.shared()?;
        let b = path
            .strip_prefix("button/")
            .and_then(|id| s.opts.buttons.iter().find(|b| b.id == id))
            .ok_or_else(|| match s.tree.param(path) {
                Some(d) => DriverError::BadValue(format!("{} is not an action.", d.name)),
                None => DriverError::UnknownParam(path.into()),
            })?;
        let url = format!("/api/location/{}/{}/{}/press", b.page, b.row, b.column);
        let a = s.request("POST", &url).await?;
        match a.status {
            200 => {
                // A press often changes a variable. Read them soon rather than at the next poll.
                s.poll_now.notify_one();
                Ok(())
            }
            204 | 404 => Err(DriverError::BadValue(format!(
                "Companion has no button for {} at page {}, row {}, column {}.",
                b.name, b.page, b.row, b.column
            ))),
            code => Err(DriverError::BadValue(format!(
                "Companion answered with error {code} for {}.",
                b.name
            ))),
        }
    }

    async fn refresh(&self, _scope: RefreshScope) -> Result<()> {
        self.shared()?.poll_now.notify_one();
        Ok(())
    }

    async fn meters(&self, _req: MeterRequest) -> Result<()> {
        Err(DriverError::Unsupported("meters"))
    }
}

impl Drop for CompanionDriver {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests;
