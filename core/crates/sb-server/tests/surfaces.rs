// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Surfaces on the server (milestone M6): MIDI in, console changes out, previews to the
//! announcer device only, motor and LED feedback back to the surface.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sb_driver_api::DeviceConfig;
use sb_driver_mock::{MockX32, MockX32Options};
use sb_driver_x32::X32Driver;
use sb_engine::Engine;
use sb_server::surfaces::{DeckBackend, DeckLink, MidiLink, from_config, keep_running_deck};
use sb_server::{ClientStore, Server};
use sb_surface::{Feedback, Input, InputEvent, Out};
use sb_sync::Caps;
use sb_sync::client::{ClientEvent, ClientOptions, Handshake, Ready, SyncClient};
use serde_json::json;
use tokio::sync::mpsc;

async fn rig() -> (MockX32, Arc<Server>, String, Arc<Mutex<Vec<String>>>) {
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
        .refresh(sb_driver_api::RefreshScope::All)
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
        "Test server",
        Arc::new(move |_: &str, code: &str| c.lock().unwrap().push(code.to_string())),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(server.clone().serve(listener));
    (mock, server, url, codes)
}

async fn paired(url: &str, codes: &Mutex<Vec<String>>, id: &str) -> Ready {
    let o = ClientOptions {
        url: url.into(),
        client_id: id.into(),
        device_name: id.into(),
        token: None,
        caps: Caps::default(),
    };
    let Handshake::NeedsPairing(p) = SyncClient::connect(o).await.unwrap() else {
        panic!()
    };
    let code = codes.lock().unwrap().last().cloned().unwrap();
    p.pair(&code).await.ok().unwrap()
}

async fn said(r: &mut Ready, want: &str) {
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut heard = Vec::new();
    while Instant::now() < deadline {
        if let Ok(Some(ClientEvent::Announce(a))) =
            tokio::time::timeout(Duration::from_millis(100), r.events.recv()).await
        {
            if a.text == want {
                return;
            }
            heard.push(a.text);
        }
    }
    panic!("never heard {want:?}; heard {heard:?}");
}

fn heard_anything(r: &mut Ready) -> Vec<String> {
    let mut v = Vec::new();
    while let Ok(e) = r.events.try_recv() {
        if let ClientEvent::Announce(a) = e {
            v.push(a.text);
        }
    }
    v
}

async fn midi_out(rx: &mut std::sync::mpsc::Receiver<Vec<u8>>, want: &[u8]) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        while let Ok(b) = rx.try_recv() {
            if b == want {
                return;
            }
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("surface never got {want:?}");
}

#[tokio::test]
async fn a_mackie_surface_previews_to_its_announcer_and_follows_the_console() {
    let (mock, server, url, codes) = rig().await;
    let mut ipad = paired(&url, &codes, "ipad").await;
    let mut phone = paired(&url, &codes, "phone").await;
    let config = json!({ "surfaces": [{
        "id": "nano",
        "name": "Platform Nano",
        "profile": { "type": "mackie_control", "strips": 1 },
        "device": "x32-main",
        "announcer": { "client": "ipad" },
        "preview_modifier": "shift"
    }]});
    let (surfaces, errors) = from_config(&config);
    assert!(errors.is_empty(), "{errors:?}");
    let (to_tx, mut to_rx) = std::sync::mpsc::channel();
    let (from_tx, from_rx) = mpsc::unbounded_channel();
    tokio::spawn(sb_server::surfaces::run(
        server.clone(),
        surfaces[0].clone(),
        MidiLink {
            to_surface: to_tx,
            from_surface: from_rx,
        },
    ));
    said(&mut ipad, "Platform Nano ready. Channels. Channel 1, Vocal 1").await;
    // The motor goes to channel 1's fader (0 dB is position 0.75: pitch bend 12287).
    midi_out(&mut to_rx, &[0xE0, 127, 95]).await;
    // Touch: a preview, only on the iPad.
    from_tx.send(vec![0x90, 104, 127]).unwrap();
    said(&mut ipad, "Fader, Vocal 1, 0 dB").await;
    // Move the fader to the bottom of the 0 to -10 segment: -10 dB on the console.
    from_tx.send(vec![0xE0, 0, 64]).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let v = mock.get("/ch/01/mix/fader").and_then(|a| a.first().cloned());
        if let Some(sb_driver_mock::x32::OscArg::Float(f)) = v
            && (f - 0.5).abs() < 0.001
        {
            break;
        }
        assert!(Instant::now() < deadline, "the console fader did not move: {v:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    from_tx.send(vec![0x90, 104, 0]).unwrap();
    // Next channel, then mute it from the surface.
    from_tx.send(vec![0x90, 49, 127, 0x90, 49, 0]).unwrap();
    said(&mut ipad, "Channel 2, Vocal 2").await;
    from_tx.send(vec![0x90, 16, 127, 0x90, 16, 0]).unwrap();
    said(&mut ipad, "Vocal 2 mute, muted").await;
    midi_out(&mut to_rx, &[0x90, 16, 127]).await;
    // Unmuted on the console: the LED follows.
    mock.surface_set("/ch/02/mix/on", vec![sb_driver_mock::x32::OscArg::Int(1)])
        .await;
    midi_out(&mut to_rx, &[0x90, 16, 0]).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let other = heard_anything(&mut phone);
    assert!(
        !other.iter().any(|t| t.contains("Vocal") || t.contains("Nano")),
        "the phone heard the surface: {other:?}"
    );
}

#[test]
fn the_example_config_surfaces_load() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../spec/config/examples/x32-with-surfaces.json"
    );
    let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let (surfaces, errors) = from_config(&json);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(surfaces.len(), 2);
    assert_eq!(surfaces[1].layers[0].bindings.len(), 3);
}

