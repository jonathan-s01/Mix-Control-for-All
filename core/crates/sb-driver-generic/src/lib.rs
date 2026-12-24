// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Generic drivers: one driver, six ways to reach a device (OSC, UDP, TCP, HTTP, MQTT,
//! WebSocket). The device is described in the config by a list of controls, each saying what
//! to send and how to read the value back. No code is needed to add a device.
//!
//! See spec/generic-drivers.md for the full description and for ready-made profiles.

pub mod http;
pub mod osc_tcp;
pub mod profile;
pub mod spec;
pub mod tmpl;

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use rosc::{OscMessage, OscPacket, OscType};
use sb_driver_api::{
    Capabilities, DeviceConfig, Driver, DriverError, DriverEvent, EventSink, Health, LogLevel, MeterRequest,
    RefreshScope, Result, Source,
};
use sb_model::{Group, GroupKind, ParamTree, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message as Frame;

pub use profile::profile_report;
pub use spec::{Control, ControlKind, ControlSpec, Keepalive, Options, Transport, compile};
use tmpl::{Dev, render};

/// Waits between attempts after the connection is lost. The last one repeats.
pub const BACKOFF: [Duration; 5] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(30),
];

/// The parameter tree for these controls.
pub fn build_tree(controls: &[Control]) -> ParamTree {
    let mut t = ParamTree::new();
    t.add_group(Group {
        path: "c".into(),
        name: "Controls".into(),
        kind: GroupKind::Device,
        parent: None,
        roles: BTreeMap::new(),
    });
    for c in controls {
        t.add_param(c.def());
    }
    t
}

enum Out {
    Osc(String, Vec<OscType>),
    Bytes(Vec<u8>),
    Text(String),
    Http {
        method: String,
        path: String,
        body: Option<Vec<u8>>,
    },
    Mqtt {
        topic: String,
        payload: Vec<u8>,
        retain: bool,
    },
}

enum Link {
    Udp {
        sock: Arc<UdpSocket>,
        target: SocketAddr,
    },
    Tcp {
        tx: mpsc::UnboundedSender<Vec<u8>>,
        up: Arc<AtomicBool>,
    },
    Ws {
        tx: mpsc::UnboundedSender<String>,
        up: Arc<AtomicBool>,
    },
    Http,
    Mqtt {
        client: rumqttc::AsyncClient,
        up: Arc<AtomicBool>,
    },
}

struct Shared {
    transport: Transport,
    opts: Options,
    controls: Vec<Control>,
    by_path: HashMap<String, usize>,
    /// OSC address or MQTT topic to the controls that read it.
    by_key: HashMap<String, Vec<usize>>,
    tree: Arc<ParamTree>,
    values: Mutex<HashMap<String, Value>>,
    sink: EventSink,
    address: SocketAddr,
    host: String,
    secret: Option<String>,
    tls: Option<Arc<rustls::ClientConfig>>,
    link: OnceLock<Link>,
}

fn osc_arg_text(a: &OscType) -> Option<String> {
    Some(match a {
        OscType::Float(x) => tmpl::plain(*x as f64),
        OscType::Double(x) => tmpl::plain(*x),
        OscType::Int(x) => x.to_string(),
        OscType::Long(x) => x.to_string(),
        OscType::Bool(b) => (*b as u8).to_string(),
        OscType::String(s) => s.clone(),
        _ => return None,
    })
}

fn json_to_osc(j: &serde_json::Value) -> std::result::Result<OscType, String> {
    Ok(match j {
        serde_json::Value::Bool(b) => OscType::Bool(*b),
        serde_json::Value::String(s) => OscType::String(s.clone()),
        serde_json::Value::Number(n) if n.is_i64() => OscType::Int(n.as_i64().unwrap() as i32),
        serde_json::Value::Number(n) => OscType::Float(n.as_f64().unwrap_or(0.0) as f32),
        _ => return Err("args can only hold numbers, text and true or false.".into()),
    })
}

impl Shared {
    fn emit(&self, e: DriverEvent) {
        let _ = self.sink.send(e);
    }

    fn update(&self, path: &str, value: Value, source: Source) {
        let old = self.values.lock().unwrap().insert(path.to_string(), value.clone());
        if old.as_ref() != Some(&value) || source == Source::Local {
            self.emit(DriverEvent::ValueChanged {
                path: path.into(),
                value,
                source,
            });
        }
    }

    fn apply(&self, idx: usize, text: &str) {
        let c = &self.controls[idx];
        if let Some(v) = tmpl::to_value(c, text) {
            self.update(&c.path, v, Source::Device);
        }
    }

    /// How OSC is framed on a TCP link, when it is OSC over TCP.
    fn osc_framing(&self) -> Option<osc_tcp::Framing> {
        if self.transport != Transport::Osc {
            return None;
        }
        self.opts.osc_framing.as_deref().and_then(osc_tcp::Framing::parse)
    }

