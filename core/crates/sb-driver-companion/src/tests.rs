// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Tests against a fake Companion that answers as version 5.1.4 does
//! (companion/lib/Service/HttpApi.ts).

use std::sync::atomic::{AtomicBool, Ordering};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::*;

#[derive(Default)]
struct Fake {
    variables: Mutex<HashMap<String, String>>,
    presses: Mutex<Vec<String>>,
    disabled: AtomicBool,
    silent: AtomicBool,
}

impl Fake {
    fn set(&self, url: &str, value: &str) {
        self.variables.lock().unwrap().insert(url.into(), value.into());
    }

    fn answer(&self, method: &str, path: &str) -> (u16, String) {
        if self.disabled.load(Ordering::SeqCst) {
            return (403, String::new());
        }
        if method == "POST" && path.starts_with("/api/location/") {
            if path == "/api/location/9/9/9/press" {
                return (204, String::new());
            }
            self.presses.lock().unwrap().push(path.into());
            return (200, "ok".into());
        }
        match self.variables.lock().unwrap().get(path) {
            Some(v) if method == "GET" => (200, v.clone()),
            _ => (404, "Not found".into()),
        }
    }
}

async fn fake() -> (Arc<Fake>, SocketAddr) {
    let f = Arc::new(Fake::default());
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let state = f.clone();
    tokio::spawn(async move {
        while let Ok((s, _)) = l.accept().await {
            let f = state.clone();
            tokio::spawn(async move {
                let mut s = BufReader::new(s);
                let mut first = String::new();
                let _ = s.read_line(&mut first).await;
                let mut line = String::new();
                while s.read_line(&mut line).await.unwrap_or(0) > 2 {
                    line.clear();
                }
                if f.silent.load(Ordering::SeqCst) {
                    return; // Closes without an answer, as a crashed Companion would.
                }
                let mut parts = first.split(' ');
                let (code, body) = f.answer(parts.next().unwrap(), parts.next().unwrap());
                let head = format!("HTTP/1.1 {code} X\r\nContent-Length: {}\r\n\r\n", body.len());
                let _ = s.write_all(format!("{head}{body}").as_bytes()).await;
            });
        }
    });
    (f, addr)
}

fn button(id: &str, page: u32, row: i32, column: i32) -> Button {
    Button {
        id: id.into(),
        name: "Go live".into(),
        page,
        row,
        column,
        confirm: false,
    }
}

fn variable(id: &str, variable: &str) -> Variable {
    Variable {
        id: id.into(),
        name: "Stream status".into(),
        variable: variable.into(),
    }
}

fn opts() -> CompanionOptions {
    CompanionOptions {
        buttons: vec![
            button("live", 1, 0, 2),
            button("gone", 9, 9, 9),
            button("left", 2, 1, -1),
        ],
        variables: vec![variable("stream", "My OBS:status"), variable("cue", "custom:cue")],
        poll_ms: 100,
    }
}

const STREAM: &str = "/api/variable/My%20OBS/status/value";
const CUE: &str = "/api/custom-variable/cue/value";

fn cfg(address: SocketAddr) -> DeviceConfig {
    DeviceConfig {
        device_id: "companion".into(),
        address,
        max_messages_per_second: None,
    }
}

async fn connected(f: &Fake, addr: SocketAddr) -> (CompanionDriver, UnboundedReceiver<DriverEvent>) {
    f.set(STREAM, "Offline");
    let (tx, rx) = unbounded_channel();
    let mut d = CompanionDriver::new(opts());
    d.connect(&cfg(addr), tx).await.unwrap();
    (d, rx)
}

/// Waits for an event, skipping others.
async fn wait(rx: &mut UnboundedReceiver<DriverEvent>, want: impl Fn(&DriverEvent) -> bool) {
    let look = async { while !want(&rx.recv().await.expect("driver is running")) {} };
    tokio::time::timeout(Duration::from_secs(5), look)
        .await
        .expect("event arrives");
}

fn text(s: &str) -> Value {
    Value::Text(s.into())
}

#[tokio::test]
async fn presses_buttons_once_at_their_location() {
    let (f, addr) = fake().await;
    let (d, _rx) = connected(&f, addr).await;
    d.trigger("button/live").await.unwrap();
    d.trigger("button/left").await.unwrap();
    assert_eq!(
        *f.presses.lock().unwrap(),
        ["/api/location/1/0/2/press", "/api/location/2/1/-1/press"]
    );
}