type DeckEnds = (std::sync::mpsc::Receiver<Feedback>, mpsc::UnboundedSender<InputEvent>);

/// A fake six-key deck. Each opening hands its other end to the test.
struct FakeDeck(std::sync::mpsc::Sender<DeckEnds>);

impl DeckBackend for FakeDeck {
    fn open(&self, serial: Option<&str>) -> Result<DeckLink, String> {
        assert_eq!(serial, Some("AB12"));
        let (to_deck, outs) = std::sync::mpsc::channel();
        let (press, from_deck) = mpsc::unbounded_channel();
        self.0.send((outs, press)).map_err(|e| e.to_string())?;
        Ok(DeckLink {
            size: (3, 2, 0),
            to_deck,
            from_deck,
        })
    }
}

#[tokio::test]
async fn a_stream_deck_works_the_console_and_shows_it() {
    let (mock, server, url, codes) = rig().await;
    let mut ipad = paired(&url, &codes, "ipad").await;
    let config = json!({ "surfaces": [{
        "id": "deck", "name": "Deck", "profile": { "type": "stream_deck" }, "port": "AB12",
        "device": "x32-main", "announcer": { "client": "ipad" }
    }]});
    let (mut surfaces, errors) = from_config(&config);
    assert!(errors.is_empty(), "{errors:?}");
    let (opened, ends) = std::sync::mpsc::channel();
    tokio::spawn(keep_running_deck(
        server.clone(),
        surfaces.remove(0),
        Arc::new(FakeDeck(opened)),
    ));
    // The size comes from the deck, not the config's default of 15 keys.
    said(
        &mut ipad,
        "Deck ready. Channels. Channels 1 to 3. Hold Row 2, key 3, and press another button to hear what it does.",
    )
    .await;
    let (outs, press) = ends.recv().unwrap();
    press
        .send(InputEvent {
            control: "key2".into(),
            input: Input::Press,
        })
        .unwrap();
    said(&mut ipad, "Vocal 2 mute, muted").await;
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut look = String::new();
    while look != "Vocal 2\nmuted" {
        assert!(Instant::now() < deadline, "key 2 shows {look:?}");
        if let Ok(f) = outs.recv_timeout(Duration::from_millis(20))
            && f.control == "key2"
            && let Out::Text(t) = f.out
        {
            look = t;
        }
        tokio::task::yield_now().await;
    }
    drop(mock);
    drop(press);
    said(&mut ipad, "Deck disconnected.").await;
}

