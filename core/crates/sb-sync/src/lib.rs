// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Sync protocol (spec section 14): message types, value encoding and a WebSocket
//! transport shared by the server and clients.
//!
//! Every message here has a definition in spec/protocol/messages.schema.json, and tests
//! check that what we send validates against it.

pub mod client;
pub mod transport;

use std::collections::BTreeMap;

use sb_announce::Announcement;
use sb_model::{ParamDef, ParamKind, ParamTree, Value};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

/// Protocol version sent in every hello and welcome.
pub const PROTOCOL_VERSION: &str = "1.0";
/// Default WebSocket port.
pub const DEFAULT_PORT: u16 = 8650;
/// mDNS service type.
pub const MDNS_SERVICE: &str = "_switchboard._tcp.local.";

/// True if a peer's protocol version has the same major version as ours.
pub fn compatible(version: &str) -> bool {
    let major = |v: &str| v.split('.').next().map(str::to_owned);
    major(version).is_some() && major(version) == major(PROTOCOL_VERSION)
}

/// A client's role (spec 9.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Can edit config.
    Admin,
    /// Can use panels.
    Operator,
    /// Read only.
    Viewer,
}

/// What the client can do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Caps {
    /// A screen reader is running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_reader_active: Option<bool>,
    /// Built-in text to speech is available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tts_available: Option<bool>,
    /// Platform name, for example ipados or cli.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
}

/// Step size for nudges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NudgeSize {
    /// Fine step.
    Fine,
    /// Coarse step.
    Coarse,
}

/// Where a change came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeSource {
    /// Set by the server itself.
    Local,
    /// Reported by the device.
    Device,
    /// Set by a client.
    Client,
}

/// Device health.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthState {
    /// Connected.
    Connected,
    /// Unreliable.
    Degraded,
    /// Lost, retrying.
    Lost,
}

/// One value change in a delta.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    /// Full parameter ID.
    pub param: String,
    /// New value, encoded with [`value_to_json`].
    pub value: Json,
    /// Where it came from.
    pub source: ChangeSource,
    /// Server time in milliseconds since the Unix epoch.
    pub ts: u64,
    /// The transaction ID of the set that caused it, sent back to that client only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub txn: Option<String>,
}

/// A device in a snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceInfo {
    /// Device ID.
    pub id: String,
    /// Driver kind.
    pub kind: String,
    /// Name.
    pub name: String,
    /// Model, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Firmware, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firmware: Option<String>,
    /// Health.
    pub health: HealthState,
}

/// A meter frame entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeterFrame {
    /// Parameter ID.
    pub param: String,
    /// Level in dBFS, or null for silence.
    pub db: Option<f64>,
}

