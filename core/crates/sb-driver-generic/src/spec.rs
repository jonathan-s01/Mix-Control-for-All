// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! What a profile can say: the device's settings and its list of controls. Unknown words are
//! errors, so a typo is caught when the config loads and not by a control that does nothing.

use std::collections::BTreeMap;

use regex::Regex;
use sb_model::{Danger, EnumOption, ParamDef, ParamKind, Range, Steps, ToggleLabels, Unit};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

/// How the device is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transport {
    /// Open Sound Control over UDP.
    Osc,
    /// Plain datagrams.
    Udp,
    /// A TCP connection that stays open.
    Tcp,
    /// HTTP requests.
    Http,
    /// MQTT publish and subscribe.
    Mqtt,
    /// A WebSocket that stays open.
    Websocket,
}

impl Transport {
    /// The transport for a driver name in the config.
    pub fn from_driver(name: &str) -> Option<Self> {
        Some(match name {
            "osc" => Self::Osc,
            "udp" => Self::Udp,
            "tcp" => Self::Tcp,
            "http" => Self::Http,
            "mqtt" => Self::Mqtt,
            "websocket" => Self::Websocket,
            _ => return None,
        })
    }

    /// The driver name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Osc => "osc",
            Self::Udp => "udp",
            Self::Tcp => "tcp",
            Self::Http => "http",
            Self::Mqtt => "mqtt",
            Self::Websocket => "websocket",
        }
    }

    /// The port to use when the config gives none, for transports that have a usual one.
    pub fn default_port(self) -> Option<u16> {
        match self {
            Self::Http | Self::Websocket => Some(80),
            Self::Mqtt => Some(1883),
            _ => None,
        }
    }
}

/// A message sent now and then to keep a link alive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keepalive {
    /// What to send: an OSC address, or text for the other transports.
    pub send: String,
    /// Milliseconds between sends.
    pub every_ms: u64,
}

/// Settings for the whole device, from the `options` object of its config entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    /// Milliseconds between requests for current values (controls with `request`), at least 100.
    #[serde(default = "default_poll")]
    pub poll_ms: u64,
    /// Milliseconds to wait for a connection or an answer.
    #[serde(default = "default_timeout")]
    pub timeout_ms: u64,
    /// What ends a message coming back over TCP or a WebSocket. Empty means each chunk
    /// that arrives is one message.
    #[serde(default = "default_delimiter")]
    pub delimiter: String,
    /// For TCP and UDP: messages are hexadecimal bytes, such as `FF 01 {value:hex}`, and
    /// incoming bytes are shown to patterns as hexadecimal text.
    #[serde(default)]
    pub binary: bool,
    /// OSC and UDP: the local port to listen on, for devices that answer to a fixed port.
    #[serde(default)]
    pub listen_port: Option<u16>,
    /// Something to send now and then.
    #[serde(default)]
    pub keepalive: Option<Keepalive>,
    /// WebSocket: the path to connect to. HTTP: put in front of every request path.
    #[serde(default)]
    pub path: Option<String>,
    /// HTTP: extra headers.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// HTTP: `bearer` sends the token file's contents as a bearer token, `basic` sends the
    /// user name and the token file's contents as the password. TCP: `pjlink` signs in to a
    /// projector with the token file's contents as the password.
    #[serde(default)]
    pub auth: Option<String>,
    /// MQTT and HTTP basic: user name. The password comes from the token file.
    #[serde(default)]
    pub username: Option<String>,
    /// HTTP, WebSocket and MQTT: use an encrypted connection (https, wss, MQTT over TLS). The
    /// host must be the name the certificate is for.
    #[serde(default)]
    pub tls: bool,
    /// With `tls`: a PEM file holding the device's own certificate, for a home-made one.
    #[serde(default)]
    pub cert_file: Option<String>,
    /// OSC: leave out for UDP. `size` (OSC 1.0, a length in front) or `slip` (OSC 1.1) send
    /// OSC over a TCP connection instead.
    #[serde(default)]
    pub osc_framing: Option<String>,
    /// MQTT: client name, if the broker needs a particular one.
    #[serde(default)]
    pub client_id: Option<String>,
}

fn default_poll() -> u64 {
    1000
}
fn default_timeout() -> u64 {
    3000
}
fn default_delimiter() -> String {
    "\n".into()
}

