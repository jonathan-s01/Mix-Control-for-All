// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Tests against a fake that answers as Companion's source does
//! (companion/lib/Service/Satellite/SatelliteApi.ts).

use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use super::*;

struct Fake {
    greeting: Mutex<String>,
    /// Text and colour by place.
    buttons: Mutex<HashMap<String, (String, String)>>,
    heard: Mutex<Vec<String>>,
    /// Lines to send to whoever is connected. An empty line hangs up.
    push: broadcast::Sender<String>,
    refuse_presses: Mutex<bool>,
}

const READY: &str = "BEGIN CompanionVersion=\"5.2.0\" ApiVersion=\"1.16.0\" \n\
    CAPS SUBSCRIPTIONS=1 NONSQUARE=1 BITMAP_FORMATS=\"rgb,png,webp\" \n";

fn state_line(id: &str, text: &str, colour: &str, pressed: u8) -> String {
    let text = data_encoding::BASE64.encode(text.as_bytes());
    format!(
        "SUB-STATE SUBID=\"{id}\" PRESSED={pressed} TYPE=\"BUTTON\" COLOR=\"{colour}\" TEXTCOLOR=\"#ffffff\" TEXT=\"{text}\" \n"
    )
}

impl Fake {
    fn answer(&self, line: &str) -> String {
        let l = Line::parse(line);
        let id = l.get("SUBID");
        match l.command.as_str() {
            "PING" => "PONG switchboard\n".into(),
            "ADD-SUB" => {
                let b = self.buttons.lock().unwrap().get(id).cloned();
                let (text, colour) = b.unwrap_or((String::new(), "#000000".into()));
                format!("ADD-SUB OK SUBID=\"{id}\" \n{}", state_line(id, &text, &colour, 0))
            }
            "SUB-PRESS" if *self.refuse_presses.lock().unwrap() => {
                format!("SUB-PRESS ERROR SUBID=\"{id}\" MESSAGE=\"Unknown \\\"SUBID\\\"\" \n")
            }
            "SUB-PRESS" => format!("SUB-PRESS OK SUBID=\"{id}\" \n"),
            other => format!("ERROR MESSAGE=\"Unknown command: {other}\" \n"),
        }
    }

    fn change(&self, id: &str, text: &str, colour: &str, pressed: u8) {
        self.buttons
            .lock()
            .unwrap()
            .insert(id.into(), (text.into(), colour.into()));
        let _ = self.push.send(state_line(id, text, colour, pressed));
    }

    fn presses(&self) -> Vec<String> {
        let heard = self.heard.lock().unwrap();
        heard.iter().filter(|l| l.starts_with("SUB-PRESS")).cloned().collect()
    }
}