/// Every protocol message, both directions (spec 14.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum Message {
    // Client to server.
    Hello {
        protocol: String,
        client_id: String,
        device_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caps: Option<Caps>,
    },
    Pair {
        code: String,
    },
    Subscribe {
        scopes: Vec<String>,
    },
    Set {
        param: String,
        value: Json,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        txn: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        confirm_token: Option<String>,
    },
    Nudge {
        param: String,
        steps: i32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<NudgeSize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        txn: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        confirm_token: Option<String>,
    },
    Trigger {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        param: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        confirm_token: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        txn: Option<String>,
    },
    Preview {
        param: String,
    },
    WhereAmI {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        surface: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        panel: Option<String>,
    },
    ConfigGet,
    ConfigApply {
        ops: Vec<Json>,
        base_rev: u64,
    },
    Undo,
    Redo,
    CapsUpdate {
        caps: Caps,
    },
    MeterWatch {
        params: Vec<String>,
    },
    /// Performance lock (spec 12): only `allow` (parameter, group or `panel:ID` entries)
    /// keeps working until unlocked with the PIN.
    Lock {
        pin: String,
        #[serde(default)]
        allow: Vec<String>,
    },
    Unlock {
        #[serde(default)]
        pin: String,
    },
    /// Learn mode (spec 9.2): report the next parameter moved on the device.
    Learn {
        on: bool,
    },
    /// Sets a shared dashboard variable (spec/dashboards.md 6.1). The server keeps the value
    /// and tells every client.
    VarSet {
        name: String,
        value: Json,
    },
    /// Lists the dashboards the server can resolve for a web or other thin client: built-in
    /// ones, files in the server's dashboards folder, and the themes.
    DashList,
    /// Resolves one view of a dashboard against the live values (spec/dashboards.md, web
    /// client). `source` is {"builtin": ID, "device": DEVICE} or {"file": NAME}. `variables`
    /// are this client's local variables, `pages` the page of each paged repeat. The server
    /// keeps the rules for this connection and answers with dash_view.
    DashView {
        req: u64,
        source: Json,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        theme: Option<String>,
        screen: String,
        view: String,
        #[serde(default)]
        variables: BTreeMap<String, Json>,
        #[serde(default)]
        pages: BTreeMap<String, u32>,
    },
    /// Whole-system snapshots (spec/modular-av.md). `action` is list, save, plan, recall or
    /// delete. `scope` limits save, plan and recall: {devices, prefixes, names}. Answered by
    /// snapshot_reply with the same `req`.
    SnapshotCmd {
        req: u64,
        action: String,
        #[serde(default)]
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<Json>,
    },
    /// Guided surface setup (sb-surface wizard). `action` is start, answer, back or cancel.
    /// Answered by wizard_reply with the same `req`.
    WizardCmd {
        req: u64,
        action: String,
        #[serde(default)]
        text: String,
    },
    // Server to client.
    /// Answer to wizard_cmd: the question to ask, or the finished mapping.
    WizardReply {
        req: u64,
        ok: bool,
        /// A spoken problem with the last answer, or a note about the result.
        #[serde(default)]
        message: String,
        #[serde(default)]
        question: String,
        #[serde(default)]
        options: Vec<String>,
        #[serde(default)]
        done: bool,
        /// The finished mapping, as text, when `done`.
        #[serde(default)]
        mapping: String,
    },
    /// Answer to snapshot_cmd: a sentence to speak, and the snapshot names for list.
    SnapshotReply {
        req: u64,
        ok: bool,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        names: Vec<String>,
    },
    /// Edits a dashboard file on the server (admins only). `action` is one of
    /// {"duplicate": {source, name}}, {"open": {file}}, {"op": {...}} (an sb-ui edit
    /// operation), {"undo": true}, {"redo": true}, {"node": {id}}, {"make": {what, ...}},
    /// {"contrast": {fg, bg, theme}} or {"close": true}. Answered by dash_edited.
    DashEdit {
        req: u64,
        action: Json,
    },
    // Server to client.
    /// Answer to dash_edit: `state` has the file, outline rows, checker sentences and
    /// whether undo and redo are possible; `said` is a sentence to speak.
    DashEdited {
        req: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        said: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<Json>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<Json>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        made: Option<Json>,
    },
    /// Asks for the EQ (`section` "eq"), compressor ("dyn") or gate ("gate") of one strip of
    /// a device, as the same view the apps draw: a spoken summary, the curve and every
    /// parameter path. Answered by dash_graphed with the same `req`.
    DashGraph {
        req: u64,
        device: String,
        strip: String,
        section: String,
    },
    /// Answer to dash_graph. `view` is null if the strip has no such section.
    DashGraphed {
        req: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        view: Option<Json>,
    },
    /// Answer to dash_list.
    DashItems {
        builtins: Vec<Json>,
        files: Vec<Json>,
        themes: Vec<Json>,
    },
    /// Answer to dash_view: the resolved tree, what rules just did, and the checker's
    /// sentences. `error` replaces them all when the view could not be made.
    DashResolved {
        req: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tree: Option<Json>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        effects: Vec<Json>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        issues: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        /// Screens and views of the dashboard, for tabs.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outline: Option<Json>,
    },
    Welcome {
        server_id: String,
        protocol: String,
        role: Role,
        config_rev: u64,
    },
    PairingRequired {
        text: String,
    },
    Paired {
        token: String,
        role: Role,
    },
    Snapshot {
        devices: Vec<DeviceInfo>,
        trees: BTreeMap<String, ParamTree>,
        values: BTreeMap<String, Json>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        config: Option<Json>,
    },
    Delta {
        changes: Vec<Change>,
    },
    Meters {
        frames: Vec<MeterFrame>,
    },
    Announce {
        announcement: WireAnnouncement,
    },
    ConfirmRequired {
        action: String,
        confirm_token: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        txn: Option<String>,
    },
    Config {
        config: Json,
        rev: u64,
    },
    ConfigChanged {
        rev: u64,
        ops: Vec<Json>,
    },
    /// Shared dashboard variable values: all of them after subscribing, then only those that
    /// changed.
    Vars {
        values: BTreeMap<String, Json>,
    },
    LockState {
        locked: bool,
        #[serde(default)]
        allow: Vec<String>,
    },
    Learned {
        param: String,
        name: String,
    },
    Health {
        device: String,
        state: HealthState,
    },
    Error {
        code: String,
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        txn: Option<String>,
    },
}

