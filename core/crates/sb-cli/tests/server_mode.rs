// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! sb against a Switchboard server (milestone M2: two sb clients see each other's changes
//! within 100 ms).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sb_cli::Session;
use sb_cli::state::StateFile;
use sb_driver_api::{DeviceConfig, RefreshScope};
use sb_driver_mock::{MockX32, MockX32Options};
use sb_driver_x32::X32Driver;
use sb_engine::Engine;
use sb_server::{ClientStore, Server};

struct Rig {
    _mock: MockX32,
    url: String,
    codes: Arc<Mutex<Vec<String>>>,
}

async fn rig() -> Rig {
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
        .add_device("Main X32", Box::new(X32Driver::default()), cfg)
        .await
        .unwrap();
    engine
        .driver("x32-main")
        .unwrap()
        .refresh(RefreshScope::All)
        .await
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while engine.values("x32-main").len() < 4489 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let codes = Arc::new(Mutex::new(Vec::new()));
    let c = codes.clone();
    let server = Server::new(
        engine,
        ClientStore::in_memory(),
        "Rack Pi",
        Arc::new(move |_: &str, code: &str| c.lock().unwrap().push(code.into())),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(server.serve(listener));
    Rig {
        _mock: mock,
        url,
        codes,
    }
}

async fn run(s: &mut Session, line: &str) -> Vec<String> {
    s.run(line).await.1
}

async fn paired_session(rig: &Rig, state: StateFile) -> Session {
    let mut s = Session::with_state("x32-main", state);
    let out = run(&mut s, &format!("connect server {}", rig.url)).await;
    assert_eq!(
        out,
        vec!["Enter the 6-digit pairing code shown on Rack Pi. Type pair followed by the code."]
    );
    let code = rig.codes.lock().unwrap().last().cloned().unwrap();
    let out = run(&mut s, &code).await;
    assert!(out[0].starts_with("Paired as"), "{out:?}");
    assert_eq!(out.last().unwrap(), "Using Main X32, device ID x32-main.");
    s
}

#[tokio::test]
async fn pairing_is_remembered() {
    let rig = rig().await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sb.json");
    let mut s = paired_session(&rig, StateFile::open(&path)).await;
    assert_eq!(run(&mut s, "get ch/01/fader").await, vec!["Vocal 1 fader: 0 dB"]);
    drop(s);
    let mut again = Session::with_state("x32-main", StateFile::open(&path));
    let out = run(&mut again, &format!("connect server {}", rig.url)).await;
    assert_eq!(out[0], "Connected to the server. 1 device.");
    assert_eq!(rig.codes.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn commands_work_through_the_server() {
    let rig = rig().await;
    let mut s = paired_session(&rig, StateFile::in_memory()).await;
    assert_eq!(
        run(&mut s, "set ch/01/fader -6").await,
        vec!["Vocal 1 fader: minus 6 dB"]
    );
    assert_eq!(
        run(&mut s, "down ch/01 2 coarse").await,
        vec!["Vocal 1 fader: minus 12 dB"]
    );
    assert_eq!(run(&mut s, "mute ch/02").await, vec!["Vocal 2 mute: muted"]);
    assert_eq!(run(&mut s, "get ch/02/mute").await, vec!["Vocal 2 mute: muted"]);
    assert_eq!(run(&mut s, "ls ch").await.len(), 32);
    assert_eq!(run(&mut s, "devices").await, vec!["x32-main: Main X32, connected"]);
    assert_eq!(run(&mut s, "meter ch/01").await, vec!["Vocal 1, peak minus 18"]);
    assert_eq!(
        run(&mut s, "mute main/st").await,
        vec!["Main stereo mute. Activate again to confirm. Repeat the command within 3 seconds."]
    );
    assert_eq!(run(&mut s, "mute main/st").await, vec!["Main stereo mute: muted"]);
    assert!(run(&mut s, "recall 2").await[0].contains("Activate again"));
    assert_eq!(run(&mut s, "recall 2").await, vec!["Recall scene 2: done."]);
}

#[tokio::test]
async fn two_sb_clients_see_each_others_changes_within_100_ms() {
    let rig = rig().await;
    let mut a = paired_session(&rig, StateFile::in_memory()).await;
    let mut b = paired_session(&rig, StateFile::in_memory()).await;
    run(&mut b, "watch ch/07").await;
    // Let the initial read of the channel strip settle, so only the changes below are seen.
    while tokio::time::timeout(Duration::from_millis(500), b.next_event())
        .await
        .is_ok()
    {}
    for (cmd, expect) in [
        ("set ch/07/fader -12.5", "Snare fader: minus 12.5 dB, from another app"),
        ("mute ch/07", "Snare mute: muted, from another app"),
        ("set ch/07/pan L20", "Snare pan: left 20, from another app"),
    ] {
        let started = Instant::now();
        run(&mut a, cmd).await;
        let line = loop {
            let e = tokio::time::timeout(Duration::from_secs(1), b.next_event())
                .await
                .expect("in time")
                .unwrap();
            if let Some(l) = b.describe_event(&e).into_iter().next() {
                break l;
            }
        };
        let took = started.elapsed();
        assert_eq!(line, expect);
        assert!(took < Duration::from_millis(100), "{cmd} took {took:?}");
    }
}

#[tokio::test]
async fn panels_from_templates_and_copies() {
    let rig = rig().await;
    let mut s = paired_session(&rig, StateFile::in_memory()).await;
    assert_eq!(
        run(&mut s, "panels").await,
        vec!["There are no custom panels yet. Use templates, or copy NAME to start one."]
    );
    assert_eq!(run(&mut s, "templates").await.len(), 3);
    assert_eq!(
        run(&mut s, "template monitor-mix bus/03").await,
        vec!["Added panel Bus 3 monitor mix."]
    );
    assert_eq!(run(&mut s, "copy My desk").await, vec!["Added panel My desk."]);
    let list = run(&mut s, "panels").await;
    assert_eq!(list.len(), 2, "{list:?}");
    assert!(
        list[0].starts_with("bus-3-monitor-mix: Bus 3 monitor mix, 1 pages, 97 controls"),
        "{list:?}"
    );
    let read = run(&mut s, "panel bus-3-monitor-mix").await;
    assert_eq!(read[1], "Page Bus 3, ID bus-3");
    assert_eq!(read[2], "Section Master, ID master-section");
    assert!(read[4].starts_with("Section Sends"), "{read:?}");
    assert_eq!(
        run(
            &mut s,
            r#"edit {"op":"rename_panel","panel":"my-desk","name":"Front desk"}"#
        )
        .await,
        vec!["Renamed panel My desk to Front desk."]
    );
}