async fn fake() -> (Arc<Fake>, SocketAddr) {
    let f = Arc::new(Fake {
        greeting: Mutex::new(READY.into()),
        buttons: Mutex::default(),
        heard: Mutex::default(),
        push: broadcast::channel(100).0,
        refuse_presses: Mutex::new(false),
    });
    for (id, text, colour) in [
        ("1/0/0", "Start\\nstream", "#cc0000"),
        ("1/0/1", "Mute", "#000000"),
        ("1/1/1", "Mute", "#00ff00"),
        ("1/1/0", "", "#0000ff"),
    ] {
        f.buttons
            .lock()
            .unwrap()
            .insert(id.into(), (text.into(), colour.into()));
    }
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let state = f.clone();
    tokio::spawn(async move {
        while let Ok((s, _)) = l.accept().await {
            let f = state.clone();
            tokio::spawn(async move {
                let (r, mut w) = s.into_split();
                let hello = f.greeting.lock().unwrap().clone();
                let _ = w.write_all(hello.as_bytes()).await;
                let mut lines = BufReader::new(r).lines();
                let mut push = f.push.subscribe();
                loop {
                    let reply = tokio::select! {
                        l = lines.next_line() => {
                            let Ok(Some(l)) = l else { return };
                            f.heard.lock().unwrap().push(l.clone());
                            f.answer(&l)
                        }
                        Ok(p) = push.recv() => p,
                    };
                    if reply.is_empty() || w.write_all(reply.as_bytes()).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    (f, addr)
}

fn button(id: &str, page: u32, row: i32, column: i32) -> Button {
    Button {
        id: id.into(),
        name: "Logo".into(),
        page,
        row,
        column,
        confirm: true,
    }
}

fn opts() -> SatelliteOptions {
    SatelliteOptions {
        pages: vec![1],
        rows: 2,
        columns: 2,
        buttons: vec![button("logo", 1, 1, 0)],
    }
}

async fn connect(addr: SocketAddr) -> std::result::Result<(SatelliteDriver, UnboundedReceiver<DriverEvent>), String> {
    let cfg = DeviceConfig {
        device_id: "companion".into(),
        address: addr,
        max_messages_per_second: None,
    };
    let (tx, rx) = unbounded_channel();
    let mut d = SatelliteDriver::new(opts());
    d.connect(&cfg, tx).await.map_err(|e| e.to_string())?;
    Ok((d, rx))
}

async fn wait(rx: &mut UnboundedReceiver<DriverEvent>, want: impl Fn(&DriverEvent) -> bool) {
    let look = async { while !want(&rx.recv().await.expect("driver is running")) {} };
    tokio::time::timeout(Duration::from_secs(8), look)
        .await
        .expect("event arrives");
}

fn changed(path: &str, text: &str) -> DriverEvent {
    DriverEvent::ValueChanged {
        path: path.into(),
        value: Value::Text(text.into()),
        source: Source::Device,
    }
}

fn names(d: &SatelliteDriver) -> Vec<(String, String)> {
    let tree = d.tree();
    let triggers = tree.params().iter().filter(|p| p.kind == ParamKind::Trigger);
    triggers.map(|p| (p.path.clone(), p.name.clone())).collect()
}

fn pair(a: &str, b: &str) -> (String, String) {
    (a.into(), b.into())
}

#[tokio::test]
async fn buttons_are_named_after_their_labels() {
    let (_f, addr) = fake().await;
    let (d, _rx) = connect(addr).await.unwrap();
    assert_eq!(
        names(&d),
        [
            pair("button/logo", "Logo"),
            pair("page-1/0-0", "Start stream"),
            pair("page-1/0-1", "Mute, row 0, column 1"),
            pair("page-1/1-1", "Mute, row 1, column 1"),
        ]
    );
    let t = d.tree();
    assert_eq!(t.group("page-1").unwrap().name, "Page 1");
    assert_eq!(t.param("button/logo").unwrap().dangerous, Danger::Confirm);
    let state = t.param("page-1/0-0-state").unwrap();
    assert_eq!((state.name.as_str(), state.readonly), ("Start stream state", true));
    let value = |p: &str| d.value(p);
    assert_eq!(value("page-1/0-0-state"), Some(Value::Text("red".into())));
    assert_eq!(value("button/logo-state"), Some(Value::Text("blue".into())));
}

#[tokio::test]
async fn follows_labels_and_colours() {
    let (f, addr) = fake().await;
    let (d, mut rx) = connect(addr).await.unwrap();
    while rx.try_recv().is_ok() {}
    f.change("1/0/0", "Stop stream", "#00cc00", 1);
    wait(&mut rx, |e| *e == DriverEvent::TreeChanged).await;
    assert_eq!(names(&d)[1], pair("page-1/0-0", "Stop stream"));
    wait(&mut rx, |e| *e == changed("page-1/0-0-state", "green, pressed")).await;
    // A colour alone does not change the tree.
    f.change("1/0/0", "Stop stream", "#ffffff", 0);
    assert_eq!(rx.recv().await, Some(changed("page-1/0-0-state", "white")));
    // A named button keeps its name, and its text is part of its state.
    f.change("1/1/0", "ON AIR", "#ff0000", 0);
    wait(&mut rx, |e| *e == changed("button/logo-state", "ON AIR, red")).await;
    // A button that loses its text goes away, and one that gains some appears.
    f.change("1/0/1", "", "#000000", 0);
    wait(&mut rx, |e| *e == DriverEvent::TreeChanged).await;
    assert!(d.tree().param("page-1/0-1").is_none());
    assert_eq!(names(&d)[2], pair("page-1/1-1", "Mute"), "no longer one of two");
    assert!(d.trigger("page-1/0-1").await.is_err());
}

#[tokio::test]
async fn a_clock_is_named_by_its_place() {
    let (f, addr) = fake().await;
    let (d, mut rx) = connect(addr).await.unwrap();
    for n in 1..=4 {
        f.change("1/0/0", &format!("10:31:0{n}"), "#000000", 0);
    }
    wait(&mut rx, |e| *e == changed("page-1/0-0-state", "10:31:04, black")).await;
    assert_eq!(names(&d)[1], pair("page-1/0-0", "Button at row 0, column 0"));
    while rx.try_recv().is_ok() {}
    f.change("1/0/0", "10:31:05", "#000000", 0);
    assert_eq!(
        rx.recv().await,
        Some(changed("page-1/0-0-state", "10:31:05, black")),
        "the tree stays as it is"
    );
}

#[tokio::test]
async fn a_flashing_button_is_announced_once() {
    let (f, addr) = fake().await;
    let (_d, mut rx) = connect(addr).await.unwrap();
    while rx.try_recv().is_ok() {}
    // Red at first. Each colour stays long enough to be passed on by itself.
    for n in 0..8 {
        let colour = if n % 2 == 0 { "#000000" } else { "#cc0000" };
        f.change("1/0/0", "Start stream", colour, 0);
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    let mut said = Vec::new();
    while let Ok(e) = rx.try_recv() {
        if let DriverEvent::ValueChanged {
            value: Value::Text(t), ..
        } = e
        {
            said.push(t);
        }
    }
    assert_eq!(said, ["black", "red", "black", "flashing red and black"]);
    // Once it stops, the colour it stopped on is announced.
    wait(&mut rx, |e| *e == changed("page-1/0-0-state", "red")).await;
}

#[test]
fn only_two_colours_taking_turns_count_as_flashing() {
    let mut k = keys(&opts()).unwrap().remove(1);
    let start = Instant::now();
    let at = |s: u64| start + Duration::from_secs(s);
    // Three colours in turn, as for a button that steps through states.
    for (n, c) in ["red", "green", "blue", "red", "green", "blue"].into_iter().enumerate() {
        k.update("Mode".into(), c, false, at(n as u64));
    }
    assert_eq!(k.state().as_deref(), Some("blue"));
    // Two colours, but too slowly to be a flash.
    for n in 0..6 {
        k.update(
            "Mode".into(),
            if n % 2 == 0 { "red" } else { "black" },
            false,
            at(10 + n * 4),
        );
    }
    assert_eq!(k.state().as_deref(), Some("black"));
}

#[tokio::test]
async fn presses_once_and_lets_go() {
    let (f, addr) = fake().await;
    let (d, _rx) = connect(addr).await.unwrap();
    d.trigger("page-1/0-0").await.unwrap();
    d.trigger("button/logo").await.unwrap();
    assert_eq!(
        f.presses(),
        [
            "SUB-PRESS SUBID=\"1/0/0\" PRESSED=1",
            "SUB-PRESS SUBID=\"1/0/0\" PRESSED=0",
            "SUB-PRESS SUBID=\"1/1/0\" PRESSED=1",
            "SUB-PRESS SUBID=\"1/1/0\" PRESSED=0",
        ]
    );
    // Giving up on waiting does not leave the button held.
    let _ = tokio::time::timeout(Duration::from_millis(10), d.trigger("page-1/0-0")).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(f.presses().last().unwrap().ends_with("PRESSED=0"));
    assert_eq!(f.presses().len(), 6);

    *f.refuse_presses.lock().unwrap() = true;
    let msg = |r: Result<()>| r.unwrap_err().to_string();
    assert_eq!(
        msg(d.trigger("page-1/0-0").await),
        "Companion refused the press: Unknown \"SUBID\"."
    );
    assert_eq!(
        msg(d.trigger("page-1/0-0-state").await),
        "Start stream state is not an action."
    );
    assert_eq!(
        msg(d.trigger("page-9/0-0").await),
        "There is no parameter called page-9/0-0."
    );
    assert_eq!(
        msg(d.set("page-1/0-0-state", Value::Text("x".into())).await),
        "Start stream state is read only."
    );
}

#[tokio::test]
async fn comes_back_after_the_connection_is_lost() {
    let (f, addr) = fake().await;
    let (d, mut rx) = connect(addr).await.unwrap();
    wait(&mut rx, |e| *e == DriverEvent::Health(Health::Connected)).await;
    f.push.send(String::new()).unwrap();
    wait(&mut rx, |e| *e == DriverEvent::Health(Health::Lost)).await;
    assert_eq!(d.trigger("page-1/0-0").await.unwrap_err().to_string(), "Not connected.");
    f.buttons
        .lock()
        .unwrap()
        .insert("1/0/0".into(), ("Back".into(), "#000000".into()));
    wait(&mut rx, |e| *e == DriverEvent::Health(Health::Connected)).await;
    assert_eq!(names(&d)[1].1, "Back");
    d.trigger("page-1/0-0").await.unwrap();
}

#[tokio::test]
async fn stays_connected_by_pinging() {
    let (f, addr) = fake().await;
    let (_d, mut rx) = connect(addr).await.unwrap();
    while rx.try_recv().is_ok() {}
    tokio::time::sleep(Duration::from_millis(2300)).await;
    assert!(f.heard.lock().unwrap().iter().any(|l| l == "PING switchboard"));
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn says_what_to_turn_on() {
    let (f, addr) = fake().await;
    *f.greeting.lock().unwrap() = READY.replace("SUBSCRIPTIONS=1", "SUBSCRIPTIONS=0");
    let e = connect(addr).await.err().unwrap();
    assert!(e.contains("turn on Button Subscriptions API"), "{e}");
    *f.greeting.lock().unwrap() = "BEGIN CompanionVersion=4.2.1 ApiVersion=1.9.0\n".into();
    let e = connect(addr).await.err().unwrap();
    assert!(e.contains("4.3 or later"), "{e}");
    // Something else on that port, with lines that never end.
    *f.greeting.lock().unwrap() = "x".repeat(MAX_LINE + 10);
    assert!(connect(addr).await.is_err());
    let free = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();
    let e = connect(free).await.err().unwrap();
    assert!(e.contains("did not answer"), "{e}");
}

#[test]
fn options_are_checked() {
    let err = |change: fn(&mut SatelliteOptions)| {
        let mut o = opts();
        change(&mut o);
        check(&o).unwrap_err()
    };
    assert!(err(|o| o.pages = vec![0]).contains("pages start at 1"));
    assert!(err(|o| o.rows = 100_000).contains("at most 1024"));
    assert!(err(|o| o.buttons[0].row = -1).contains("below 0"));
    assert!(err(|o| o.buttons[0].id = "A b".into()).contains("lowercase letters"));
    assert!(err(|o| o.buttons.push(button("logo", 1, 0, 0))).contains("Two buttons have the ID logo"));
    assert!(err(|o| o.buttons.push(button("other", 1, 1, 0))).contains("already at that place"));
    assert_eq!(check(&SatelliteOptions::default()), Ok(()));
}

#[test]
fn reads_lines() {
    let l = Line::parse("ADD-SUB ERROR SUBID=\"a b\" MESSAGE=\"say \\\"hi\\\" \\\\ a=b\"  N=0 \r\n");
    assert_eq!((l.command.as_str(), l.is("ERROR")), ("ADD-SUB", true));
    assert_eq!(l.get("SUBID"), "a b");
    assert_eq!(l.get("MESSAGE"), "say \"hi\" \\ a=b");
    assert!(!l.truthy("N") && !l.truthy("NOPE"));
    assert_eq!(Line::parse("").command, "");
    assert_eq!(Line::parse("X \"\\").command, "X");
}

#[test]
fn reads_labels_and_colours() {
    let b64 = |s: &str| data_encoding::BASE64.encode(s.as_bytes());
    assert_eq!(label(&b64("Go\\nlive\n now ")), "Go live now");
    assert_eq!(label("not base64!"), "");
    for (hex, name) in [
        ("#000000", "black"),
        ("#ffffff", "white"),
        ("#808080", "grey"),
        ("#ff0000", "red"),
        ("#640000", "dark red"),
        ("#ff8000", "orange"),
        ("#ffff00", "yellow"),
        ("#00ff00", "green"),
        ("#006400", "dark green"),
        ("#00ffff", "light blue"),
        ("#0000ff", "blue"),
        ("#8000ff", "purple"),
        ("#ff00ff", "pink"),
        ("#ff0020", "red"),
        ("#12", "unknown colour"),
        ("", "unknown colour"),
    ] {
        assert_eq!(colour_name(hex), name, "{hex}");
    }
}