    fn on_osc(&self, m: OscMessage) {
        let Some(ids) = self.by_key.get(&m.addr) else { return };
        let Some(text) = m.args.first().and_then(osc_arg_text) else {
            return;
        };
        for &i in ids {
            let c = &self.controls[i];
            if c.regex.is_some() || c.pointer.is_some() {
                if let Some(t) = tmpl::extract(c, &text) {
                    self.apply(i, &t);
                }
            } else {
                self.apply(i, &text);
            }
        }
    }

    fn on_text(&self, text: &str) {
        for (i, c) in self.controls.iter().enumerate() {
            if c.regex.is_none() && c.pointer.is_none() {
                continue;
            }
            if let Some(t) = tmpl::extract(c, text) {
                self.apply(i, &t);
            }
        }
    }

    fn on_mqtt(&self, topic: &str, payload: &[u8]) {
        let Some(ids) = self.by_key.get(topic) else { return };
        let text = String::from_utf8_lossy(payload);
        for &i in ids {
            if let Some(t) = tmpl::extract(&self.controls[i], &text) {
                self.apply(i, &t);
            }
        }
    }

    /// Builds what to send for a control. `value` is None for a request or an action.
    fn compose(&self, idx: usize, value: Option<&Value>, request: bool) -> std::result::Result<Out, String> {
        let c = &self.controls[idx];
        let s = &c.spec;
        let dev = match value {
            Some(v) => tmpl::to_dev(c, v)?,
            None => Dev::Num(0.0),
        };
        // Which template: a request, or one picked by the value, or the plain send.
        let template: &str = if request {
            s.request
                .as_deref()
                .ok_or_else(|| format!("{} has no request.", s.name))?
        } else {
            let special = match value {
                Some(Value::Bool(true)) => s.send_on.as_deref(),
                Some(Value::Bool(false)) => s.send_off.as_deref(),
                Some(Value::Enum(k)) => s.options.iter().find(|o| &o.key == k).and_then(|o| o.send.as_deref()),
                _ => None,
            };
            special
                .or(s.send.as_deref())
                .ok_or_else(|| format!("{} cannot be sent.", s.name))?
        };
        match self.transport {
            Transport::Osc => {
                let args = if request {
                    Vec::new()
                } else if !s.args.is_empty() {
                    s.args
                        .iter()
                        .map(json_to_osc)
                        .collect::<std::result::Result<Vec<_>, _>>()?
                } else {
                    osc_args(c, &dev)
                };
                Ok(Out::Osc(template.to_string(), args))
            }
            Transport::Udp | Transport::Tcp | Transport::Websocket => {
                let text = render(template, &dev)?;
                if self.opts.binary {
                    Ok(Out::Bytes(tmpl::hex_bytes(&text)?))
                } else if self.transport == Transport::Websocket {
                    Ok(Out::Text(text))
                } else {
                    Ok(Out::Bytes(text.into_bytes()))
                }
            }
            Transport::Http => {
                let (m, p) = tmpl::split_request(template);
                let body = match (&s.body, request) {
                    (Some(b), false) => Some(render(b, &dev)?.into_bytes()),
                    _ => None,
                };
                let method = if !m.is_empty() {
                    m.to_string()
                } else if body.is_some() {
                    "POST".into()
                } else {
                    "GET".into()
                };
                let base = self.opts.path.as_deref().unwrap_or("").trim_end_matches('/');
                Ok(Out::Http {
                    method,
                    path: format!("{base}{}", render(p, &dev)?),
                    body,
                })
            }
            Transport::Mqtt if request => Ok(Out::Mqtt {
                topic: template.to_string(),
                payload: Vec::new(),
                retain: false,
            }),
            Transport::Mqtt => {
                let payload = match (&s.body, s.kind) {
                    (Some(b), _) => render(b, &dev)?,
                    (None, ControlKind::Trigger) => String::new(),
                    (None, _) => render("{value}", &dev)?,
                };
                Ok(Out::Mqtt {
                    topic: template.to_string(),
                    payload: payload.into_bytes(),
                    retain: s.retain,
                })
            }
        }
    }

    async fn send(&self, out: Out) -> Result<()> {
        let link = self.link.get().ok_or(DriverError::NotConnected)?;
        let down = DriverError::NoResponse(self.address);
        match (link, out) {
            (Link::Udp { sock, target }, Out::Osc(addr, args)) => {
                let bytes = rosc::encoder::encode(&OscPacket::Message(OscMessage { addr, args }))
                    .map_err(|e| DriverError::BadValue(format!("Could not make the OSC message: {e}")))?;
                sock.send_to(&bytes, target).await?;
                Ok(())
            }
            (Link::Udp { sock, target }, Out::Bytes(b)) => {
                sock.send_to(&b, target).await?;
                Ok(())
            }
            (Link::Tcp { tx, up }, Out::Osc(addr, args)) => {
                if !up.load(Ordering::SeqCst) {
                    return Err(down);
                }
                let f = self
                    .osc_framing()
                    .ok_or_else(|| DriverError::BadValue("OSC over TCP needs osc_framing.".into()))?;
                let bytes = rosc::encoder::encode(&OscPacket::Message(OscMessage { addr, args }))
                    .map_err(|e| DriverError::BadValue(format!("Could not make the OSC message: {e}")))?;
                tx.send(osc_tcp::frame(f, &bytes)).map_err(|_| down)
            }
            (Link::Tcp { tx, up }, Out::Bytes(b)) => {
                if !up.load(Ordering::SeqCst) {
                    return Err(down);
                }
                tx.send(b).map_err(|_| down)
            }
            (Link::Ws { tx, up }, Out::Text(t)) => {
                if !up.load(Ordering::SeqCst) {
                    return Err(down);
                }
                tx.send(t).map_err(|_| down)
            }
            (Link::Mqtt { client, up }, Out::Mqtt { topic, payload, retain }) => {
                if !up.load(Ordering::SeqCst) {
                    return Err(down);
                }
                client
                    .try_publish(topic, rumqttc::QoS::AtMostOnce, retain, payload)
                    .map_err(|_| down)
            }
            (Link::Http, Out::Http { method, path, body }) => {
                let a = self.http(&method, &path, body.as_deref()).await?;
                if a.status >= 400 || a.status == 0 {
                    return Err(DriverError::BadValue(format!(
                        "The device answered with error {}.",
                        a.status
                    )));
                }
                Ok(())
            }
            _ => Err(DriverError::BadValue(
                "That message does not fit this kind of device.".into(),
            )),
        }
    }