impl Default for Options {
    fn default() -> Self {
        serde_json::from_value(serde_json::json!({})).expect("defaults")
    }
}

/// What sort of control it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlKind {
    /// A level in decibels.
    Level,
    /// A number.
    Number,
    /// On or off.
    Toggle,
    /// One of a list.
    Enum,
    /// Text.
    Text,
    /// An action.
    Trigger,
}

/// One choice of an enum control.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionSpec {
    /// Stable key.
    pub key: String,
    /// Spoken name.
    pub name: String,
    /// What `{value}` becomes for this choice. The key if left out.
    #[serde(default)]
    pub value: Option<String>,
    /// A whole message for this choice, used instead of the control's `send`.
    #[serde(default)]
    pub send: Option<String>,
}

/// One control of the device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControlSpec {
    /// ID: lowercase letters, digits and hyphens.
    pub id: String,
    /// Spoken name.
    pub name: String,
    /// Kind.
    pub kind: ControlKind,
    /// Unit: db, percent, hz, ms, pan or none.
    #[serde(default)]
    pub unit: Option<String>,
    /// Lowest value, in display units.
    #[serde(default)]
    pub min: Option<f64>,
    /// Highest value, in display units.
    #[serde(default)]
    pub max: Option<f64>,
    /// Size of one fine step.
    #[serde(default)]
    pub step: Option<f64>,
    /// Choices, for enums.
    #[serde(default)]
    pub options: Vec<OptionSpec>,
    /// Cannot be changed from the app.
    #[serde(default)]
    pub readonly: bool,
    /// Ask before using.
    #[serde(default)]
    pub confirm: bool,
    /// What to send. OSC: the address. HTTP: `METHOD /path`. MQTT: the topic. Others: the
    /// message. `{value}` is replaced by the value.
    #[serde(default)]
    pub send: Option<String>,
    /// For toggles: a whole message for on, used instead of `send`.
    #[serde(default)]
    pub send_on: Option<String>,
    /// For toggles: a whole message for off.
    #[serde(default)]
    pub send_off: Option<String>,
    /// HTTP body or MQTT payload. MQTT sends `{value}` if left out.
    #[serde(default)]
    pub body: Option<String>,
    /// How to ask for the current value: an OSC address, `METHOD /path` for HTTP, or a message.
    #[serde(default)]
    pub request: Option<String>,
    /// Where the value comes back: an OSC address (the `send` address if left out) or an MQTT
    /// topic.
    #[serde(default)]
    pub read: Option<String>,
    /// How to find the value in what comes back: a regular expression whose first group is the
    /// value, or a JSON pointer such as `/volume`.
    #[serde(default)]
    pub pattern: Option<String>,
    /// The device's number is the display number times this, plus `offset`.
    #[serde(default = "one")]
    pub scale: f64,
    /// See `scale`.
    #[serde(default)]
    pub offset: f64,
    /// The device's text for on.
    #[serde(default = "default_on")]
    pub on: String,
    /// The device's text for off.
    #[serde(default = "default_off")]
    pub off: String,
    /// MQTT: ask the broker to keep the message.
    #[serde(default)]
    pub retain: bool,
    /// OSC: argument type: f (float), i (integer), s (string) or T (true or false).
    #[serde(default)]
    pub osc_type: Option<String>,
    /// OSC: fixed arguments to send, instead of the value.
    #[serde(default)]
    pub args: Vec<Json>,
    /// The scale of a number is logarithmic (frequencies, times).
    #[serde(default)]
    pub log: bool,
    /// The number found by `pattern` is written in hexadecimal.
    #[serde(default)]
    pub read_hex: bool,
}

fn one() -> f64 {
    1.0
}
fn default_on() -> String {
    "1".into()
}
fn default_off() -> String {
    "0".into()
}

/// A control ready to use.
#[derive(Debug, Clone)]
pub struct Control {
    /// The spec.
    pub spec: ControlSpec,
    /// Parameter path.
    pub path: String,
    /// The pattern, if it is a regular expression.
    pub regex: Option<Regex>,
    /// The pattern, if it is a JSON pointer.
    pub pointer: Option<String>,
    /// OSC address or MQTT topic that values come back on.
    pub read_key: Option<String>,
}