/// An announcement as sent on the wire (spec 13.1). Target is resolved by the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireAnnouncement {
    /// What to say.
    pub text: String,
    /// Priority.
    pub priority: sb_announce::Priority,
    /// Category.
    pub category: sb_announce::Category,
    /// Interrupt current speech.
    #[serde(default)]
    pub interrupt: bool,
    /// Coalesce key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coalesce_key: Option<String>,
    /// Time to live.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_ms: Option<u64>,
}

impl From<&Announcement> for WireAnnouncement {
    fn from(a: &Announcement) -> Self {
        Self {
            text: a.text.clone(),
            priority: a.priority,
            category: a.category,
            interrupt: a.interrupt,
            coalesce_key: a.coalesce_key.clone(),
            ttl_ms: a.ttl_ms,
        }
    }
}

impl Message {
    /// Builds an error message.
    pub fn error(code: &str, message: impl Into<String>, txn: Option<String>) -> Self {
        Message::Error {
            code: code.into(),
            message: message.into(),
            txn,
        }
    }
}

/// Encodes a model value as JSON. Off (negative infinity) is null.
pub fn value_to_json(v: &Value) -> Json {
    match v {
        Value::Number(n) if n.is_finite() => serde_json::Number::from_f64(*n).map(Json::Number).unwrap_or(Json::Null),
        Value::Number(_) => Json::Null,
        Value::Bool(b) => Json::Bool(*b),
        Value::Enum(s) | Value::Text(s) => Json::String(s.clone()),
        Value::Trigger => Json::Null,
    }
}

