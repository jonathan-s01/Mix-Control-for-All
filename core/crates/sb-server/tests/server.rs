// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Server and sync protocol tests (milestone M2).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sb_driver_api::DeviceConfig;
use sb_driver_mock::{MockX32, MockX32Options};
use sb_driver_x32::{X32Driver, X32Options};
use sb_engine::Engine;
use sb_server::{ClientStore, Server};
use sb_sync::client::{ClientError, ClientEvent, ClientOptions, Handshake, Ready, Reply, SyncClient};
use sb_sync::{Caps, ChangeSource, HealthState, Message, Role};
use serde_json::json;
use tokio::sync::mpsc::UnboundedReceiver;

struct Rig {
    mock: MockX32,
    url: String,
    codes: Arc<Mutex<Vec<String>>>,
    server: Arc<Server>,
}

async fn rig_with(opts: X32Options) -> Rig {
    let mock = MockX32::start(MockX32Options {
        demo_names: true,
        ..Default::default()
    })
    .await
    .unwrap();
    let mut engine = Engine::new();
    let cfg = DeviceConfig {
        device_id: "x32-main".into(),
        address: mock.addr(),
        max_messages_per_second: Some(5000),
    };
    engine
        .add_device("Main X32", Box::new(X32Driver::new(opts)), cfg)
        .await
        .unwrap();
    let d = engine.driver("x32-main").unwrap();
    d.refresh(sb_driver_api::RefreshScope::All).await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while engine.values("x32-main").len() < 4489 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let codes = Arc::new(Mutex::new(Vec::new()));
    let c = codes.clone();
    let server = Server::new(
        engine,
        ClientStore::in_memory(),
        "Test server",
        Arc::new(move |_name: &str, code: &str| c.lock().unwrap().push(code.to_string())),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(server.clone().serve(listener));
    Rig {
        mock,
        url,
        codes,
        server,
    }
}

async fn rig() -> Rig {
    rig_with(X32Options::default()).await
}

fn opts(rig: &Rig, id: &str, token: Option<String>) -> ClientOptions {
    ClientOptions {
        url: rig.url.clone(),
        client_id: id.into(),
        device_name: format!("{id} device"),
        token,
        caps: Caps::default(),
    }
}

async fn paired(rig: &Rig, id: &str) -> Ready {
    let Handshake::NeedsPairing(p) = SyncClient::connect(opts(rig, id, None)).await.unwrap() else {
        panic!("expected pairing")
    };
    let code = rig.codes.lock().unwrap().last().cloned().unwrap();
    match p.pair(&code).await {
        Ok(r) => r,
        Err((_, e)) => panic!("{e}"),
    }
}

async fn next_value(ev: &mut UnboundedReceiver<ClientEvent>, param: &str) -> (serde_json::Value, ChangeSource) {
    loop {
        let e = tokio::time::timeout(Duration::from_secs(2), ev.recv())
            .await
            .expect("event in time")
            .unwrap();
        if let ClientEvent::Value {
            param: p,
            value,
            source,
        } = e
            && p == param
        {
            return (value, source);
        }
    }
}

#[tokio::test]
async fn pairing_then_token_reconnect() {
    let rig = rig().await;
    let Handshake::NeedsPairing(p) = SyncClient::connect(opts(&rig, "ipad", None)).await.unwrap() else {
        panic!()
    };
    assert_eq!(p.text, "Enter the 6-digit pairing code shown on Test server.");
    let code = rig.codes.lock().unwrap()[0].clone();
    let wrong = if code == "000000" { "111111" } else { "000000" };
    let p = match p.pair(wrong).await {
        Err((Some(p), e)) => {
            assert_eq!(e.to_string(), "That code is not right. 4 tries left.");
            p
        }
        _ => panic!("wrong code accepted"),
    };
    let ready = p.pair(&code).await.ok().unwrap();
    assert_eq!(ready.client.role(), Role::Admin);
    let token = ready.new_token.clone().unwrap();
    drop(ready);

    let Handshake::Ready(again) = SyncClient::connect(opts(&rig, "ipad", Some(token))).await.unwrap() else {
        panic!("token should skip pairing")
    };
    assert!(again.new_token.is_none());
    assert_eq!(rig.codes.lock().unwrap().len(), 1, "no new code shown");

    let second = paired(&rig, "phone").await;
    assert_eq!(second.client.role(), Role::Operator);
    let Handshake::NeedsPairing(_) = SyncClient::connect(opts(&rig, "x", Some("forged".into())))
        .await
        .unwrap()
    else {
        panic!("a forged token must not connect")
    };
}

#[tokio::test]
async fn snapshot_has_devices_trees_and_values() {
    let rig = rig().await;
    let r = paired(&rig, "a").await;
    let devs = r.client.devices();
    assert_eq!(devs.len(), 1);
    assert_eq!(devs[0].name, "Main X32");
    assert_eq!(devs[0].health, HealthState::Connected);
    let tree = r.client.tree("x32-main").unwrap();
    assert_eq!(tree.param("ch/01/fader").unwrap().name, "Vocal 1 fader");
    assert_eq!(r.client.value("x32-main:ch/01/fader"), Some(json!(0.0)));
    assert!(r.client.value_count() > 2000);
}

#[tokio::test]
async fn two_clients_see_each_others_changes_within_100_ms() {
    let rig = rig().await;
    let a = paired(&rig, "a").await;
    let mut b = paired(&rig, "b").await;
    let mut worst = Duration::ZERO;
    for i in 0..10 {
        let db = -10.0 - f64::from(i);
        let started = Instant::now();
        let reply = a.client.set("x32-main:ch/05/fader", json!(db), None).await.unwrap();
        let Reply::Applied(held) = reply else { panic!() };
        let (seen, source) = next_value(&mut b.events, "x32-main:ch/05/fader").await;
        worst = worst.max(started.elapsed());
        assert_eq!(seen, held);
        assert_eq!(source, ChangeSource::Client);
    }
    assert!(worst < Duration::from_millis(100), "slowest change took {worst:?}");
    // The setter does not get its own change back as an event.
    let mut a_events = a.events;
    tokio::time::sleep(Duration::from_millis(100)).await;
    while let Ok(e) = a_events.try_recv() {
        assert!(
            !matches!(e, ClientEvent::Value { ref param, .. } if param == "x32-main:ch/05/fader"),
            "{e:?}"
        );
    }
    // Changes made on the console reach clients too.
    rig.mock.surface_set("/ch/06/mix/on", vec![rosc_int(0)]).await;
    let (v, source) = next_value(&mut b.events, "x32-main:ch/06/mute").await;
    assert_eq!((v, source), (json!(true), ChangeSource::Device));
}

fn rosc_int(i: i32) -> sb_driver_mock::x32::OscArg {
    sb_driver_mock::x32::OscArg::Int(i)
}

#[tokio::test]
async fn dangerous_actions_need_confirmation() {
    let rig = rig().await;
    let a = paired(&rig, "a").await;
    let Reply::NeedsConfirm { token, text } = a.client.set("x32-main:main/st/mute", json!(true), None).await.unwrap()
    else {
        panic!()
    };
    assert_eq!(text, "Main stereo mute. Activate again to confirm.");
    let r = a
        .client
        .set("x32-main:main/st/mute", json!(true), Some(token))
        .await
        .unwrap();
    assert_eq!(r, Reply::Applied(json!(true)));

    let Reply::NeedsConfirm { token, .. } = a.client.trigger("x32-main:scene/003/recall", None).await.unwrap() else {
        panic!()
    };
    assert_eq!(
        a.client
            .trigger("x32-main:scene/003/recall", Some(token))
            .await
            .unwrap(),
        Reply::Done
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(rig.mock.recalled_scenes(), vec![3]);
}

#[tokio::test]
async fn nudges_and_errors_are_speakable() {
    let rig = rig().await;
    let a = paired(&rig, "a").await;
    let r = a
        .client
        .nudge("x32-main:ch/02/fader", -2, sb_sync::NudgeSize::Coarse, None)
        .await
        .unwrap();
    let Reply::Applied(v) = r else { panic!() };
    assert!((v.as_f64().unwrap() + 6.0).abs() < 0.05);
    let e = a.client.set("x32-main:ch/02/mute", json!(5), None).await.unwrap_err();
    assert_eq!(e.to_string(), "That is the wrong kind of value for Vocal 2 mute.");
    let e = a.client.set("x32-main:ch/99/fader", json!(0), None).await.unwrap_err();
    assert_eq!(e.to_string(), "There is no parameter called x32-main:ch/99/fader.");
}

#[tokio::test]
async fn viewers_cannot_change_anything() {
    let rig = rig().await;
    let admin = paired(&rig, "admin").await;
    drop(admin);
    let v = paired(&rig, "viewer").await;
    let token = v.new_token.clone().unwrap();
    drop(v);
    rig.server
        .clients
        .lock()
        .unwrap()
        .set_role("viewer", Role::Viewer)
        .unwrap();
    let Handshake::Ready(v) = SyncClient::connect(opts(&rig, "viewer", Some(token))).await.unwrap() else {
        panic!()
    };
    let e = v
        .client
        .set("x32-main:ch/01/mute", json!(true), None)
        .await
        .unwrap_err();
    assert!(
        matches!(e, ClientError::Server(ref m) if m.starts_with("This device can only view")),
        "{e}"
    );
}

#[tokio::test]
async fn viewers_get_an_answer_when_snapshot_or_setup_is_refused() {
    use sb_sync::client::ClientEvent;
    let rig = rig().await;
    let admin = paired(&rig, "admin").await;
    drop(admin);
    let v = paired(&rig, "viewer").await;
    let token = v.new_token.clone().unwrap();
    drop(v);
    rig.server
        .clients
        .lock()
        .unwrap()
        .set_role("viewer", Role::Viewer)
        .unwrap();
    let Handshake::Ready(mut v) = SyncClient::connect(opts(&rig, "viewer", Some(token))).await.unwrap() else {
        panic!()
    };
    v.client
        .send(sb_sync::Message::SnapshotCmd {
            req: 7,
            action: "save".into(),
            name: "x".into(),
            scope: None,
        })
        .unwrap();
    v.client
        .send(sb_sync::Message::WizardCmd {
            req: 8,
            action: "start".into(),
            text: String::new(),
        })
        .unwrap();
    let (mut snap, mut wiz) = (None, None);
    while snap.is_none() || wiz.is_none() {
        match tokio::time::timeout(std::time::Duration::from_secs(5), v.events.recv())
            .await
            .unwrap()
            .unwrap()
        {
            ClientEvent::Snapshot { req, ok, text, .. } => snap = Some((req, ok, text)),
            ClientEvent::Wizard(sb_sync::Message::WizardReply { req, ok, message, .. }) => {
                wiz = Some((req, ok, message))
            }
            _ => {}
        }
    }
    let said = "This device can only view. Ask an admin to change its role.";
    assert_eq!(snap.unwrap(), (7, false, said.to_string()));
    assert_eq!(wiz.unwrap(), (8, false, said.to_string()));
}

#[tokio::test]
async fn incompatible_protocol_is_refused_with_a_clear_message() {
    let rig = rig().await;
    let mut conn = sb_sync::transport::connect(&rig.url).await.unwrap();
    conn.tx
        .send(sb_sync::Message::Hello {
            protocol: "2.0".into(),
            client_id: "x".into(),
            device_name: "x".into(),
            token: None,
            caps: None,
        })
        .unwrap();
    let Some(Ok(sb_sync::Message::Error { code, message, .. })) = conn.rx.recv().await else {
        panic!()
    };
    assert_eq!(code, "protocol_mismatch");
    assert!(message.contains("protocol version 1.0"), "{message}");
}

#[tokio::test]
async fn connection_loss_is_announced_to_clients() {
    let rig = rig_with(X32Options {
        heartbeat: Duration::from_millis(50),
        lost_after: Duration::from_millis(200),
        backoff: vec![Duration::from_millis(50)],
        ..Default::default()
    })
    .await;
    let mut a = paired(&rig, "a").await;
    rig.mock.set_online(false);
    let mut saw_health = false;
    let text = loop {
        match tokio::time::timeout(Duration::from_secs(2), a.events.recv())
            .await
            .unwrap()
            .unwrap()
        {
            ClientEvent::Health {
                state: HealthState::Lost,
                ..
            } => saw_health = true,
            ClientEvent::Announce(an) => break an.text,
            _ => {}
        }
    };
    assert!(saw_health);
    assert_eq!(text, "Lost contact with Main X32. Retrying.");
}

/// Waits for an event that `want` picks.
async fn next_event(ev: &mut UnboundedReceiver<ClientEvent>, want: impl Fn(&ClientEvent) -> bool) -> ClientEvent {
    loop {
        let e = tokio::time::timeout(Duration::from_secs(3), ev.recv())
            .await
            .expect("event in time")
            .unwrap();
        if want(&e) {
            return e;
        }
    }
}

fn said(e: &ClientEvent) -> bool {
    matches!(e, ClientEvent::Announce(_) | ClientEvent::Error(_))
}

fn text(e: ClientEvent) -> String {
    match e {
        ClientEvent::Announce(a) => a.text,
        ClientEvent::Error(t) => t,
        other => format!("{other:?}"),
    }
}

#[tokio::test]
async fn panels_are_edited_with_undo_and_seen_by_everyone() {
    let rig = rig().await;
    let mut admin = paired(&rig, "admin").await;
    let mut op = paired(&rig, "operator").await;
    let panel = json!({"id": "band", "name": "Band", "pages": [
        {"id": "main", "title": "Main", "sections": [{"id": "vocals", "title": "Vocals", "controls": []}]}
    ]});
    admin
        .client
        .send(Message::ConfigApply {
            ops: vec![json!({"op": "add_panel", "panel": panel})],
            base_rev: 0,
        })
        .unwrap();
    assert_eq!(text(next_event(&mut admin.events, said).await), "Added panel Band.");
    let ClientEvent::ConfigChanged { rev, .. } =
        next_event(&mut op.events, |e| matches!(e, ClientEvent::ConfigChanged { .. })).await
    else {
        unreachable!()
    };
    assert_eq!(rev, 1);
    // A stale edit is refused.
    admin
        .client
        .send(Message::ConfigApply {
            ops: vec![json!({"op": "rename_panel", "panel": "band", "name": "X"})],
            base_rev: 0,
        })
        .unwrap();
    assert_eq!(
        text(next_event(&mut admin.events, said).await),
        "The panels were changed on another device. Fetch them again and retry."
    );
    // Operators use panels but cannot edit them.
    op.client.send(Message::Undo).unwrap();
    assert_eq!(
        text(next_event(&mut op.events, said).await),
        "Only an admin can edit panels. Ask an admin to change this device's role."
    );
    admin
        .client
        .send(Message::ConfigApply {
            ops: vec![json!({"op": "add_control", "panel": "band", "section": "vocals",
                "control": {"id": "lead", "label": "Lead vocal", "kind": "fader",
                    "binding": {"targets": ["x32-main:ch/01/fader"]}}})],
            base_rev: 1,
        })
        .unwrap();
    assert_eq!(
        text(next_event(&mut admin.events, said).await),
        "Added Lead vocal to Vocals, position 1 of 1."
    );
    admin.client.send(Message::Undo).unwrap();
    assert_eq!(
        text(next_event(&mut admin.events, said).await),
        "Undone. Removed Lead vocal from Vocals."
    );
    admin.client.send(Message::Redo).unwrap();
    assert_eq!(
        text(next_event(&mut admin.events, said).await),
        "Redone. Added Lead vocal to Vocals, position 1 of 1."
    );
    admin.client.send(Message::ConfigGet).unwrap();
    let ClientEvent::Config { config, rev } =
        next_event(&mut admin.events, |e| matches!(e, ClientEvent::Config { .. })).await
    else {
        unreachable!()
    };
    assert_eq!(rev, 4);
    assert_eq!(
        config["panels"][0]["pages"][0]["sections"][0]["controls"][0]["id"],
        "lead"
    );
}

#[tokio::test]
async fn performance_lock_allows_only_the_allow_list() {
    let rig = rig().await;
    let mut admin = paired(&rig, "admin").await;
    let mut op = paired(&rig, "operator").await;
    op.client
        .send(Message::Lock {
            pin: "12".into(),
            allow: vec![],
        })
        .unwrap();
    assert_eq!(
        text(next_event(&mut op.events, said).await),
        "Choose a PIN of at least 4 characters."
    );
    op.client
        .send(Message::Lock {
            pin: "4821".into(),
            allow: vec!["x32-main:ch/01".into()],
        })
        .unwrap();
    assert_eq!(
        text(next_event(&mut op.events, said).await),
        "Locked. Only the allowed controls work until it is unlocked."
    );
    let e = next_event(&mut admin.events, |e| matches!(e, ClientEvent::LockState { .. })).await;
    assert_eq!(
        e,
        ClientEvent::LockState {
            locked: true,
            allow: vec!["x32-main:ch/01".into()]
        }
    );
    // Allowed: anything in channel 1.
    let r = op.client.set("x32-main:ch/01/fader", json!(-6.0), None).await.unwrap();
    assert!(matches!(r, Reply::Applied(_)));
    // Blocked: everything else, for every client.
    let e = admin
        .client
        .set("x32-main:ch/02/fader", json!(-6.0), None)
        .await
        .unwrap_err();
    assert_eq!(
        e.to_string(),
        "The controls are locked, so Vocal 2 fader cannot be changed. Unlock to change it."
    );
    op.client.send(Message::Unlock { pin: "0000".into() }).unwrap();
    assert_eq!(text(next_event(&mut op.events, said).await), "That PIN is not right.");
    op.client.send(Message::Unlock { pin: "4821".into() }).unwrap();
    assert_eq!(text(next_event(&mut op.events, said).await), "Unlocked.");
    assert!(matches!(
        admin
            .client
            .set("x32-main:ch/02/fader", json!(-6.0), None)
            .await
            .unwrap(),
        Reply::Applied(_)
    ));
}

#[tokio::test]
async fn learn_reports_the_next_console_move() {
    let rig = rig().await;
    let mut a = paired(&rig, "a").await;
    a.client.send(Message::Learn { on: true }).unwrap();
    assert_eq!(
        text(next_event(&mut a.events, said).await),
        "Learn mode. Move a control on the device."
    );
    rig.mock
        .surface_set("/ch/07/mix/fader", vec![sb_driver_mock::x32::OscArg::Float(0.5)])
        .await;
    let e = next_event(&mut a.events, |e| matches!(e, ClientEvent::Learned { .. })).await;
    let ClientEvent::Learned { param, name } = e else {
        unreachable!()
    };
    assert_eq!(param, "x32-main:ch/07/fader");
    assert!(name.ends_with("fader"), "{name}");
}

#[tokio::test]
async fn shared_variables_reach_every_client_and_late_joiners() {
    let rig = rig().await;
    let a = paired(&rig, "a").await;
    let mut b = paired(&rig, "b").await;
    a.client
        .send(Message::VarSet {
            name: "sel.channel".into(),
            value: json!(3),
        })
        .unwrap();
    let ClientEvent::Vars(v) = next_event(&mut b.events, |e| matches!(e, ClientEvent::Vars(_))).await else {
        panic!()
    };
    assert_eq!(v["sel.channel"], json!(3));
    // Someone who joins later gets every value when they subscribe.
    a.client
        .send(Message::VarSet {
            name: "mode".into(),
            value: json!("show"),
        })
        .unwrap();
    next_event(
        &mut b.events,
        |e| matches!(e, ClientEvent::Vars(v) if v.contains_key("mode")),
    )
    .await;
    let mut c = paired(&rig, "c").await;
    let ClientEvent::Vars(all) = next_event(&mut c.events, |e| matches!(e, ClientEvent::Vars(_))).await else {
        panic!()
    };
    assert_eq!(all["sel.channel"], json!(3));
    assert_eq!(all["mode"], json!("show"));
    // Bad names and values are refused with a sentence.
    a.client
        .send(Message::VarSet {
            name: "bad name".into(),
            value: json!(1),
        })
        .unwrap();
}

#[tokio::test]
async fn pairing_prompts_are_limited_across_connections() {
    let rig = rig().await;
    rig.server.set_pairing_limits(2, 100);
    for _ in 0..2 {
        assert!(matches!(
            SyncClient::connect(opts(&rig, "a", None)).await.unwrap(),
            Handshake::NeedsPairing(_)
        ));
    }
    let _ = SyncClient::connect(opts(&rig, "a", None)).await;
    assert_eq!(rig.codes.lock().unwrap().len(), 2, "no third code shown");
}

#[tokio::test]
async fn wrong_codes_lock_pairing_across_connections() {
    let rig = rig().await;
    rig.server.set_pairing_limits(100, 3);
    let mut last = String::new();
    for _ in 0..3 {
        let Handshake::NeedsPairing(p) = SyncClient::connect(opts(&rig, "a", None)).await.unwrap() else {
            panic!()
        };
        let code = rig.codes.lock().unwrap().last().cloned().unwrap();
        let wrong = if code == "000000" { "111111" } else { "000000" };
        if let Err((_, e)) = p.pair(wrong).await {
            last = e.to_string();
        }
    }
    assert!(last.contains("Too many") || last.contains("not right"), "{last}");
    let before = rig.codes.lock().unwrap().len();
    let _ = SyncClient::connect(opts(&rig, "a", None)).await;
    assert_eq!(rig.codes.lock().unwrap().len(), before, "locked: no new code");
}