impl Control {
    /// The unit named in the spec.
    fn unit(&self) -> Unit {
        match self.spec.unit.as_deref() {
            Some("db") => Unit::Db,
            Some("percent") => Unit::Percent,
            Some("hz") => Unit::Hz,
            Some("ms") => Unit::Ms,
            Some("pan") => Unit::Pan,
            _ => Unit::None,
        }
    }

    /// The parameter definition.
    pub fn def(&self) -> ParamDef {
        let s = &self.spec;
        let kind = match s.kind {
            ControlKind::Level => ParamKind::Level,
            ControlKind::Number => ParamKind::Number,
            ControlKind::Toggle => ParamKind::Toggle,
            ControlKind::Enum => ParamKind::Enum,
            ControlKind::Text => ParamKind::Text,
            ControlKind::Trigger => ParamKind::Trigger,
        };
        let mut d = ParamDef::new(self.path.clone(), kind, s.name.clone());
        d.unit = self.unit();
        d.readonly = s.readonly;
        d.log = s.log;
        if s.confirm {
            d.dangerous = Danger::Confirm;
        }
        match s.kind {
            ControlKind::Level | ControlKind::Number => {
                let (min, max) = (s.min.unwrap_or(0.0), s.max.unwrap_or(100.0));
                d.range = Some(Range { min, max });
                // 0 to 100 is only a stand-in when the control gives no limits. Clients that
                // must pick a starting point (a first step with no value yet) check this tag.
                if s.min.is_none() || s.max.is_none() {
                    d.tags.push("open-range".into());
                }
                let fine = s.step.unwrap_or((max - min) / 100.0);
                d.steps = Some(Steps {
                    fine,
                    coarse: fine * 10.0,
                });
                if s.kind == ControlKind::Level && d.unit == Unit::None {
                    d.unit = Unit::Db;
                }
            }
            ControlKind::Toggle => {
                d.toggle_labels = Some(ToggleLabels {
                    on: "on".into(),
                    off: "off".into(),
                });
            }
            ControlKind::Enum => {
                d.options = s
                    .options
                    .iter()
                    .map(|o| EnumOption {
                        key: o.key.clone(),
                        label: o.name.clone(),
                    })
                    .collect();
            }
            _ => {}
        }
        d
    }
}

