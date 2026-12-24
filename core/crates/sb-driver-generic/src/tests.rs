// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

#![allow(clippy::type_complexity, clippy::while_let_loop)]

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rosc::{OscMessage, OscPacket, OscType};
use sb_driver_api::{DeviceConfig, Driver, DriverEvent, Health, Source};
use sb_model::Value;
use serde_json::{Value as Json, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, UdpSocket};
use tokio::sync::mpsc;

use crate::GenericDriver;
use crate::spec::{ControlSpec, Options, Transport, compile};

type Events = mpsc::UnboundedReceiver<DriverEvent>;

trait Io: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin + 'static {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin + 'static> Io for T {}

/// A home-made certificate for `dev.test` marked as an authority (as the usual openssl command
/// does), its file in `dir`, and an acceptor that presents it.
fn make_cert(dir: &std::path::Path) -> (tokio_rustls::TlsAcceptor, String) {
    use rustls::pki_types::PrivateKeyDer;
    let key = rcgen::KeyPair::generate().unwrap();
    let mut params = rcgen::CertificateParams::new(vec!["dev.test".into(), "localhost".into()]).unwrap();
    params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    let cert = params.self_signed(&key).unwrap();
    let file = dir.join("cert.pem");
    std::fs::write(&file, cert.pem()).unwrap();
    let server = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.der().clone()],
            PrivateKeyDer::try_from(key.serialize_der()).unwrap(),
        )
        .unwrap();
    (
        tokio_rustls::TlsAcceptor::from(Arc::new(server)),
        file.to_string_lossy().into_owned(),
    )
}

async fn maybe_tls(acceptor: &Option<tokio_rustls::TlsAcceptor>, s: tokio::net::TcpStream) -> Option<Box<dyn Io>> {
    match acceptor {
        Some(a) => a.accept(s).await.ok().map(|t| Box::new(t) as Box<dyn Io>),
        None => Some(Box::new(s)),
    }
}

fn specs(j: Json) -> Vec<ControlSpec> {
    serde_json::from_value(j).expect("controls")
}

fn opts(j: Json) -> Options {
    serde_json::from_value(j).expect("options")
}

async fn connect(t: Transport, o: Json, controls: Json, addr: SocketAddr) -> (GenericDriver, Events) {
    connect_with(t, o, controls, addr, None).await.expect("connect")
}

async fn connect_with(
    t: Transport,
    o: Json,
    controls: Json,
    addr: SocketAddr,
    secret: Option<&str>,
) -> sb_driver_api::Result<(GenericDriver, Events)> {
    let mut d =
        GenericDriver::new(t, opts(o), &specs(controls), secret.map(String::from), "device.local").expect("profile");
    let (tx, rx) = mpsc::unbounded_channel();
    d.connect(
        &DeviceConfig {
            device_id: "dev".into(),
            address: addr,
            max_messages_per_second: None,
        },
        tx,
    )
    .await?;
    Ok((d, rx))
}

async fn wait(rx: &mut Events, f: impl Fn(&DriverEvent) -> bool) -> DriverEvent {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let e = rx.recv().await.expect("driver stopped");
            if f(&e) {
                return e;
            }
        }
    })
    .await
    .expect("event did not come")
}

fn changed(path: &'static str, v: Value) -> impl Fn(&DriverEvent) -> bool {
    move |e| matches!(e, DriverEvent::ValueChanged { path: p, value, source: Source::Device } if p == path && *value == v)
}

// ---------------------------------------------------------------- profile checks

#[test]
fn profile_mistakes_are_named() {
    let t = |c: Json| compile(Transport::Osc, &Options::default(), &specs(c)).unwrap_err();
    assert!(t(json!([{"id":"a","name":"A","kind":"toggle"}])).contains("send"));
    assert!(t(json!([{"id":"A b","name":"A","kind":"toggle","send":"/a"}])).contains("lowercase"));
    assert!(t(json!([{"id":"a","name":"A","kind":"toggle","send":"a"}])).contains("slash"));
    assert!(
        t(json!([{"id":"a","name":"A","kind":"enum","send":"/a","options":[{"key":"x","name":"X"}]}]))
            .contains("two options")
    );
    assert!(t(json!([{"id":"a","name":"A","kind":"number","send":"/a","pattern":"(["}])).contains("pattern"));
    assert!(t(json!([{"id":"a","name":"A","kind":"number","send":"/a","pattern":"x"}])).contains("group"));
    assert!(t(json!([{"id":"a","name":"A","kind":"number","send":"/a","min":5,"max":1}])).contains("min"));
    assert!(
        t(json!([{"id":"a","name":"A","kind":"number","send":"/a"},{"id":"a","name":"B","kind":"number","send":"/b"}]))
            .contains("Two controls")
    );
    assert!(t(json!([{"id":"a","name":"A","kind":"number","send":"/a","osc_type":"q"}])).contains("osc_type"));
    // A word that is not a setting is an error, not silently ignored.
    assert!(
        serde_json::from_value::<Vec<ControlSpec>>(json!([{"id":"a","name":"A","kind":"number","sned":"/a"}])).is_err()
    );
    assert!(serde_json::from_value::<Options>(json!({"poll":5})).is_err());
    let h = |c: Json| compile(Transport::Http, &Options::default(), &specs(c)).unwrap_err();
    assert!(h(json!([{"id":"a","name":"A","kind":"number","send":""}])).contains("method"));
    let b = compile(
        Transport::Tcp,
        &opts(json!({"binary":true})),
        &specs(json!([{"id":"a","name":"A","kind":"number","send":"ZZ {value:hex}"}])),
    );
    assert!(b.unwrap_err().contains("hexadecimal"));
}

// ---------------------------------------------------------------- OSC

struct OscDevice {
    sock: Arc<UdpSocket>,
    seen: Arc<Mutex<Vec<OscMessage>>>,
    from: Arc<Mutex<Option<SocketAddr>>>,
}