#[tokio::test]
async fn reports_presses_that_did_nothing() {
    let (f, addr) = fake().await;
    let (mut d, _rx) = connected(&f, addr).await;
    let msg = |r: Result<()>| r.unwrap_err().to_string();
    // Companion answers 204 when there is no button there.
    assert_eq!(
        msg(d.trigger("button/gone").await),
        "Companion has no button for Go live at page 9, row 9, column 9."
    );
    assert_eq!(msg(d.trigger("variable/cue").await), "Stream status is not an action.");
    assert_eq!(
        msg(d.trigger("button/nope").await),
        "There is no parameter called button/nope."
    );
    assert_eq!(
        msg(d.set("variable/cue", text("x")).await),
        "Stream status is read only."
    );
    f.silent.store(true, Ordering::SeqCst);
    assert!(d.trigger("button/live").await.is_err());
    assert!(f.presses.lock().unwrap().is_empty());
    d.disconnect().await.unwrap();
    assert_eq!(msg(d.trigger("button/live").await), "Not connected.");
}

#[tokio::test]
async fn follows_variables() {
    let (f, addr) = fake().await;
    let (d, mut rx) = connected(&f, addr).await;
    assert_eq!(d.value("variable/stream"), Some(text("Offline")));
    assert_eq!(d.value("variable/cue"), Some(text(NOT_AVAILABLE)), "missing");
    f.set(STREAM, "Live\n");
    f.set(CUE, "");
    wait(&mut rx, |e| {
        *e == DriverEvent::ValueChanged {
            path: "variable/stream".into(),
            value: text("Live"),
            source: Source::Device,
        }
    })
    .await;
    assert_eq!(d.value("variable/cue"), Some(text(NOT_AVAILABLE)), "empty");
    // Unchanged values are not reported again.
    while rx.try_recv().is_ok() {}
    tokio::time::sleep(Duration::from_millis(350)).await;
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn says_once_that_the_connection_is_lost_and_back() {
    let (f, addr) = fake().await;
    let (d, mut rx) = connected(&f, addr).await;
    wait(&mut rx, |e| *e == DriverEvent::Health(Health::Connected)).await;
    f.silent.store(true, Ordering::SeqCst);
    wait(&mut rx, |e| *e == DriverEvent::Health(Health::Lost)).await;
    tokio::time::sleep(Duration::from_millis(1300)).await;
    assert!(rx.try_recv().is_err(), "a second failure is not announced");
    f.set(STREAM, "Live");
    f.silent.store(false, Ordering::SeqCst);
    wait(&mut rx, |e| *e == DriverEvent::Health(Health::Connected)).await;
    assert_eq!(d.value("variable/stream"), Some(text("Live")));
}

#[tokio::test]
async fn connect_explains_what_is_wrong() {
    let (f, addr) = fake().await;
    f.disabled.store(true, Ordering::SeqCst);
    let try_connect = async |o: CompanionOptions, a| {
        let (tx, _rx) = unbounded_channel();
        let mut d = CompanionDriver::new(o);
        d.connect(&cfg(a), tx).await.map_err(|e| e.to_string())
    };
    let e = try_connect(opts(), addr).await.unwrap_err();
    assert!(e.contains("HTTP API is turned off"), "{e}");
    // With no variables there is nothing to poll, but the connection is still checked.
    let none = CompanionOptions::default();
    assert!(try_connect(none.clone(), addr).await.is_err());
    f.disabled.store(false, Ordering::SeqCst);
    assert_eq!(try_connect(none.clone(), addr).await, Ok(()));
    // A port with nothing on it.
    let free = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();
    let e = try_connect(none, free).await.unwrap_err();
    assert!(e.contains("did not answer"), "{e}");
}

#[test]
fn options_are_checked() {
    let err = |change: fn(&mut CompanionOptions)| {
        let mut o = opts();
        change(&mut o);
        build(&o).unwrap_err()
    };
    assert!(err(|o| o.buttons[0].page = 0).contains("pages start at 1"));
    assert!(err(|o| o.buttons[1].id = "live".into()).contains("Two buttons have the ID live"));
    assert!(err(|o| o.buttons[0].id = "a/b".into()).contains("lowercase letters"));
    for bad in ["status", ":x", "obs:", "$(obs:status)"] {
        let mut o = opts();
        o.variables[0].variable = bad.into();
        assert!(build(&o).unwrap_err().contains("obs:streaming"), "{bad}");
    }
}

#[test]
fn tree_marks_triggers_text_and_confirmation() {
    let mut o = opts();
    o.buttons[0].confirm = true;
    let t = build(&o).unwrap();
    let b = t.param("button/live").unwrap();
    assert_eq!(
        (b.kind, b.dangerous, b.group.as_str()),
        (ParamKind::Trigger, Danger::Confirm, "button")
    );
    assert_eq!(t.param("button/left").unwrap().dangerous, Danger::None);
    let v = t.param("variable/cue").unwrap();
    assert_eq!((v.kind, v.readonly), (ParamKind::Text, true));
}