/// Checks every control and prepares it. Errors name the control at fault.
pub fn compile(transport: Transport, opts: &Options, controls: &[ControlSpec]) -> Result<Vec<Control>, String> {
    if opts.poll_ms < 100 {
        return Err("poll_ms must be at least 100.".into());
    }
    match (opts.auth.as_deref(), transport) {
        (None, _) | (Some("bearer" | "basic"), Transport::Http) | (Some("pjlink"), Transport::Tcp) => {}
        _ => return Err("auth can be bearer or basic for http, or pjlink for tcp.".into()),
    }
    if let Some(f) = &opts.osc_framing {
        if transport != Transport::Osc {
            return Err("osc_framing is only for osc devices.".into());
        }
        if crate::osc_tcp::Framing::parse(f).is_none() {
            return Err("osc_framing must be size (OSC 1.0) or slip (OSC 1.1).".into());
        }
    }
    if opts.tls && !matches!(transport, Transport::Http | Transport::Websocket | Transport::Mqtt) {
        return Err("tls works with http, websocket and mqtt.".into());
    }
    if opts.cert_file.is_some() && !opts.tls {
        return Err("it has a cert_file but tls is not on.".into());
    }
    let mut out: Vec<Control> = Vec::new();
    for s in controls {
        let n = &s.name;
        let id_ok = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        if s.id.is_empty() || !s.id.chars().all(id_ok) {
            return Err(format!(
                "{n}: the ID can only use lowercase letters, digits and hyphens."
            ));
        }
        if out.iter().any(|c| c.spec.id == s.id) {
            return Err(format!("Two controls have the ID {}.", s.id));
        }
        if n.trim().is_empty() {
            return Err(format!("The control {} needs a name.", s.id));
        }
        if s.scale == 0.0 || !s.scale.is_finite() {
            return Err(format!("{n}: scale cannot be zero."));
        }
        if let (Some(lo), Some(hi)) = (s.min, s.max)
            && lo >= hi
        {
            return Err(format!("{n}: min must be lower than max."));
        }
        if s.kind == ControlKind::Enum {
            if s.options.len() < 2 {
                return Err(format!("{n}: an enum needs at least two options."));
            }
            for (i, o) in s.options.iter().enumerate() {
                if s.options[..i].iter().any(|p| p.key == o.key) {
                    return Err(format!("{n}: two options have the key {}.", o.key));
                }
            }
        }
        let has_send = s.send.is_some()
            || (s.kind == ControlKind::Toggle && s.send_on.is_some() && s.send_off.is_some())
            || (s.kind == ControlKind::Enum && s.options.iter().all(|o| o.send.is_some()));
        if !has_send && !s.readonly {
            return Err(format!("{n}: it needs send, or has to be readonly."));
        }
        if s.kind == ControlKind::Trigger && s.readonly {
            return Err(format!("{n}: an action cannot be readonly."));
        }
        let osc_type_ok = |t: &str| matches!(t, "f" | "i" | "s" | "T");
        if let Some(t) = &s.osc_type
            && !osc_type_ok(t)
        {
            return Err(format!("{n}: osc_type must be f, i, s or T."));
        }
        if let Some(u) = &s.unit
            && !matches!(u.as_str(), "db" | "percent" | "hz" | "ms" | "pan" | "none")
        {
            return Err(format!("{n}: the unit must be db, percent, hz, ms, pan or none."));
        }
        let (regex, pointer) = match s.pattern.as_deref() {
            Some(p) if p.starts_with('/') => (None, Some(p.to_string())),
            Some(p) => {
                let re = Regex::new(p).map_err(|e| format!("{n}: the pattern is not valid: {e}"))?;
                if re.captures_len() < 2 {
                    return Err(format!("{n}: the pattern needs a group in brackets around the value."));
                }
                (Some(re), None)
            }
            None => (None, None),
        };
        let read_key = match transport {
            Transport::Osc => s.read.clone().or_else(|| s.send.clone()).or_else(|| s.request.clone()),
            Transport::Mqtt => s.read.clone(),
            _ => None,
        };
        match transport {
            Transport::Osc => {
                if let Some(a) = s.send.as_ref().or(s.request.as_ref()).or(s.read.as_ref())
                    && !a.starts_with('/')
                {
                    return Err(format!("{n}: an OSC address starts with a slash."));
                }
            }
            Transport::Http => {
                for t in [&s.send, &s.request].into_iter().flatten() {
                    if crate::tmpl::split_request(t).1.is_empty() {
                        return Err(format!(
                            "{n}: write the request as a method and a path, such as GET /status."
                        ));
                    }
                }
                if s.read.is_some() {
                    return Err(format!("{n}: HTTP reads with request and pattern, not read."));
                }
            }
            Transport::Mqtt => {
                if s.send
                    .as_deref()
                    .is_some_and(|t| t.is_empty() || t.contains(['+', '#']))
                {
                    return Err(format!("{n}: the topic to send to cannot be empty or use wildcards."));
                }
                if s.read
                    .as_deref()
                    .is_some_and(|t| t.is_empty() || t.contains(['+', '#']))
                {
                    return Err(format!(
                        "{n}: the topic to read cannot be empty or use wildcards (it would be followed but never matched)."
                    ));
                }
                if s.request
                    .as_deref()
                    .is_some_and(|t| t.is_empty() || t.contains(['+', '#']))
                {
                    return Err(format!("{n}: the topic to ask on cannot be empty or use wildcards."));
                }
            }
            Transport::Udp | Transport::Tcp | Transport::Websocket => {
                if s.read.is_some() {
                    return Err(format!("{n}: read is only for OSC and MQTT; use pattern."));
                }
            }
        }
        if opts.binary {
            if !matches!(transport, Transport::Tcp | Transport::Udp) {
                return Err("binary only works with tcp and udp.".into());
            }
            for t in [&s.send, &s.send_on, &s.send_off, &s.request].into_iter().flatten() {
                crate::tmpl::hex_bytes(&crate::tmpl::render(t, &crate::tmpl::Dev::Num(0.0))?)
                    .map_err(|e| format!("{n}: {e}"))?;
            }
        }
        out.push(Control {
            path: format!("c/{}", s.id),
            spec: s.clone(),
            regex,
            pointer,
            read_key,
        });
    }
    Ok(out)
}