impl OscDevice {
    async fn start() -> Self {
        let sock = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let from = Arc::new(Mutex::new(None));
        let (s, sn, f) = (sock.clone(), seen.clone(), from.clone());
        tokio::spawn(async move {
            let mut buf = vec![0u8; 2048];
            while let Ok((n, a)) = s.recv_from(&mut buf).await {
                *f.lock().unwrap() = Some(a);
                if let Ok((_, OscPacket::Message(m))) = rosc::decoder::decode_udp(&buf[..n]) {
                    sn.lock().unwrap().push(m);
                }
            }
        });
        Self { sock, seen, from }
    }
    fn addr(&self) -> SocketAddr {
        self.sock.local_addr().unwrap()
    }
    async fn wait_for(&self, n: usize) -> Vec<OscMessage> {
        for _ in 0..200 {
            if self.seen.lock().unwrap().len() >= n {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        self.seen.lock().unwrap().clone()
    }
    async fn say(&self, addr: &str, args: Vec<OscType>) {
        let to = (*self.from.lock().unwrap()).expect("driver has not sent anything yet");
        let b = rosc::encoder::encode(&OscPacket::Message(OscMessage {
            addr: addr.into(),
            args,
        }))
        .unwrap();
        self.sock.send_to(&b, to).await.unwrap();
    }
}

fn osc_controls() -> Json {
    json!([
        {"id":"vol","name":"Volume","kind":"level","send":"/vol","min":-60,"max":10,"request":"/vol/get"},
        {"id":"mute","name":"Mute","kind":"toggle","send":"/mute"},
        {"id":"go","name":"Go","kind":"trigger","send":"/go"},
        {"id":"scene","name":"Scene","kind":"number","send":"/scene","osc_type":"i","min":1,"max":20},
        {"id":"name","name":"Name","kind":"text","send":"/name"},
        {"id":"src","name":"Source","kind":"enum","send":"/src","options":[{"key":"hdmi","name":"HDMI","value":"1"},{"key":"sdi","name":"SDI","value":"2"}]},
        {"id":"pct","name":"Percent","kind":"number","send":"/pct","min":0,"max":100,"scale":0.01}
    ])
}

#[tokio::test]
async fn osc_sends_what_each_kind_needs() {
    let dev = OscDevice::start().await;
    let (d, _rx) = connect(Transport::Osc, json!({}), osc_controls(), dev.addr()).await;
    d.set("c/vol", Value::Number(-6.5)).await.unwrap();
    d.set("c/mute", Value::Bool(true)).await.unwrap();
    d.trigger("c/go").await.unwrap();
    d.set("c/scene", Value::Number(3.4)).await.unwrap();
    d.set("c/name", Value::Text("Hi".into())).await.unwrap();
    d.set("c/src", Value::Enum("sdi".into())).await.unwrap();
    d.set("c/pct", Value::Number(50.0)).await.unwrap();
    let m = dev.wait_for(7).await;
    let got: Vec<(String, Vec<OscType>)> = m
        .into_iter()
        .filter(|m| m.addr != "/vol/get")
        .map(|m| (m.addr, m.args))
        .collect();
    assert_eq!(got[0], ("/vol".into(), vec![OscType::Float(-6.5)]));
    assert_eq!(got[1], ("/mute".into(), vec![OscType::Int(1)]));
    assert_eq!(got[2], ("/go".into(), vec![]));
    assert_eq!(got[3], ("/scene".into(), vec![OscType::Int(3)]));
    assert_eq!(got[4], ("/name".into(), vec![OscType::String("Hi".into())]));
    assert_eq!(got[5], ("/src".into(), vec![OscType::Int(2)]));
    // Scale: the display number is 50, the device's number is 0.5.
    assert_eq!(got[6], ("/pct".into(), vec![OscType::Float(0.5)]));
}

#[tokio::test]
async fn osc_follows_what_the_device_says_and_asks_for_values() {
    let dev = OscDevice::start().await;
    let (d, mut rx) = connect(Transport::Osc, json!({"poll_ms":100}), osc_controls(), dev.addr()).await;
    // The request goes out at connect, so the device learns where to answer.
    let m = dev.wait_for(1).await;
    assert_eq!(m[0].addr, "/vol/get");
    dev.say("/vol", vec![OscType::Float(-12.0)]).await;
    wait(&mut rx, changed("c/vol", Value::Number(-12.0))).await;
    dev.say("/mute", vec![OscType::Int(1)]).await;
    wait(&mut rx, changed("c/mute", Value::Bool(true))).await;
    dev.say("/mute", vec![OscType::Bool(false)]).await;
    wait(&mut rx, changed("c/mute", Value::Bool(false))).await;
    dev.say("/src", vec![OscType::Int(1)]).await;
    wait(&mut rx, changed("c/src", Value::Enum("hdmi".into()))).await;
    dev.say("/pct", vec![OscType::Float(0.25)]).await;
    wait(&mut rx, changed("c/pct", Value::Number(25.0))).await;
    assert_eq!(d.value("c/vol"), Some(Value::Number(-12.0)));
    // And it keeps asking.
    assert!(dev.wait_for(3).await.iter().filter(|m| m.addr == "/vol/get").count() >= 2);
}

#[tokio::test]
async fn osc_levels_are_kept_in_range_and_wrong_values_are_refused() {
    let dev = OscDevice::start().await;
    let (d, _rx) = connect(Transport::Osc, json!({}), osc_controls(), dev.addr()).await;
    d.set("c/vol", Value::Number(99.0)).await.unwrap();
    assert_eq!(d.value("c/vol"), Some(Value::Number(10.0)));
    let m = dev.wait_for(2).await;
    assert!(
        m.iter()
            .any(|m| m.addr == "/vol" && m.args == vec![OscType::Float(10.0)])
    );
    assert!(d.set("c/vol", Value::Bool(true)).await.is_err());
    assert!(d.set("c/go", Value::Trigger).await.is_err());
    assert!(d.trigger("c/vol").await.is_err());
    assert!(d.set("c/none", Value::Number(1.0)).await.is_err());
}

#[tokio::test]
async fn osc_fixed_arguments_and_toggle_types() {
    let dev = OscDevice::start().await;
    let controls = json!([
        {"id":"cue","name":"Cue","kind":"trigger","send":"/cue","args":[3,"main",0.5,true]},
        {"id":"on","name":"On","kind":"toggle","send":"/on","osc_type":"T"},
        {"id":"f","name":"F","kind":"toggle","send":"/f","osc_type":"f"}
    ]);
    let (d, _rx) = connect(Transport::Osc, json!({}), controls, dev.addr()).await;
    d.trigger("c/cue").await.unwrap();
    d.set("c/on", Value::Bool(true)).await.unwrap();
    d.set("c/f", Value::Bool(true)).await.unwrap();
    let m = dev.wait_for(3).await;
    assert_eq!(
        m[0].args,
        vec![
            OscType::Int(3),
            OscType::String("main".into()),
            OscType::Float(0.5),
            OscType::Bool(true)
        ]
    );
    assert_eq!(m[1].args, vec![OscType::Bool(true)]);
    assert_eq!(m[2].args, vec![OscType::Float(1.0)]);
}

#[tokio::test]
async fn osc_keepalive_is_sent() {
    let dev = OscDevice::start().await;
    let (_d, _rx) = connect(
        Transport::Osc,
        json!({"keepalive":{"send":"/xremote","every_ms":100}}),
        json!([{"id":"a","name":"A","kind":"number","send":"/a"}]),
        dev.addr(),
    )
    .await;
    let m = dev.wait_for(2).await;
    assert!(m.iter().filter(|m| m.addr == "/xremote").count() >= 2);
}

// ---------------------------------------------------------------- UDP text and binary

#[tokio::test]
async fn udp_text_and_binary() {
    let dev = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let addr = dev.local_addr().unwrap();
    let controls = json!([
        {"id":"vol","name":"Volume","kind":"number","send":"VOL {value:int}\r\n","min":0,"max":100,"pattern":"^VOL=(\\d+)"}
    ]);
    let (d, mut rx) = connect(Transport::Udp, json!({}), controls, addr).await;
    d.set("c/vol", Value::Number(42.4)).await.unwrap();
    let mut buf = [0u8; 100];
    let (n, from) = dev.recv_from(&mut buf).await.unwrap();
    assert_eq!(&buf[..n], b"VOL 42\r\n");
    dev.send_to(b"VOL=17\r\n", from).await.unwrap();
    wait(&mut rx, changed("c/vol", Value::Number(17.0))).await;

    let dev2 = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let controls = json!([
        {"id":"fader","name":"Fader","kind":"number","send":"A5 01 {value:hex} 5A","min":0,"max":255,"read_hex":true,"pattern":"^A502([0-9A-F]{2})"}
    ]);
    let (d2, mut rx2) = connect(
        Transport::Udp,
        json!({"binary":true}),
        controls,
        dev2.local_addr().unwrap(),
    )
    .await;
    d2.set("c/fader", Value::Number(171.0)).await.unwrap();
    let (n, from) = dev2.recv_from(&mut buf).await.unwrap();
    assert_eq!(&buf[..n], &[0xA5, 0x01, 0xAB, 0x5A]);
    dev2.send_to(&[0xA5, 0x02, 0x10], from).await.unwrap();
    wait(&mut rx2, changed("c/fader", Value::Number(16.0))).await;
}

// ---------------------------------------------------------------- TCP

struct TcpDevice {
    listener: TcpListener,
}

impl TcpDevice {
    async fn start() -> Self {
        Self {
            listener: TcpListener::bind("127.0.0.1:0").await.unwrap(),
        }
    }
    fn addr(&self) -> SocketAddr {
        self.listener.local_addr().unwrap()
    }
}

#[tokio::test]
async fn tcp_sends_lines_reads_lines_and_reconnects() {
    let dev = TcpDevice::start().await;
    let controls = json!([
        {"id":"input","name":"Input","kind":"enum","options":[
            {"key":"hdmi1","name":"HDMI 1","value":"31","send":"%1INPT 31\r"},
            {"key":"hdmi2","name":"HDMI 2","value":"32","send":"%1INPT 32\r"}],
         "pattern":"^%1INPT=(\\d+)"},
        {"id":"power","name":"Power","kind":"toggle","send_on":"%1POWR 1\r","send_off":"%1POWR 0\r","request":"%1POWR ?\r","pattern":"^%1POWR=(\\d)"}
    ]);
    let (d, mut rx) = connect(
        Transport::Tcp,
        json!({"delimiter":"\r","poll_ms":100}),
        controls,
        dev.addr(),
    )
    .await;
    let (mut s, _) = dev.listener.accept().await.unwrap();
    let mut buf = [0u8; 200];
    // The first request is the poll at connect.
    let n = s.read(&mut buf).await.unwrap();
    assert_eq!(&buf[..n], b"%1POWR ?\r");
    s.write_all(b"%1POWR=1\r").await.unwrap();
    wait(&mut rx, changed("c/power", Value::Bool(true))).await;
    d.set("c/power", Value::Bool(false)).await.unwrap();
    let mut got = Vec::new();
    while !got.windows(9).any(|w| w == b"%1POWR 0\r") {
        let n = s.read(&mut buf).await.unwrap();
        got.extend_from_slice(&buf[..n]);
    }
    d.set("c/input", Value::Enum("hdmi2".into())).await.unwrap();
    while !got.windows(10).any(|w| w == b"%1INPT 32\r") {
        let n = s.read(&mut buf).await.unwrap();
        got.extend_from_slice(&buf[..n]);
    }
    // Two messages in one packet, and one split in two.
    s.write_all(b"%1INPT=31\r%1IN").await.unwrap();
    wait(&mut rx, changed("c/input", Value::Enum("hdmi1".into()))).await;
    s.write_all(b"PT=32\r").await.unwrap();
    wait(&mut rx, changed("c/input", Value::Enum("hdmi2".into()))).await;

    // The connection drops, and comes back by itself.
    drop(s);
    wait(&mut rx, |e| matches!(e, DriverEvent::Health(Health::Lost))).await;
    let (_s2, _) = tokio::time::timeout(Duration::from_secs(10), dev.listener.accept())
        .await
        .unwrap()
        .unwrap();
    wait(&mut rx, |e| matches!(e, DriverEvent::Health(Health::Connected))).await;
    d.set("c/power", Value::Bool(true)).await.unwrap();
}

#[tokio::test]
async fn tcp_set_fails_clearly_while_down() {
    let dev = TcpDevice::start().await;
    let (d, mut rx) = connect(
        Transport::Tcp,
        json!({}),
        json!([{"id":"a","name":"A","kind":"text","send":"{value}\n"}]),
        dev.addr(),
    )
    .await;
    let (s, _) = dev.listener.accept().await.unwrap();
    drop(s);
    wait(&mut rx, |e| matches!(e, DriverEvent::Health(Health::Lost))).await;
    let e = d.set("c/a", Value::Text("x".into())).await.unwrap_err();
    assert!(e.to_string().contains("did not answer"), "{e}");
}

#[tokio::test]
async fn nothing_listening_is_an_error_at_connect() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    drop(l);
    let r = connect_with(
        Transport::Tcp,
        json!({"timeout_ms":500}),
        json!([{"id":"a","name":"A","kind":"text","send":"x"}]),
        addr,
        None,
    )
    .await;
    assert!(r.is_err());
}

// ---------------------------------------------------------------- HTTP

#[derive(Clone, Default)]
struct HttpSeen(Arc<Mutex<Vec<String>>>);

async fn http_server(
    seen: HttpSeen,
    status: u16,
    body: &'static str,
    acceptor: Option<tokio_rustls::TlsAcceptor>,
) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((s, _)) = l.accept().await {
            let seen = seen.clone();
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let Some(mut s) = maybe_tls(&acceptor, s).await else {
                    return;
                };
                let mut raw = Vec::new();
                let mut buf = [0u8; 2048];
                loop {
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    if let Some(h) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&raw[..h]).to_string();
                        let len = head
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap())
                            })
                            .unwrap_or(0);
                        if raw.len() >= h + 4 + len {
                            let body_in = String::from_utf8_lossy(&raw[h + 4..h + 4 + len]).to_string();
                            seen.0.lock().unwrap().push(format!("{head}\r\n\r\n{body_in}"));
                            break;
                        }
                    }
                }
                let reply = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(reply.as_bytes()).await;
                let _ = s.shutdown().await;
            });
        }
    });
    addr
}