    async fn http(&self, method: &str, path: &str, body: Option<&[u8]>) -> Result<http::Answer> {
        let mut headers: Vec<(String, String)> =
            self.opts.headers.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        match (self.opts.auth.as_deref(), &self.secret) {
            (Some("bearer"), Some(t)) => headers.push(("Authorization".into(), format!("Bearer {t}"))),
            (Some("basic"), Some(t)) => {
                let user = self.opts.username.as_deref().unwrap_or("");
                let cred = data_encoding::BASE64.encode(format!("{user}:{t}").as_bytes());
                headers.push(("Authorization".into(), format!("Basic {cred}")));
            }
            _ => {}
        }
        if body.is_some() && !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type")) {
            headers.push(("Content-Type".into(), "application/json".into()));
        }
        let timeout = Duration::from_millis(self.opts.timeout_ms.max(200));
        http::request(
            self.address,
            &self.host,
            method,
            path,
            &headers,
            body,
            timeout,
            self.tls.clone(),
        )
        .await
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::InvalidData => DriverError::Io(e),
            _ => DriverError::NoResponse(self.address),
        })
    }

    /// Asks for the current value of every control that has a request.
    async fn poll(&self) -> Result<()> {
        let mut failed = None;
        for i in 0..self.controls.len() {
            if self.controls[i].spec.request.is_none() {
                continue;
            }
            let out = self.compose(i, None, true).map_err(DriverError::BadValue)?;
            if self.transport == Transport::Http {
                let Out::Http { method, path, .. } = out else { continue };
                match self.http(&method, &path, None).await {
                    Ok(a) if a.status < 400 => {
                        let text = String::from_utf8_lossy(&a.body);
                        if let Some(t) = tmpl::extract(&self.controls[i], &text) {
                            self.apply(i, &t);
                        }
                    }
                    Ok(a) => {
                        failed = Some(DriverError::BadValue(format!(
                            "The device answered with error {}.",
                            a.status
                        )))
                    }
                    Err(e @ DriverError::NoResponse(_)) => {
                        // A dead device: do not wait out the timeout for every control.
                        failed = Some(e);
                        break;
                    }
                    Err(e) => failed = Some(e),
                }
            } else if let Err(e) = self.send(out).await {
                let dead = matches!(e, DriverError::NoResponse(_));
                failed = Some(e);
                if dead {
                    break;
                }
            }
        }
        failed.map_or(Ok(()), Err)
    }
}

/// OSC arguments for a value, by kind and `osc_type`.
fn osc_args(c: &Control, dev: &Dev) -> Vec<OscType> {
    let s = &c.spec;
    let t = s.osc_type.as_deref();
    match (s.kind, dev) {
        (ControlKind::Trigger, _) => Vec::new(),
        (ControlKind::Level | ControlKind::Number, Dev::Num(x)) => match t {
            Some("i") => vec![OscType::Int(x.round() as i32)],
            Some("s") => vec![OscType::String(tmpl::plain(*x))],
            _ => vec![OscType::Float(*x as f32)],
        },
        (ControlKind::Toggle, Dev::Text(w)) => {
            let on = *w == s.on;
            match t {
                Some("T") => vec![OscType::Bool(on)],
                Some("f") => vec![OscType::Float(on as u8 as f32)],
                Some("s") => vec![OscType::String(w.clone())],
                _ => vec![OscType::Int(on as i32)],
            }
        }
        (ControlKind::Enum, Dev::Text(w)) | (ControlKind::Text, Dev::Text(w)) => match (t, w.parse::<i32>()) {
            (Some("s"), _) | (None, Err(_)) | (Some("T" | "f"), Err(_)) => vec![OscType::String(w.clone())],
            (Some("f"), Ok(n)) => vec![OscType::Float(n as f32)],
            (_, Ok(n)) if s.kind == ControlKind::Enum => vec![OscType::Int(n)],
            _ => vec![OscType::String(w.clone())],
        },
        _ => Vec::new(),
    }
}