/// Decodes a JSON value for a parameter. Messages are speakable.
pub fn value_from_json(def: &ParamDef, j: &Json) -> Result<Value, String> {
    let wrong = || format!("That is the wrong kind of value for {}.", def.name);
    match def.kind {
        ParamKind::Level | ParamKind::Number | ParamKind::Meter => match j {
            Json::Null if def.has_off => Ok(Value::Number(f64::NEG_INFINITY)),
            Json::Number(n) => n.as_f64().map(Value::Number).ok_or_else(wrong),
            _ => Err(wrong()),
        },
        ParamKind::Toggle => j.as_bool().map(Value::Bool).ok_or_else(wrong),
        ParamKind::Enum | ParamKind::Color => j.as_str().map(|s| Value::Enum(s.into())).ok_or_else(wrong),
        ParamKind::Text => j.as_str().map(|s| Value::Text(s.into())).ok_or_else(wrong),
        ParamKind::Trigger => Err(format!("{} is an action.", def.name)),
    }
}

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sb_model::{Range, Unit};
    use std::path::Path;

    fn validator() -> jsonschema::Validator {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/protocol/messages.schema.json");
        let schema: Json = serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
        jsonschema::validator_for(&schema).unwrap()
    }

    fn samples() -> Vec<Message> {
        let mut tree = ParamTree::new();
        let mut d = ParamDef::new("ch/01/fader", ParamKind::Level, "Vocal 1 fader");
        d.unit = Unit::Db;
        d.range = Some(Range { min: -90.0, max: 10.0 });
        d.has_off = true;
        tree.add_param(d);
        vec![
            Message::Hello {
                protocol: PROTOCOL_VERSION.into(),
                client_id: "c1".into(),
                device_name: "Test".into(),
                token: None,
                caps: Some(Caps {
                    screen_reader_active: Some(true),
                    tts_available: None,
                    platform: Some("cli".into()),
                }),
            },
            Message::Pair { code: "123456".into() },
            Message::Subscribe {
                scopes: vec!["x32-main".into()],
            },
            Message::Set {
                param: "x32-main:ch/01/fader".into(),
                value: Json::Null,
                txn: Some("1".into()),
                confirm_token: None,
            },
            Message::Nudge {
                param: "x32-main:ch/01/fader".into(),
                steps: -2,
                size: Some(NudgeSize::Coarse),
                txn: None,
                confirm_token: None,
            },
            Message::Trigger {
                param: Some("x32-main:scene/001/recall".into()),
                action: None,
                confirm_token: Some("t".into()),
                txn: None,
            },
            Message::ConfigGet,
            Message::Undo,
            Message::Welcome {
                server_id: "pi".into(),
                protocol: PROTOCOL_VERSION.into(),
                role: Role::Admin,
                config_rev: 0,
            },
            Message::PairingRequired {
                text: "Enter the code.".into(),
            },
            Message::Paired {
                token: "abc".into(),
                role: Role::Operator,
            },
            Message::Snapshot {
                devices: vec![DeviceInfo {
                    id: "x32-main".into(),
                    kind: "x32".into(),
                    name: "X32".into(),
                    model: Some("X32".into()),
                    firmware: None,
                    health: HealthState::Connected,
                }],
                trees: [("x32-main".to_string(), tree)].into_iter().collect(),
                values: [("x32-main:ch/01/fader".to_string(), Json::Null)].into_iter().collect(),
                config: None,
            },
            Message::Delta {
                changes: vec![Change {
                    param: "x32-main:ch/01/mute".into(),
                    value: Json::Bool(true),
                    source: ChangeSource::Client,
                    ts: 1,
                    txn: Some("9".into()),
                }],
            },
            Message::Announce {
                announcement: (&Announcement::new(
                    "Lost",
                    sb_announce::Priority::Critical,
                    sb_announce::Category::Connection,
                ))
                    .into(),
            },
            Message::ConfirmRequired {
                action: "x32-main:main/st/mute".into(),
                confirm_token: "t".into(),
                text: "Main mute. Activate again to confirm.".into(),
                txn: None,
            },
            Message::Config {
                config: serde_json::json!({"version": 1}),
                rev: 3,
            },
            Message::Health {
                device: "x32-main".into(),
                state: HealthState::Lost,
            },
            Message::error("bad", "Bad.", None),
        ]
    }

    #[test]
    fn every_message_we_send_matches_the_schema() {
        let v = validator();
        for m in samples() {
            let j = serde_json::to_value(&m).unwrap();
            let errors: Vec<String> = v.iter_errors(&j).map(|e| e.to_string()).collect();
            assert!(errors.is_empty(), "{j}: {}", errors.join("; "));
            let back: Message = serde_json::from_value(j).unwrap();
            assert_eq!(back, m);
        }
    }

    #[test]
    fn examples_parse_as_messages() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/protocol/examples");
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            let text = std::fs::read_to_string(&p).unwrap();
            serde_json::from_str::<Message>(&text).unwrap_or_else(|err| panic!("{}: {err}", p.display()));
        }
    }

    #[test]
    fn values_round_trip() {
        let mut d = ParamDef::new("ch/01/fader", ParamKind::Level, "Fader");
        d.has_off = true;
        assert_eq!(value_to_json(&Value::Number(f64::NEG_INFINITY)), Json::Null);
        assert_eq!(value_from_json(&d, &Json::Null), Ok(Value::Number(f64::NEG_INFINITY)));
        assert_eq!(value_from_json(&d, &serde_json::json!(-6.5)), Ok(Value::Number(-6.5)));
        assert!(value_from_json(&d, &Json::Bool(true)).is_err());
    }

    #[test]
    fn version_compatibility() {
        assert!(compatible("1.0"));
        assert!(compatible("1.7"));
        assert!(!compatible("2.0"));
        assert!(!compatible(""));
    }
}