#[tokio::test]
async fn snapshots_save_plan_recall_and_refuse_while_locked() {
    let (mock, server, url, codes) = rig().await;
    let dir = std::env::temp_dir().join(format!("sb-snaps-{}", std::process::id()));
    server.set_files(sb_server::editor::Files::beside(dir.join("config.json")));
    let mut ipad = paired(&url, &codes, "ipad").await;
    let ask = |action: &str, name: &str, req: u64| sb_sync::Message::SnapshotCmd {
        req,
        action: action.into(),
        name: name.into(),
        scope: None,
    };
    async fn reply(r: &mut Ready, req: u64) -> (bool, String, Vec<String>) {
        loop {
            let e = tokio::time::timeout(Duration::from_secs(5), r.events.recv())
                .await
                .unwrap()
                .unwrap();
            if let ClientEvent::Snapshot {
                req: q,
                ok,
                text,
                names,
            } = e
                && q == req
            {
                return (ok, text, names);
            }
        }
    }
    ipad.client.send(ask("list", "", 1)).unwrap();
    assert_eq!(reply(&mut ipad, 1).await.1, "There are no snapshots.");
    ipad.client.send(ask("save", "Sunday", 2)).unwrap();
    let (ok, text, _) = reply(&mut ipad, 2).await;
    assert!(ok && text.starts_with("Saved Sunday with"), "{text}");
    ipad.client.send(ask("list", "", 3)).unwrap();
    let l = reply(&mut ipad, 3).await;
    assert_eq!(l.2, vec!["Sunday".to_string()], "{l:?}");
    // Change a fader on the console, plan, then recall.
    mock.surface_set("/ch/01/mix/fader", vec![sb_driver_mock::x32::OscArg::Float(0.2)])
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    ipad.client.send(ask("plan", "Sunday", 4)).unwrap();
    let (_, text, _) = reply(&mut ipad, 4).await;
    assert!(text.starts_with("1 change"), "{text}");
    ipad.client.send(ask("recall", "Sunday", 5)).unwrap();
    let (ok, text, _) = reply(&mut ipad, 5).await;
    assert!(ok && text.starts_with("Recalled Sunday. 1 changed"), "{text}");
    ipad.client.send(ask("recall", "Missing", 6)).unwrap();
    assert_eq!(reply(&mut ipad, 6).await.1, "There is no snapshot called Missing.");
    ipad.client
        .send(sb_sync::Message::Lock {
            pin: "1234".into(),
            allow: vec![],
        })
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    ipad.client.send(ask("recall", "Sunday", 7)).unwrap();
    let (ok, text, _) = reply(&mut ipad, 7).await;
    assert!(!ok && text.starts_with("Locked."), "{text}");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn the_setup_wizard_runs_over_the_protocol_and_saves_the_mapping() {
    let (_mock, server, url, codes) = rig().await;
    let dir = std::env::temp_dir().join(format!("sb-wiz-{}", std::process::id()));
    server.set_files(sb_server::editor::Files::beside(dir.join("config.json")));
    let mut ipad = paired(&url, &codes, "ipad").await;
    async fn step(r: &mut Ready, req: u64, action: &str, text: &str) -> sb_sync::Message {
        r.client
            .send(sb_sync::Message::WizardCmd {
                req,
                action: action.into(),
                text: text.into(),
            })
            .unwrap();
        loop {
            let m = tokio::time::timeout(Duration::from_secs(5), r.events.recv())
                .await
                .unwrap()
                .unwrap();
            if let ClientEvent::Wizard(w) = m {
                return w;
            }
        }
    }
    let sb_sync::Message::WizardReply { question, .. } = step(&mut ipad, 1, "start", "").await else {
        panic!()
    };
    assert_eq!(question, "What should this surface be called?");
    let sb_sync::Message::WizardReply { ok, message, .. } = step(&mut ipad, 2, "answer", "  ").await else {
        panic!()
    };
    assert!(!ok && message == "Give the surface a name.");
    let mut last = None;
    for (i, a) in ["Desk", "1", "8", "yes", "no", "1", "1", "yes"].iter().enumerate() {
        last = Some(step(&mut ipad, 3 + i as u64, "answer", a).await);
    }
    let Some(sb_sync::Message::WizardReply {
        done, mapping, message, ..
    }) = last
    else {
        panic!()
    };
    assert!(done && mapping.contains("surface desk"), "{mapping}");
    assert!(message.contains("mapping_file"), "{message}");
    assert!(dir.join("surfaces/desk.map").exists());
    let _ = std::fs::remove_dir_all(dir);
}