fn frames(buf: &mut Vec<u8>, delimiter: &[u8], binary: bool) -> Vec<String> {
    if binary {
        let b = std::mem::take(buf);
        return if b.is_empty() { vec![] } else { vec![tmpl::to_hex(&b)] };
    }
    if delimiter.is_empty() {
        let b = std::mem::take(buf);
        return if b.is_empty() {
            vec![]
        } else {
            vec![String::from_utf8_lossy(&b).into_owned()]
        };
    }
    let mut out = Vec::new();
    while let Some(i) = buf.windows(delimiter.len()).position(|w| w == delimiter) {
        let line: Vec<u8> = buf.drain(..i + delimiter.len()).take(i).collect();
        out.push(String::from_utf8_lossy(&line).trim_end_matches('\r').to_string());
    }
    // A device that never ends its lines must not make the buffer grow without end.
    if buf.len() > 1 << 20 {
        buf.clear();
    }
    out
}

async fn tcp_loop(
    shared: Arc<Shared>,
    first: TcpStream,
    mut rx: mpsc::UnboundedReceiver<Vec<u8>>,
    up: Arc<AtomicBool>,
    mut first_report: Option<oneshot::Sender<std::result::Result<(), String>>>,
) {
    let timeout = Duration::from_millis(shared.opts.timeout_ms.max(200));
    let delim = shared.opts.delimiter.clone().into_bytes();
    let mut stream = Some(first);
    let mut fails = 0usize;
    let mut was_lost = false;
    loop {
        let s = match stream.take() {
            Some(s) => s,
            None => match tokio::time::timeout(timeout, TcpStream::connect(shared.address)).await {
                Ok(Ok(s)) => s,
                _ => {
                    tokio::time::sleep(BACKOFF[fails.min(BACKOFF.len() - 1)]).await;
                    fails += 1;
                    continue;
                }
            },
        };
        s.set_nodelay(true).ok();
        // Ask the system to probe a quiet link, so a device that vanished is noticed.
        let ka = socket2::TcpKeepalive::new()
            .with_time(Duration::from_secs(15))
            .with_interval(Duration::from_secs(5));
        let _ = socket2::SockRef::from(&s).set_tcp_keepalive(&ka);
        let (mut rd, mut wr) = s.into_split();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        // PJLink: the projector speaks first, and may want a password worked into every command.
        let mut osc_in = shared.osc_framing().map(osc_tcp::Decoder::new);
        let mut prefix = String::new();
        if shared.opts.auth.as_deref() == Some("pjlink") {
            let checked = match pjlink_greeting(&mut rd, &mut buf, shared.secret.as_deref(), timeout).await {
                Ok(p) if p.is_empty() => Ok(p),
                // With a password, ask one harmless question now, so a wrong password is found
                // here and not by the first real command.
                Ok(p) => pjlink_check(&mut rd, &mut wr, &mut buf, &p, timeout).await.map(|_| p),
                Err(e) => Err(e),
            };
            match checked {
                Ok(p) => prefix = p,
                Err(e) => {
                    if let Some(f) = first_report.take() {
                        // The first connection: tell connect(), which fails with this.
                        let _ = f.send(Err(e));
                        return;
                    }
                    shared.emit(DriverEvent::Log(LogLevel::Error, e));
                    up.store(false, Ordering::SeqCst);
                    was_lost = true;
                    tokio::time::sleep(BACKOFF[BACKOFF.len() - 1]).await;
                    continue;
                }
            }
        }
        if let Some(f) = first_report.take() {
            let _ = f.send(Ok(()));
        }
        // Whatever was queued while the link was down is stale.
        while was_lost && rx.try_recv().is_ok() {}
        up.store(true, Ordering::SeqCst);
        if was_lost {
            shared.emit(DriverEvent::Health(Health::Connected));
        }
        fails = 0;
        loop {
            tokio::select! {
                r = rd.read(&mut chunk) => match r {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if !prefix.is_empty() && buf.is_empty() && chunk[..n].starts_with(b"PJLINK ERRA") {
                            // A wrong password: the projector says so and hangs up.
                            shared.emit(DriverEvent::Log(
                                LogLevel::Error,
                                "The projector refused the password.".into(),
                            ));
                            break;
                        }
                        if let Some(dec) = osc_in.as_mut() {
                            for packet in dec.push(&chunk[..n]) {
                                if let Ok((_, p)) = rosc::decoder::decode_udp(&packet) {
                                    let mut stack = vec![p];
                                    while let Some(p) = stack.pop() {
                                        match p {
                                            OscPacket::Message(m) => shared.on_osc(m),
                                            OscPacket::Bundle(b) => stack.extend(b.content),
                                        }
                                    }
                                }
                            }
                            continue;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        for f in frames(&mut buf, &delim, shared.opts.binary) {
                            shared.on_text(&f);
                        }
                    }
                },
                m = rx.recv() => match m {
                    Some(b) => {
                        let out = [prefix.as_bytes(), &b].concat();
                        if wr.write_all(&out).await.is_err() { break }
                    }
                    None => return,
                },
            }
        }
        up.store(false, Ordering::SeqCst);
        shared.emit(DriverEvent::Health(Health::Lost));
        was_lost = true;
        tokio::time::sleep(BACKOFF[0]).await;
    }
}