#[tokio::test]
async fn http_sends_requests_and_reads_json_back() {
    let seen = HttpSeen::default();
    let addr = http_server(seen.clone(), 200, r#"{"audio":{"volume":35,"muted":true}}"#, None).await;
    let controls = json!([
        {"id":"vol","name":"Volume","kind":"number","min":0,"max":100,
         "send":"POST /api/volume","body":"{\"volume\": {value:int}}","request":"GET /api/status","pattern":"/audio/volume"},
        {"id":"mute","name":"Mute","kind":"toggle","send":"PUT /api/mute/{value}","on":"on","off":"off","request":"GET /api/status","pattern":"/audio/muted"}
    ]);
    let (d, _rx) = connect_with(
        Transport::Http,
        json!({"auth":"bearer","path":"/v1","headers":{"X-Test":"yes"}}),
        controls,
        addr,
        Some("sekrit"),
    )
    .await
    .unwrap();
    // Read at connect.
    assert_eq!(d.value("c/vol"), Some(Value::Number(35.0)));
    assert_eq!(d.value("c/mute"), Some(Value::Bool(true)));
    d.set("c/vol", Value::Number(60.2)).await.unwrap();
    d.set("c/mute", Value::Bool(false)).await.unwrap();
    let all = seen.0.lock().unwrap().join("\n=====\n");
    assert!(all.contains("GET /v1/api/status HTTP/1.1"), "{all}");
    assert!(all.contains("POST /v1/api/volume HTTP/1.1"), "{all}");
    assert!(all.contains("PUT /v1/api/mute/off HTTP/1.1"), "{all}");
    assert!(all.contains("{\"volume\": 60}"), "{all}");
    assert!(all.contains("Authorization: Bearer sekrit"), "{all}");
    assert!(all.contains("X-Test: yes"), "{all}");
    assert!(all.contains("Content-Type: application/json"), "{all}");
}

#[tokio::test]
async fn http_errors_are_reported() {
    let seen = HttpSeen::default();
    let addr = http_server(seen, 500, "no", None).await;
    let controls = json!([{"id":"go","name":"Go","kind":"trigger","send":"POST /go"}]);
    let (d, _rx) = connect(Transport::Http, json!({}), controls, addr).await;
    let e = d.trigger("c/go").await.unwrap_err();
    assert!(e.to_string().contains("500"), "{e}");
}

#[tokio::test]
async fn http_reads_text_with_a_regex() {
    let seen = HttpSeen::default();
    let addr = http_server(seen, 200, "<state>level=7.5</state>", None).await;
    let controls = json!([{"id":"lvl","name":"Level","kind":"number","readonly":true,"request":"/state","pattern":"level=([0-9.]+)"}]);
    let (d, _rx) = connect(Transport::Http, json!({}), controls, addr).await;
    assert_eq!(d.value("c/lvl"), Some(Value::Number(7.5)));
    assert!(d.set("c/lvl", Value::Number(1.0)).await.is_err());
}

// ---------------------------------------------------------------- WebSocket

#[tokio::test]
async fn websocket_sends_text_and_reads_json() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let got = Arc::new(Mutex::new(Vec::<String>::new()));
    let g = got.clone();
    let (push_tx, mut push_rx) = mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        use futures_util::{SinkExt, StreamExt};
        let (s, _) = l.accept().await.unwrap();
        let ws = tokio_tungstenite::accept_async(s).await.unwrap();
        let (mut tx, mut rx) = ws.split();
        loop {
            tokio::select! {
                m = rx.next() => match m {
                    Some(Ok(tokio_tungstenite::tungstenite::Message::Text(t))) => g.lock().unwrap().push(t.to_string()),
                    Some(Ok(_)) => {}
                    _ => break,
                },
                p = push_rx.recv() => match p {
                    Some(t) => { let _ = tx.send(tokio_tungstenite::tungstenite::Message::Text(t.into())).await; }
                    None => break,
                }
            }
        }
    });
    let controls = json!([
        {"id":"vol","name":"Volume","kind":"number","min":0,"max":1,"send":"{\"cmd\":\"vol\",\"v\":{value}}","pattern":"/vol"}
    ]);
    let (d, mut rx) = connect(Transport::Websocket, json!({"path":"/ctl"}), controls, addr).await;
    d.set("c/vol", Value::Number(0.5)).await.unwrap();
    for _ in 0..100 {
        if !got.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(got.lock().unwrap()[0], r#"{"cmd":"vol","v":0.5}"#);
    push_tx.send(r#"{"vol": 0.75}"#.into()).unwrap();
    wait(&mut rx, changed("c/vol", Value::Number(0.75))).await;
    // Not JSON, or JSON without the field: ignored.
    push_tx.send("hello".into()).unwrap();
    push_tx.send(r#"{"other": 1}"#.into()).unwrap();
    push_tx.send(r#"{"vol": 0.1}"#.into()).unwrap();
    wait(&mut rx, changed("c/vol", Value::Number(0.1))).await;
}

// ---------------------------------------------------------------- MQTT

#[derive(Clone, Default)]
struct Broker {
    published: Arc<Mutex<Vec<(String, Vec<u8>, bool)>>>,
    subscribed: Arc<Mutex<Vec<String>>>,
    retained: Arc<Mutex<Vec<(String, Vec<u8>)>>>,
    push: Arc<Mutex<Option<mpsc::UnboundedSender<Vec<u8>>>>>,
    login: Arc<Mutex<Option<(String, String)>>>,
}

fn varint(mut n: usize) -> Vec<u8> {
    let mut v = Vec::new();
    loop {
        let mut b = (n % 128) as u8;
        n /= 128;
        if n > 0 {
            b |= 0x80;
        }
        v.push(b);
        if n == 0 {
            return v;
        }
    }
}

fn publish_packet(topic: &str, payload: &[u8]) -> Vec<u8> {
    let mut body = (topic.len() as u16).to_be_bytes().to_vec();
    body.extend_from_slice(topic.as_bytes());
    body.extend_from_slice(payload);
    let mut p = vec![0x30];
    p.extend(varint(body.len()));
    p.extend(body);
    p
}

impl Broker {
    async fn start(&self) -> SocketAddr {
        self.start_with(None).await
    }

    async fn start_with(&self, acceptor: Option<tokio_rustls::TlsAcceptor>) -> SocketAddr {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        let b = self.clone();
        tokio::spawn(async move {
            while let Ok((s, _)) = l.accept().await {
                let b = b.clone();
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    let Some(s) = maybe_tls(&acceptor, s).await else { return };
                    let (mut rd, mut wr) = tokio::io::split(s);
                    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
                    *b.push.lock().unwrap() = Some(tx.clone());
                    tokio::spawn(async move {
                        while let Some(m) = rx.recv().await {
                            if wr.write_all(&m).await.is_err() {
                                break;
                            }
                        }
                    });
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    loop {
                        let n = rd.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        loop {
                            if buf.len() < 2 {
                                break;
                            }
                            let (mut len, mut mul, mut i) = (0usize, 1usize, 1usize);
                            loop {
                                let Some(&x) = buf.get(i) else { break };
                                len += (x & 0x7F) as usize * mul;
                                mul *= 128;
                                i += 1;
                                if x & 0x80 == 0 {
                                    break;
                                }
                            }
                            if buf.len() < i + len {
                                break;
                            }
                            let kind = buf[0] >> 4;
                            let flags = buf[0] & 0x0F;
                            let body: Vec<u8> = buf[i..i + len].to_vec();
                            buf.drain(..i + len);
                            match kind {
                                1 => {
                                    // CONNECT: skip the name and level; read flags, then the strings.
                                    let nlen = u16::from_be_bytes([body[0], body[1]]) as usize;
                                    let cflags = body[2 + nlen + 1];
                                    let mut p = 2 + nlen + 1 + 1 + 2;
                                    let mut strs = Vec::new();
                                    while p + 2 <= body.len() {
                                        let l = u16::from_be_bytes([body[p], body[p + 1]]) as usize;
                                        strs.push(String::from_utf8_lossy(&body[p + 2..p + 2 + l]).to_string());
                                        p += 2 + l;
                                    }
                                    if cflags & 0x80 != 0 && strs.len() >= 3 {
                                        *b.login.lock().unwrap() = Some((strs[1].clone(), strs[2].clone()));
                                    }
                                    let _ = tx.send(vec![0x20, 0x02, 0x00, 0x00]);
                                }
                                8 => {
                                    let id = [body[0], body[1]];
                                    let mut p = 2;
                                    let mut codes = Vec::new();
                                    while p + 2 <= body.len() {
                                        let l = u16::from_be_bytes([body[p], body[p + 1]]) as usize;
                                        let topic = String::from_utf8_lossy(&body[p + 2..p + 2 + l]).to_string();
                                        p += 2 + l + 1;
                                        let ret: Vec<_> = b
                                            .retained
                                            .lock()
                                            .unwrap()
                                            .iter()
                                            .filter(|(t, _)| *t == topic)
                                            .cloned()
                                            .collect();
                                        b.subscribed.lock().unwrap().push(topic);
                                        codes.push(0u8);
                                        for (t, pl) in ret {
                                            let mut pk = publish_packet(&t, &pl);
                                            pk[0] |= 1;
                                            let _ = tx.send(pk);
                                        }
                                    }
                                    let mut ack = vec![0x90, (2 + codes.len()) as u8, id[0], id[1]];
                                    ack.extend(codes);
                                    let _ = tx.send(ack);
                                }
                                3 => {
                                    let tl = u16::from_be_bytes([body[0], body[1]]) as usize;
                                    let topic = String::from_utf8_lossy(&body[2..2 + tl]).to_string();
                                    b.published
                                        .lock()
                                        .unwrap()
                                        .push((topic, body[2 + tl..].to_vec(), flags & 1 == 1));
                                }
                                12 => {
                                    let _ = tx.send(vec![0xD0, 0x00]);
                                }
                                _ => {}
                            }
                        }
                    }
                });
            }
        });
        addr
    }

    fn say(&self, topic: &str, payload: &str) {
        let tx = self.push.lock().unwrap().clone().expect("no client yet");
        let _ = tx.send(publish_packet(topic, payload.as_bytes()));
    }
}

#[tokio::test]
async fn mqtt_publishes_and_follows_state_topics() {
    let broker = Broker::default();
    broker
        .retained
        .lock()
        .unwrap()
        .push(("lights/hall/state".into(), b"ON".to_vec()));
    let addr = broker.start().await;
    let controls = json!([
        {"id":"hall","name":"Hall light","kind":"toggle","send":"lights/hall/set","on":"ON","off":"OFF","read":"lights/hall/state","retain":true},
        {"id":"dim","name":"Dimmer","kind":"number","min":0,"max":255,"send":"lights/dim/set","body":"{\"brightness\": {value:int}}",
         "read":"lights/dim/state","pattern":"/brightness"},
        {"id":"scene","name":"Party","kind":"trigger","send":"scenes/party","body":"go"},
        {"id":"ping","name":"Ping","kind":"trigger","send":"ping"}
    ]);
    let (d, mut rx) = connect_with(Transport::Mqtt, json!({"username":"jo"}), controls, addr, Some("pw"))
        .await
        .unwrap();
    // The retained state arrives right after subscribing.
    wait(&mut rx, changed("c/hall", Value::Bool(true))).await;
    assert_eq!(
        *broker.login.lock().unwrap(),
        Some(("jo".to_string(), "pw".to_string()))
    );
    let subs = broker.subscribed.lock().unwrap().clone();
    assert!(subs.contains(&"lights/hall/state".to_string()) && subs.contains(&"lights/dim/state".to_string()));

    d.set("c/hall", Value::Bool(false)).await.unwrap();
    d.set("c/dim", Value::Number(128.4)).await.unwrap();
    d.trigger("c/scene").await.unwrap();
    d.trigger("c/ping").await.unwrap();
    for _ in 0..100 {
        if broker.published.lock().unwrap().len() >= 4 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let p = broker.published.lock().unwrap().clone();
    assert_eq!(p[0], ("lights/hall/set".to_string(), b"OFF".to_vec(), true));
    assert_eq!(
        p[1],
        ("lights/dim/set".to_string(), br#"{"brightness": 128}"#.to_vec(), false)
    );
    assert_eq!(p[2], ("scenes/party".to_string(), b"go".to_vec(), false));
    assert_eq!(p[3], ("ping".to_string(), Vec::new(), false));

    broker.say("lights/dim/state", r#"{"brightness": 10, "color": "red"}"#);
    wait(&mut rx, changed("c/dim", Value::Number(10.0))).await;
    broker.say("lights/hall/state", "ON");
    wait(&mut rx, changed("c/hall", Value::Bool(true))).await;
}

#[tokio::test]
async fn mqtt_without_a_broker_is_an_error_at_connect() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    drop(l);
    let r = connect_with(
        Transport::Mqtt,
        json!({"timeout_ms":500}),
        json!([{"id":"a","name":"A","kind":"text","send":"a"}]),
        addr,
        None,
    )
    .await;
    assert!(r.is_err());
}

#[test]
fn tree_has_one_group_and_the_right_kinds() {
    let c = compile(Transport::Osc, &Options::default(), &specs(osc_controls())).unwrap();
    let t = crate::build_tree(&c);
    assert_eq!(t.group("c").unwrap().name, "Controls");
    assert_eq!(t.params().len(), 7);
    let vol = t.param("c/vol").unwrap();
    assert_eq!(vol.range.unwrap().min, -60.0);
    assert_eq!(vol.unit, sb_model::Unit::Db);
    assert_eq!(t.param("c/src").unwrap().options.len(), 2);
}

// ---------------------------------------------------------------- encryption, passwords, MQTT requests

fn connect_dev(
    t: Transport,
    o: Json,
    controls: Json,
    addr: SocketAddr,
    secret: Option<&str>,
) -> impl std::future::Future<Output = sb_driver_api::Result<(GenericDriver, Events)>> {
    let mut d =
        GenericDriver::new(t, opts(o), &specs(controls), secret.map(String::from), "localhost").expect("profile");
    async move {
        let (tx, rx) = mpsc::unbounded_channel();
        d.connect(
            &DeviceConfig {
                device_id: "dev".into(),
                address: addr,
                max_messages_per_second: None,
            },
            tx,
        )
        .await?;
        Ok((d, rx))
    }
}

#[tokio::test]
async fn https_works_with_a_home_made_certificate_and_is_refused_without_it() {
    let dir = tempfile::tempdir().unwrap();
    let (acceptor, cert) = make_cert(dir.path());
    let seen = HttpSeen::default();
    let addr = http_server(seen.clone(), 200, r#"{"on":true}"#, Some(acceptor)).await;
    let controls = json!([{"id":"lamp","name":"Lamp","kind":"toggle","send":"POST /lamp","body":"{value}","request":"/state","pattern":"/on"}]);
    let (d, mut rx) = connect_dev(
        Transport::Http,
        json!({"tls":true,"cert_file":cert}),
        controls.clone(),
        addr,
        None,
    )
    .await
    .unwrap();
    wait(&mut rx, changed("c/lamp", Value::Bool(true))).await;
    d.set("c/lamp", Value::Bool(false)).await.unwrap();
    assert!(seen.0.lock().unwrap().iter().any(|r| r.starts_with("POST /lamp")));

    // Without the certificate it is not trusted, and nothing is sent.
    let before = seen.0.lock().unwrap().len();
    let r = connect_dev(
        Transport::Http,
        json!({"tls":true,"timeout_ms":1000}),
        controls,
        addr,
        None,
    )
    .await;
    let (d2, _rx2) = r.unwrap();
    // Connecting only probes the port; the first real request finds the certificate wrong.
    let e = d2.set("c/lamp", Value::Bool(true)).await.unwrap_err();
    assert!(e.to_string().contains("certificate"), "{e}");
    assert_eq!(seen.0.lock().unwrap().len(), before);
}

#[test]
fn tls_settings_are_checked() {
    let c = specs(json!([{"id":"a","name":"A","kind":"trigger","send":"x"}]));
    assert!(
        compile(Transport::Tcp, &opts(json!({"tls":true})), &c)
            .unwrap_err()
            .contains("tls works with")
    );
    assert!(
        compile(Transport::Http, &opts(json!({"cert_file":"x.pem"})), &c)
            .unwrap_err()
            .contains("tls is not on")
    );
    assert!(
        compile(Transport::Udp, &opts(json!({"auth":"bearer"})), &c)
            .unwrap_err()
            .contains("auth")
    );
}

#[tokio::test]
async fn secure_websocket_works() {
    let dir = tempfile::tempdir().unwrap();
    let (acceptor, cert) = make_cert(dir.path());
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let got = Arc::new(Mutex::new(Vec::<String>::new()));
    let g = got.clone();
    tokio::spawn(async move {
        use futures_util::StreamExt;
        let (s, _) = l.accept().await.unwrap();
        let tls = acceptor.accept(s).await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(tls).await.unwrap();
        while let Some(Ok(m)) = ws.next().await {
            if let tokio_tungstenite::tungstenite::Message::Text(t) = m {
                g.lock().unwrap().push(t.to_string());
            }
        }
    });
    let controls = json!([{"id":"go","name":"Go","kind":"trigger","send":"go"}]);
    let (d, _rx) = connect_dev(
        Transport::Websocket,
        json!({"tls":true,"cert_file":cert}),
        controls,
        addr,
        None,
    )
    .await
    .unwrap();
    d.trigger("c/go").await.unwrap();
    for _ in 0..100 {
        if !got.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(got.lock().unwrap().clone(), vec!["go".to_string()]);
    // Without the certificate, no.
    let controls = json!([{"id":"go","name":"Go","kind":"trigger","send":"go"}]);
    let e = connect_dev(Transport::Websocket, json!({"tls":true}), controls, addr, None)
        .await
        .err()
        .unwrap();
    assert!(
        e.to_string().contains("certificate") || e.to_string().contains("Could not open"),
        "{e}"
    );
}

#[tokio::test]
async fn mqtt_over_tls() {
    let dir = tempfile::tempdir().unwrap();
    let (acceptor, cert) = make_cert(dir.path());
    let broker = Broker::default();
    let addr = broker.start_with(Some(acceptor)).await;
    let controls = json!([{"id":"a","name":"A","kind":"toggle","send":"a/set","read":"a/state","on":"ON","off":"OFF"}]);
    let (d, mut rx) = connect_dev(
        Transport::Mqtt,
        json!({"tls":true,"cert_file":cert}),
        controls.clone(),
        addr,
        None,
    )
    .await
    .unwrap();
    d.set("c/a", Value::Bool(true)).await.unwrap();
    broker.say("a/state", "OFF");
    wait(&mut rx, changed("c/a", Value::Bool(false))).await;
    assert!(
        connect_dev(
            Transport::Mqtt,
            json!({"tls":true,"timeout_ms":1000}),
            controls,
            addr,
            None
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn mqtt_can_ask_for_the_state() {
    // Tasmota answers an empty message on the command topic with the state.
    let broker = Broker::default();
    let addr = broker.start().await;
    let controls = json!([{"id":"p","name":"Power","kind":"toggle","send":"cmnd/t/POWER","request":"cmnd/t/POWER","read":"stat/t/POWER","on":"ON","off":"OFF"}]);
    let (_d, _rx) = connect(Transport::Mqtt, json!({}), controls, addr).await;
    for _ in 0..100 {
        if !broker.published.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        broker.published.lock().unwrap()[0],
        ("cmnd/t/POWER".to_string(), Vec::new(), false)
    );
}

#[tokio::test]
async fn http_basic_authentication() {
    let seen = HttpSeen::default();
    let addr = http_server(seen.clone(), 200, "{}", None).await;
    let controls = json!([{"id":"go","name":"Go","kind":"trigger","send":"POST /go"}]);
    let (d, _rx) = connect_with(
        Transport::Http,
        json!({"auth":"basic","username":"admin"}),
        controls,
        addr,
        Some("pw"),
    )
    .await
    .unwrap();
    d.trigger("c/go").await.unwrap();
    // admin:pw
    assert!(
        seen.0
            .lock()
            .unwrap()
            .iter()
            .any(|r| r.contains("Authorization: Basic YWRtaW46cHc="))
    );
}

#[test]
fn pjlink_digest_matches_the_worked_example_in_a_projector_manual() {
    // The manual's example: seed a572f60c and password "password".
    assert_eq!(
        crate::pjlink_prefix("PJLINK 1 a572f60c", Some("password")).unwrap(),
        "e3d97429adffa11bce1f7275813d4bde"
    );
    assert_eq!(crate::pjlink_prefix("PJLINK 0", None).unwrap(), "");
    assert!(
        crate::pjlink_prefix("PJLINK 1 a572f60c", None)
            .unwrap_err()
            .contains("password")
    );
    assert!(
        crate::pjlink_prefix("PJLINK ERRA", None)
            .unwrap_err()
            .contains("refused")
    );
    assert!(crate::pjlink_prefix("HELLO", None).is_err());
}

#[tokio::test]
async fn pjlink_signs_in_and_prefixes_every_command() {
    let dev = TcpDevice::start().await;
    let controls = json!([{"id":"power","name":"Power","kind":"toggle","send_on":"%1POWR 1\r","send_off":"%1POWR 0\r","request":"%1POWR ?\r","pattern":"^%1POWR=(\\d)"}]);
    let l = dev.listener;
    let addr = l.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut s, _) = l.accept().await.unwrap();
        s.write_all(b"PJLINK 1 a572f60c\r").await.unwrap();
        let mut buf = [0u8; 200];
        let mut lines = Vec::new();
        let mut got = Vec::new();
        while lines.len() < 2 {
            let n = s.read(&mut buf).await.unwrap();
            got.extend_from_slice(&buf[..n]);
            while let Some(i) = got.iter().position(|b| *b == b'\r') {
                let line: Vec<u8> = got.drain(..=i).collect();
                let line = String::from_utf8(line).unwrap();
                // The sign-in check is answered first, then the real command.
                s.write_all(if line.contains("CLSS") {
                    b"%1CLSS=1\r".as_slice()
                } else {
                    b"%1POWR=1\r".as_slice()
                })
                .await
                .unwrap();
                lines.push(line);
            }
        }
        lines
    });
    let (d, mut rx) = connect_with(
        Transport::Tcp,
        json!({"delimiter":"\r","auth":"pjlink"}),
        controls,
        addr,
        Some("password"),
    )
    .await
    .unwrap();
    let lines = server.await.unwrap();
    assert_eq!(lines[0], "e3d97429adffa11bce1f7275813d4bde%1CLSS ?\r");
    assert_eq!(lines[1], "e3d97429adffa11bce1f7275813d4bde%1POWR ?\r");
    wait(&mut rx, changed("c/power", Value::Bool(true))).await;
    drop(d);
}

// ---------------------------------------------------------------- OSC over TCP

async fn osc_tcp_case(framing: &str) {
    use crate::osc_tcp::{Decoder, Framing, frame};
    use rosc::{OscMessage, OscPacket, OscType};
    let f = Framing::parse(framing).unwrap();
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut s, _) = l.accept().await.unwrap();
        let mut dec = Decoder::new(f);
        let mut buf = [0u8; 512];
        let got = loop {
            let n = s.read(&mut buf).await.unwrap();
            if let Some(p) = dec.push(&buf[..n]).into_iter().next() {
                break p;
            }
        };
        // Answer with a level, split in two writes to test reassembly.
        let reply = rosc::encoder::encode(&OscPacket::Message(OscMessage {
            addr: "/lvl".into(),
            args: vec![OscType::Float(0.5)],
        }))
        .unwrap();
        let wire = frame(f, &reply);
        s.write_all(&wire[..3]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;
        s.write_all(&wire[3..]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        got
    });
    let controls = json!([{"id":"lvl","name":"Level","kind":"number","send":"/lvl","min":0,"max":1}]);
    let (d, mut rx) = connect_dev(Transport::Osc, json!({"osc_framing":framing}), controls, addr, None)
        .await
        .unwrap();
    d.set("c/lvl", Value::Number(0.25)).await.unwrap();
    wait(&mut rx, changed("c/lvl", Value::Number(0.5))).await;
    let got = server.await.unwrap();
    let (_, p) = rosc::decoder::decode_udp(&got).unwrap();
    match p {
        OscPacket::Message(m) => {
            assert_eq!(m.addr, "/lvl");
            assert_eq!(m.args, vec![OscType::Float(0.25)]);
        }
        _ => panic!("expected a message"),
    }
}

#[tokio::test]
async fn osc_over_tcp_with_slip() {
    osc_tcp_case("slip").await;
}

#[tokio::test]
async fn osc_over_tcp_with_a_size_in_front() {
    osc_tcp_case("size").await;
}

#[test]
fn osc_framing_is_checked() {
    let c = specs(json!([{"id":"a","name":"A","kind":"trigger","send":"/a"}]));
    assert!(compile(Transport::Osc, &opts(json!({"osc_framing":"nope"})), &c).is_err());
    assert!(compile(Transport::Tcp, &opts(json!({"osc_framing":"slip"})), &c).is_err());
    assert!(compile(Transport::Osc, &opts(json!({"osc_framing":"slip"})), &c).is_ok());
}

// ---------------------------------------------------------------- fixes from the code review

#[tokio::test]
async fn http_answer_is_used_when_the_device_keeps_the_connection_open() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            tokio::spawn(async move {
                let mut b = [0u8; 1024];
                let _ = s.read(&mut b).await;
                let _ = s
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n{\"on\":true}")
                    .await;
                // Never closes.
                tokio::time::sleep(Duration::from_secs(30)).await;
            });
        }
    });
    let controls =
        json!([{"id":"lamp","name":"Lamp","kind":"toggle","send":"POST /lamp","request":"/state","pattern":"/on"}]);
    let (_d, mut rx) = connect_dev(Transport::Http, json!({"timeout_ms":3000}), controls, addr, None)
        .await
        .unwrap();
    wait(&mut rx, changed("c/lamp", Value::Bool(true))).await;
}

#[tokio::test]
async fn mqtt_with_a_hundred_read_topics_connects() {
    let broker = Broker::default();
    let addr = broker.start().await;
    let controls: Vec<Json> = (0..100)
        .map(|i| json!({"id":format!("t{i}"),"name":format!("T{i}"),"kind":"toggle","send":format!("s/{i}"),"read":format!("r/{i}"),"on":"ON","off":"OFF"}))
        .collect();
    let (_d, mut rx) = connect_dev(Transport::Mqtt, json!({}), Json::Array(controls), addr, None)
        .await
        .unwrap();
    broker.say("r/99", "ON");
    wait(&mut rx, changed("c/t99", Value::Bool(true))).await;
}

#[test]
fn mqtt_read_topics_with_wildcards_are_refused() {
    let c = specs(json!([{"id":"a","name":"A","kind":"toggle","send":"a/set","read":"a/+/state","on":"1","off":"0"}]));
    assert!(
        compile(Transport::Mqtt, &opts(json!({})), &c)
            .unwrap_err()
            .contains("wildcards")
    );
}

#[tokio::test]
async fn pjlink_without_a_password_or_with_a_wrong_one_fails_to_connect() {
    let controls = json!([{"id":"power","name":"Power","kind":"toggle","send_on":"%1POWR 1\r","send_off":"%1POWR 0\r","request":"%1POWR ?\r","pattern":"^%1POWR=(\\d)"}]);
    // Needs a password and none was given.
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut s, _) = l.accept().await.unwrap();
        s.write_all(b"PJLINK 1 a572f60c\r").await.unwrap();
        tokio::time::sleep(Duration::from_secs(2)).await;
    });
    let e = connect_dev(
        Transport::Tcp,
        json!({"delimiter":"\r","auth":"pjlink"}),
        controls.clone(),
        addr,
        None,
    )
    .await
    .err()
    .expect("must fail");
    assert!(e.to_string().contains("password"), "{e}");

    // A wrong password: the projector answers PJLINK ERRA and hangs up.
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut s, _) = l.accept().await.unwrap();
        s.write_all(b"PJLINK 1 a572f60c\r").await.unwrap();
        let mut b = [0u8; 200];
        let _ = s.read(&mut b).await;
        s.write_all(b"PJLINK ERRA\r").await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
    });
    let e = connect_dev(
        Transport::Tcp,
        json!({"delimiter":"\r","auth":"pjlink"}),
        controls,
        addr,
        Some("wrong"),
    )
    .await
    .err()
    .expect("a wrong password must fail to connect");
    assert!(e.to_string().contains("password"), "{e}");
}

#[tokio::test]
async fn pjlink_with_its_password_turned_off_connects_without_one() {
    let controls = json!([{"id":"power","name":"Power","kind":"toggle","send_on":"%1POWR 1\r","send_off":"%1POWR 0\r","request":"%1POWR ?\r","pattern":"^%1POWR=(\\d)"}]);
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut s, _) = l.accept().await.unwrap();
        s.write_all(b"PJLINK 0\r").await.unwrap();
        let mut b = [0u8; 200];
        let n = s.read(&mut b).await.unwrap();
        // No digest in front of the command.
        assert!(b[..n].starts_with(b"%1POWR"));
        s.write_all(b"%1POWR=1\r").await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
    });
    let (_d, mut rx) = connect_dev(
        Transport::Tcp,
        json!({"delimiter":"\r","auth":"pjlink"}),
        controls,
        addr,
        None,
    )
    .await
    .unwrap();
    wait(&mut rx, changed("c/power", Value::Bool(true))).await;
}