/// Reads a PJLink projector's greeting. `PJLINK 0` means no password is needed; `PJLINK 1` and a
/// random number means the MD5 of the number and the password goes in front of every command.
async fn pjlink_greeting(
    rd: &mut tokio::net::tcp::OwnedReadHalf,
    buf: &mut Vec<u8>,
    password: Option<&str>,
    timeout: Duration,
) -> std::result::Result<String, String> {
    let read = async {
        let mut chunk = [0u8; 256];
        loop {
            if let Some(i) = buf.iter().position(|b| *b == b'\r') {
                let line: Vec<u8> = buf.drain(..=i).collect();
                return Ok(String::from_utf8_lossy(&line).trim().to_string());
            }
            match rd.read(&mut chunk).await {
                Ok(0) | Err(_) => return Err("The projector closed the connection.".to_string()),
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
    };
    let line = tokio::time::timeout(timeout, read)
        .await
        .map_err(|_| "The projector did not greet us.".to_string())??;
    pjlink_prefix(&line, password)
}

/// Asks the projector which PJLink class it speaks. A projector that did not like the password
/// answers `PJLINK ERRA` and hangs up.
async fn pjlink_check(
    rd: &mut tokio::net::tcp::OwnedReadHalf,
    wr: &mut tokio::net::tcp::OwnedWriteHalf,
    buf: &mut Vec<u8>,
    prefix: &str,
    timeout: Duration,
) -> std::result::Result<(), String> {
    let work = async {
        wr.write_all(format!("{prefix}%1CLSS ?\r").as_bytes())
            .await
            .map_err(|_| "The projector closed the connection.".to_string())?;
        let mut chunk = [0u8; 256];
        loop {
            if let Some(i) = buf.iter().position(|b| *b == b'\r') {
                let line: Vec<u8> = buf.drain(..=i).collect();
                let line = String::from_utf8_lossy(&line).trim().to_string();
                return if line.starts_with("PJLINK ERRA") {
                    Err("The projector refused the password.".to_string())
                } else {
                    Ok(())
                };
            }
            match rd.read(&mut chunk).await {
                Ok(0) | Err(_) => {
                    return Err("The projector refused the password or closed the connection.".to_string());
                }
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
    };
    tokio::time::timeout(timeout, work)
        .await
        .map_err(|_| "The projector did not answer.".to_string())?
}

/// What goes in front of each command, from the projector's greeting line.
pub fn pjlink_prefix(greeting: &str, password: Option<&str>) -> std::result::Result<String, String> {
    use md5::{Digest, Md5};
    let mut words = greeting.split_whitespace();
    if words.next() != Some("PJLINK") {
        return Err("That is not a PJLink projector.".into());
    }
    match (words.next(), words.next()) {
        (Some("0"), _) => Ok(String::new()),
        (Some("1"), Some(seed)) => {
            let pw = password.ok_or("The projector needs a password. Put it in the device's token file.")?;
            let digest = Md5::digest(format!("{seed}{pw}").as_bytes());
            Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
        }
        (Some("ERRA"), _) => Err("The projector refused the connection (PJLink authentication error).".into()),
        _ => Err("The projector's greeting was not understood.".into()),
    }
}

/// A short text that differs between runs, so two copies of the app do not use the same MQTT
/// client name (a broker drops the older one when a name is used twice).
fn unique_suffix() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let n = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    format!("{:08x}", (n ^ (std::process::id() as u128) << 20) as u32)
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

async fn ws_connect(shared: &Shared) -> std::result::Result<Ws, String> {
    let path = shared.opts.path.as_deref().unwrap_or("/");
    let path = format!("{}{}", if path.starts_with('/') { "" } else { "/" }, path);
    let (url, connector) = match &shared.tls {
        None => (
            format!("ws://{}{path}", shared.address),
            tokio_tungstenite::Connector::Plain,
        ),
        Some(cfg) => (
            format!("wss://{}:{}{path}", shared.host, shared.address.port()),
            tokio_tungstenite::Connector::Rustls(cfg.clone()),
        ),
    };
    let timeout = Duration::from_millis(shared.opts.timeout_ms.max(200));
    let work = async {
        let tcp = TcpStream::connect(shared.address).await.map_err(|e| e.to_string())?;
        tokio_tungstenite::client_async_tls_with_config(url, tcp, None, Some(connector))
            .await
            .map(|(ws, _)| ws)
            .map_err(|e| {
                if e.to_string().contains("certificate") {
                    "the device's certificate is not trusted. If it is home-made, name it in cert_file.".to_string()
                } else {
                    e.to_string()
                }
            })
    };
    tokio::time::timeout(timeout, work)
        .await
        .unwrap_or_else(|_| Err("no answer".into()))
}

async fn ws_loop(shared: Arc<Shared>, first: Ws, mut rx: mpsc::UnboundedReceiver<String>, up: Arc<AtomicBool>) {
    let mut ws = Some(first);
    let mut fails = 0usize;
    let mut was_lost = false;
    loop {
        let s = match ws.take() {
            Some(s) => s,
            None => match ws_connect(&shared).await {
                Ok(s) => s,
                Err(_) => {
                    tokio::time::sleep(BACKOFF[fails.min(BACKOFF.len() - 1)]).await;
                    fails += 1;
                    continue;
                }
            },
        };
        // Whatever was queued while the link was down is stale.
        while was_lost && rx.try_recv().is_ok() {}
        up.store(true, Ordering::SeqCst);
        if was_lost {
            shared.emit(DriverEvent::Health(Health::Connected));
        }
        fails = 0;
        let (mut sink, mut stream) = s.split();
        // A device that has said nothing for a while is pinged; one that stays silent is lost.
        let mut last_rx = std::time::Instant::now();
        let mut ping = tokio::time::interval(Duration::from_secs(5));
        loop {
            tokio::select! {
                _ = ping.tick() => {
                    if last_rx.elapsed() > Duration::from_secs(15) {
                        break;
                    }
                    if sink.send(Frame::Ping(Vec::new().into())).await.is_err() {
                        break;
                    }
                }
                m = stream.next() => match m {
                    Some(Ok(Frame::Text(t))) => {
                        last_rx = std::time::Instant::now();
                        shared.on_text(t.as_str())
                    }
                    Some(Ok(Frame::Close(_))) | Some(Err(_)) | None => break,
                    Some(Ok(_)) => last_rx = std::time::Instant::now(),
                },
                m = rx.recv() => match m {
                    Some(t) => if sink.send(Frame::Text(t.into())).await.is_err() { break },
                    None => return,
                },
            }
        }
        up.store(false, Ordering::SeqCst);
        shared.emit(DriverEvent::Health(Health::Lost));
        was_lost = true;
        tokio::time::sleep(BACKOFF[0]).await;
    }
}

async fn udp_loop(shared: Arc<Shared>, sock: Arc<UdpSocket>, target: SocketAddr) {
    let mut buf = vec![0u8; 65536];
    loop {
        let Ok((n, from)) = sock.recv_from(&mut buf).await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        // Only the device we were told about is listened to.
        if from.ip() != target.ip() {
            continue;
        }
        if shared.transport == Transport::Osc {
            if let Ok((_, packet)) = rosc::decoder::decode_udp(&buf[..n]) {
                let mut stack = vec![packet];
                while let Some(p) = stack.pop() {
                    match p {
                        OscPacket::Message(m) => shared.on_osc(m),
                        OscPacket::Bundle(b) => stack.extend(b.content),
                    }
                }
            }
        } else if shared.opts.binary {
            shared.on_text(&tmpl::to_hex(&buf[..n]));
        } else {
            shared.on_text(String::from_utf8_lossy(&buf[..n]).trim_end_matches(['\r', '\n']));
        }
    }
}

async fn mqtt_loop(
    shared: Arc<Shared>,
    client: rumqttc::AsyncClient,
    mut ev: rumqttc::EventLoop,
    up: Arc<AtomicBool>,
    first: oneshot::Sender<std::result::Result<(), String>>,
) {
    let mut first = Some(first);
    let topics: Vec<String> = shared.by_key.keys().cloned().collect();
    let mut attempt = 0usize;
    loop {
        match ev.poll().await {
            Ok(rumqttc::Event::Incoming(rumqttc::Packet::ConnAck(_))) => {
                // One packet for all topics. Awaiting one subscribe each would block on a full request
                // queue, because this loop is also what empties it.
                if !topics.is_empty() {
                    let filters: Vec<_> = topics
                        .iter()
                        .map(|t| rumqttc::SubscribeFilter::new(t.clone(), rumqttc::QoS::AtMostOnce))
                        .collect();
                    let _ = client.try_subscribe_many(filters);
                }
                up.store(true, Ordering::SeqCst);
                if let Some(f) = first.take() {
                    let _ = f.send(Ok(()));
                } else {
                    shared.emit(DriverEvent::Health(Health::Connected));
                }
                attempt = 0;
            }
            Ok(rumqttc::Event::Incoming(rumqttc::Packet::Publish(p))) => shared.on_mqtt(&p.topic, &p.payload),
            Ok(_) => {}
            Err(e) => {
                if let Some(f) = first.take() {
                    let _ = f.send(Err(e.to_string()));
                    return;
                }
                if up.swap(false, Ordering::SeqCst) {
                    shared.emit(DriverEvent::Health(Health::Lost));
                }
                tokio::time::sleep(BACKOFF[attempt.min(BACKOFF.len() - 1)]).await;
                attempt += 1;
            }
        }
    }
}

/// The generic driver.
pub struct GenericDriver {
    transport: Transport,
    opts: Options,
    controls: Vec<Control>,
    secret: Option<String>,
    host: String,
    shared: Option<Arc<Shared>>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl GenericDriver {
    /// A driver for this transport. `secret` is the contents of the token file, if any: an
    /// HTTP bearer token or an MQTT password. `host` is the name used in HTTP's Host header.
    pub fn new(
        transport: Transport,
        opts: Options,
        controls: &[ControlSpec],
        secret: Option<String>,
        host: &str,
    ) -> std::result::Result<Self, String> {
        let controls = compile(transport, &opts, controls)?;
        Ok(Self {
            transport,
            opts,
            controls,
            secret,
            host: host.into(),
            shared: None,
            tasks: Vec::new(),
        })
    }

    fn shared(&self) -> Result<&Arc<Shared>> {
        self.shared.as_ref().ok_or(DriverError::NotConnected)
    }

    fn stop(&mut self) {
        for t in self.tasks.drain(..) {
            t.abort();
        }
        self.shared = None;
    }
}

#[async_trait]
impl Driver for GenericDriver {
    fn kind(&self) -> &'static str {
        self.transport.name()
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    async fn connect(&mut self, cfg: &DeviceConfig, sink: EventSink) -> Result<()> {
        self.stop();
        let tree = Arc::new(build_tree(&self.controls));
        let by_path = self
            .controls
            .iter()
            .enumerate()
            .map(|(i, c)| (c.path.clone(), i))
            .collect();
        let mut by_key: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, c) in self.controls.iter().enumerate() {
            if let Some(k) = &c.read_key {
                by_key.entry(k.clone()).or_default().push(i);
            }
        }
        let tls = if self.opts.tls {
            let cert = self.opts.cert_file.as_deref().map(std::path::Path::new);
            Some(sb_driver_ha::tls::client_config(cert).map_err(DriverError::BadValue)?)
        } else {
            None
        };
        let shared = Arc::new(Shared {
            transport: self.transport,
            opts: self.opts.clone(),
            controls: self.controls.clone(),
            by_path,
            by_key,
            tree,
            values: Mutex::default(),
            sink,
            address: cfg.address,
            host: self.host.clone(),
            secret: self.secret.clone(),
            tls,
            link: OnceLock::new(),
        });
        let timeout = Duration::from_millis(self.opts.timeout_ms.max(200));
        let mut tasks: Vec<tokio::task::JoinHandle<()>> = Vec::new();
        let link = match self.transport {
            Transport::Osc | Transport::Udp if shared.osc_framing().is_none() => {
                let bind: SocketAddr = if cfg.address.is_ipv4() {
                    ([0, 0, 0, 0], 0).into()
                } else {
                    ([0u16; 8], 0).into()
                };
                let mut bind = bind;
                bind.set_port(self.opts.listen_port.unwrap_or(0));
                let sock = Arc::new(UdpSocket::bind(bind).await?);
                tasks.push(tokio::spawn(udp_loop(shared.clone(), sock.clone(), cfg.address)));
                Link::Udp {
                    sock,
                    target: cfg.address,
                }
            }
            Transport::Tcp | Transport::Osc | Transport::Udp => {
                let s = tokio::time::timeout(timeout, TcpStream::connect(cfg.address))
                    .await
                    .map_err(|_| DriverError::NoResponse(cfg.address))??;
                let (tx, rx) = mpsc::unbounded_channel();
                let up = Arc::new(AtomicBool::new(true));
                let (ftx, frx) = oneshot::channel();
                tasks.push(tokio::spawn(tcp_loop(shared.clone(), s, rx, up.clone(), Some(ftx))));
                match tokio::time::timeout(timeout, frx).await {
                    Ok(Ok(Ok(()))) => {}
                    Ok(Ok(Err(e))) => return Err(DriverError::BadValue(e)),
                    _ => return Err(DriverError::NoResponse(cfg.address)),
                }
                Link::Tcp { tx, up }
            }
            Transport::Websocket => {
                let ws = ws_connect(&shared)
                    .await
                    .map_err(|e| DriverError::BadValue(format!("Could not open the WebSocket: {e}")))?;
                let (tx, rx) = mpsc::unbounded_channel();
                let up = Arc::new(AtomicBool::new(true));
                tasks.push(tokio::spawn(ws_loop(shared.clone(), ws, rx, up.clone())));
                Link::Ws { tx, up }
            }
            Transport::Http => {
                // Only check that something is there. HTTP has no connection to keep.
                tokio::time::timeout(timeout, TcpStream::connect(cfg.address))
                    .await
                    .map_err(|_| DriverError::NoResponse(cfg.address))??;
                Link::Http
            }
            Transport::Mqtt => {
                let id = self
                    .opts
                    .client_id
                    .clone()
                    .unwrap_or_else(|| format!("switchboard-{}-{}", cfg.device_id, unique_suffix()));
                // With TLS the name must be the one the certificate is for.
                let broker = if shared.tls.is_some() {
                    self.host.clone()
                } else {
                    cfg.address.ip().to_string()
                };
                let mut o = rumqttc::MqttOptions::new(id, broker, cfg.address.port());
                if let Some(t) = &shared.tls {
                    o.set_transport(rumqttc::Transport::tls_with_config(rumqttc::TlsConfiguration::Rustls(
                        t.clone(),
                    )));
                }
                o.set_keep_alive(Duration::from_secs(15));
                // The default refuses incoming messages over 10 KB.
                o.set_max_packet_size(256 * 1024, 256 * 1024);
                if let Some(u) = &self.opts.username {
                    o.set_credentials(u.clone(), self.secret.clone().unwrap_or_default());
                }
                let (client, ev) = rumqttc::AsyncClient::new(o, 64);
                let up = Arc::new(AtomicBool::new(false));
                let (tx, rx) = oneshot::channel();
                tasks.push(tokio::spawn(mqtt_loop(
                    shared.clone(),
                    client.clone(),
                    ev,
                    up.clone(),
                    tx,
                )));
                match tokio::time::timeout(timeout, rx).await {
                    Ok(Ok(Ok(()))) => {}
                    Ok(Ok(Err(e))) => {
                        tasks.iter().for_each(|t| t.abort());
                        return Err(DriverError::BadValue(format!(
                            "Could not connect to the MQTT broker: {e}"
                        )));
                    }
                    _ => {
                        tasks.iter().for_each(|t| t.abort());
                        return Err(DriverError::NoResponse(cfg.address));
                    }
                }
                Link::Mqtt { client, up }
            }
        };
        let _ = shared.link.set(link);
        // Keep alive, and ask for values now and then.
        if let Some(k) = self.opts.keepalive.clone() {
            let s = shared.clone();
            tasks.push(tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_millis(k.every_ms.max(100))).await;
                    let out = match s.transport {
                        Transport::Osc => Some(Out::Osc(k.send.clone(), vec![])),
                        Transport::Udp | Transport::Tcp if s.opts.binary => {
                            tmpl::hex_bytes(&k.send).ok().map(Out::Bytes)
                        }
                        Transport::Udp | Transport::Tcp => Some(Out::Bytes(k.send.clone().into_bytes())),
                        Transport::Websocket => Some(Out::Text(k.send.clone())),
                        _ => None,
                    };
                    if let Some(o) = out {
                        let _ = s.send(o).await;
                    }
                }
            }));
        }
        if shared.controls.iter().any(|c| c.spec.request.is_some()) {
            let _ = shared.poll().await;
            let s = shared.clone();
            tasks.push(tokio::spawn(async move {
                let every = Duration::from_millis(s.opts.poll_ms.max(100));
                let mut lost = false;
                loop {
                    tokio::time::sleep(every).await;
                    match s.poll().await {
                        Ok(()) if lost && s.transport == Transport::Http => {
                            lost = false;
                            s.emit(DriverEvent::Health(Health::Connected));
                        }
                        Err(e) if s.transport == Transport::Http && !lost => {
                            lost = true;
                            s.emit(DriverEvent::Log(LogLevel::Error, e.to_string()));
                            s.emit(DriverEvent::Health(Health::Lost));
                        }
                        _ => {}
                    }
                }
            }));
        }
        shared.emit(DriverEvent::Health(Health::Connected));
        self.tasks = tasks;
        self.shared = Some(shared);
        Ok(())
    }

    async fn disconnect(&mut self) -> Result<()> {
        self.stop();
        Ok(())
    }

    fn tree(&self) -> Arc<ParamTree> {
        match &self.shared {
            Some(s) => s.tree.clone(),
            None => Arc::new(build_tree(&self.controls)),
        }
    }

    fn value(&self, path: &str) -> Option<Value> {
        self.shared.as_ref()?.values.lock().unwrap().get(path).cloned()
    }

    async fn set(&self, path: &str, value: Value) -> Result<()> {
        let s = self.shared()?;
        let &i = s
            .by_path
            .get(path)
            .ok_or_else(|| DriverError::UnknownParam(path.into()))?;
        let c = &s.controls[i];
        if c.spec.kind == ControlKind::Trigger {
            return Err(DriverError::BadValue(format!(
                "{} is an action and has no value.",
                c.spec.name
            )));
        }
        if c.spec.readonly {
            return Err(DriverError::ReadOnly(c.spec.name.clone()));
        }
        let out = s.compose(i, Some(&value), false).map_err(DriverError::BadValue)?;
        s.send(out).await?;
        // Show the value as it was sent, after the limits were applied.
        let shown = match (&value, c.spec.min, c.spec.max) {
            (Value::Number(x), Some(lo), Some(hi)) => Value::Number(x.clamp(lo, hi)),
            _ => value,
        };
        s.update(path, shown, Source::Local);
        Ok(())
    }

    async fn trigger(&self, path: &str) -> Result<()> {
        let s = self.shared()?;
        let &i = s
            .by_path
            .get(path)
            .ok_or_else(|| DriverError::UnknownParam(path.into()))?;
        let c = &s.controls[i];
        if c.spec.kind != ControlKind::Trigger {
            return Err(DriverError::BadValue(format!("{} is not an action.", c.spec.name)));
        }
        let out = s.compose(i, None, false).map_err(DriverError::BadValue)?;
        s.send(out).await
    }

    async fn refresh(&self, _scope: RefreshScope) -> Result<()> {
        self.shared()?.poll().await
    }

    async fn meters(&self, _req: MeterRequest) -> Result<()> {
        Err(DriverError::Unsupported("meters"))
    }
}

impl Drop for GenericDriver {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests;
