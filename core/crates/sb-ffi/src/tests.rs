// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! FFI surface tests against a real server and mock console.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sb_driver_api::{DeviceConfig, RefreshScope};
use sb_driver_mock::{MockX32, MockX32Options};
use sb_driver_x32::X32Driver;
use sb_engine::Engine;
use sb_server::{ClientStore, Server};

use super::*;

struct Rig {
    _mock: MockX32,
    addr: String,
    codes: Arc<Mutex<Vec<String>>>,
}

fn rig() -> Rig {
    rig_in(None)
}

/// A rig whose server keeps files (snapshots among them) in this folder.
fn rig_in(dir: Option<std::path::PathBuf>) -> Rig {
    RUNTIME.block_on(async {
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
        if let Some(dir) = dir {
            server.set_files(sb_server::Files::beside(dir.join("config.json")));
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        tokio::spawn(server.serve(listener));
        Rig {
            _mock: mock,
            addr,
            codes,
        }
    })
}

fn opts(rig: &Rig) -> ConnectOptions {
    ConnectOptions {
        address: rig.addr.clone(),
        client_id: "ipad".into(),
        device_name: "Test iPad".into(),
        token: None,
        screen_reader_active: true,
        platform: "test".into(),
    }
}

/// Drives async exports the way a foreign executor would: from outside the runtime.
fn block<T>(f: impl Future<Output = T>) -> T {
    futures_lite_block_on(f)
}

fn futures_lite_block_on<T>(f: impl Future<Output = T>) -> T {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(f)
}

fn paired(rig: &Rig) -> Arc<SwitchboardClient> {
    let ConnectOutcome::NeedsPairing { pairing, text, .. } = block(connect(opts(rig))).unwrap() else {
        panic!()
    };
    assert_eq!(text, "Enter the 6-digit pairing code shown on Rack Pi.");
    let code = rig.codes.lock().unwrap().last().cloned().unwrap();
    let spaced: String = code.chars().map(|c| format!("{c} ")).collect();
    match block(pairing.pair(spaced)).unwrap() {
        PairOutcome::Paired { client, token, role } => {
            assert!(!token.is_empty());
            assert!(role == "admin" || role == "operator");
            client
        }
        PairOutcome::WrongCode { text } => panic!("{text}"),
    }
}

#[test]
fn urls() {
    assert_eq!(server_url("192.168.1.20".into()), "ws://192.168.1.20:8650");
    assert_eq!(server_url("pi.local:9000".into()), "ws://pi.local:9000");
    assert_eq!(server_url("ws://x:1".into()), "ws://x:1");
    assert_eq!(server_url("fe80::1".into()), "ws://[fe80::1]:8650");
    assert_eq!(spoken_db(-12.5, false), "minus 12.5 dB");
}

#[test]
fn wrong_code_can_retry() {
    let rig = rig();
    let ConnectOutcome::NeedsPairing { pairing, .. } = block(connect(opts(&rig))).unwrap() else {
        panic!()
    };
    let code = rig.codes.lock().unwrap()[0].clone();
    let wrong = if code == "000000" { "111111" } else { "000000" };
    let PairOutcome::WrongCode { text } = block(pairing.pair(wrong.into())).unwrap() else {
        panic!()
    };
    assert_eq!(text, "That code is not right. 4 tries left.");
    assert!(matches!(block(pairing.pair(code)).unwrap(), PairOutcome::Paired { .. }));
}

#[test]
fn pages_and_strips() {
    let rig = rig();
    let c = paired(&rig);
    let devs = c.devices();
    assert_eq!(devs[0].name, "Main X32");
    let pages = c.pages("x32-main".into());
    let titles: Vec<&str> = pages.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(
        &titles[..7],
        &["Inputs", "Aux and FX", "Buses", "Matrix", "Main", "DCAs", "Mute groups"]
    );
    assert_eq!(titles[7], "Sends to Bus 1");
    assert_eq!(pages.len(), 7 + 16);
    assert!(c.control_pages("x32-main".into()).is_empty(), "a mixer is all strips");
    let inputs = &pages[0];
    assert_eq!(inputs.strips.len(), 32);
    let s = c.strip_state("x32-main".into(), inputs.strips[0].clone());
    assert_eq!(s.label, "Vocal 1, channel 1");
    assert_eq!(s.value, "0 dB");
    assert_eq!(
        c.strip_state("x32-main".into(), inputs.strips[20].clone()).label,
        "Channel 21"
    );
    let sends = &pages[7];
    assert_eq!(sends.strips[0].fader.as_deref(), Some("ch/01/send/01/level"));
    assert_eq!(c.strip_state("x32-main".into(), sends.strips[0].clone()).value, "off");
    let scenes = c.scenes("x32-main".into());
    assert_eq!(scenes.len(), 100);
    assert_eq!(scenes[1].name, "Service");
    assert_eq!(
        c.entry_hint("x32-main".into(), "ch/01/fader".into()),
        "Enter a level from off to plus 10 dB."
    );
}

#[test]
fn actions_and_confirmation() {
    let rig = rig();
    let c = paired(&rig);
    let d = || "x32-main".to_string();
    let r = block(c.set_text(d(), "ch/01/fader".into(), "-6".into())).unwrap();
    assert_eq!(
        r,
        ActionResult::Done {
            spoken: "Vocal 1 fader: minus 6 dB".into()
        }
    );
    let r = block(c.nudge(d(), "ch/01/fader".into(), -1, true)).unwrap();
    assert_eq!(
        r,
        ActionResult::Done {
            spoken: "Vocal 1 fader: minus 9 dB".into()
        }
    );
    let r = block(c.toggle(d(), "ch/01/mute".into())).unwrap();
    assert_eq!(
        r,
        ActionResult::Done {
            spoken: "Vocal 1 mute: muted".into()
        }
    );
    let strip = c.pages(d())[0].strips[0].clone();
    assert_eq!(c.strip_state(d(), strip).value, "minus 9 dB, muted");
    let e = block(c.set_text(d(), "ch/01/fader".into(), "loud".into())).unwrap_err();
    assert_eq!(e.to_string(), "Enter a level from off to plus 10 dB.");

    c.adjust(d(), "ch/01/fader".into(), 1, false).unwrap();
    assert_eq!(
        c.value_text(d(), "ch/01/fader".into()).unwrap(),
        "minus 8.5 dB",
        "visible at once"
    );
    assert!(c.adjust(d(), "main/st/mute".into(), 1, false).is_err());
    let sends = c.channel_sends(d(), "ch/01".into()).unwrap();
    assert_eq!(sends.title, "Vocal 1 sends");
    assert_eq!(sends.strips.len(), 16);
    assert_eq!(sends.strips[2].number_label, "bus 3");
    let ActionResult::NeedsConfirmation { token, text } = block(c.toggle(d(), "main/st/mute".into())).unwrap() else {
        panic!()
    };
    assert_eq!(text, "Main stereo mute. Activate again to confirm.");
    assert_eq!(
        block(c.confirm(token)).unwrap(),
        ActionResult::Done {
            spoken: "Main stereo mute: muted".into()
        }
    );
    let ActionResult::NeedsConfirmation { token, .. } = block(c.trigger(d(), "scene/001/recall".into())).unwrap()
    else {
        panic!()
    };
    assert_eq!(
        block(c.confirm(token)).unwrap(),
        ActionResult::Done {
            spoken: "Recall scene 1: done.".into()
        }
    );
}

struct Collect(Arc<Mutex<Vec<String>>>);

impl EventListener for Collect {
    fn on_value(&self, _d: String, _p: String, spoken: String, from_elsewhere: bool) {
        self.0.lock().unwrap().push(format!("{spoken} {from_elsewhere}"));
    }
    fn on_announcement(&self, text: String, _p: AnnouncementPriority, _i: bool) {
        self.0.lock().unwrap().push(text);
    }
    fn on_tree_changed(&self, d: String) {
        self.0.lock().unwrap().push(format!("tree {d}"));
    }
    fn on_health(&self, _d: String, _c: bool, t: String) {
        self.0.lock().unwrap().push(t);
    }
    fn on_error(&self, t: String) {
        self.0.lock().unwrap().push(t);
    }
    fn on_disconnected(&self) {}
    fn on_panels_changed(&self) {}
    fn on_lock_state(&self, _locked: bool) {}
    fn on_variables(&self, _values: std::collections::HashMap<String, String>) {}
    fn on_learned(&self, _device: String, _path: String, _name: String) {}
}

#[test]
fn listener_gets_changes_from_elsewhere() {
    let rig = rig();
    let a = paired(&rig);
    let b = paired(&rig);
    let seen = Arc::new(Mutex::new(Vec::new()));
    b.set_listener(Box::new(Collect(seen.clone())));
    block(a.set_text("x32-main".into(), "ch/04/fader".into(), "-20".into())).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    let want = "Bass fader: minus 20 dB true".to_string();
    while !seen.lock().unwrap().contains(&want) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(seen.lock().unwrap().contains(&want));
}

#[test]
fn meters_are_spoken_on_demand() {
    let rig = rig();
    let c = paired(&rig);
    let pages = c.pages("x32-main".into());
    let ch1 = pages[0].strips[0].clone();
    assert_eq!(ch1.meter.as_deref(), Some("ch/01"));
    let t = Instant::now();
    assert_eq!(
        block(c.speak_meter("x32-main".into(), ch1.clone())).unwrap(),
        "Vocal 1, peak minus 18"
    );
    assert!(
        t.elapsed() >= Duration::from_secs(1),
        "first request waits for a second of levels"
    );
    let t = Instant::now();
    // The console is still sending thousands of channel strip values in the background, which
    // can delay the first meter frames on a slow machine, so allow a few tries.
    let mut said = String::new();
    for _ in 0..4 {
        said = block(c.speak_meter("x32-main".into(), ch1.clone())).unwrap();
        if said == "Vocal 1, peak minus 18" {
            break;
        }
    }
    assert_eq!(said, "Vocal 1, peak minus 18");
    assert!(t.elapsed() < Duration::from_millis(200), "repeat requests are instant");
    let dca = pages.iter().find(|p| p.id == "dca").unwrap().strips[0].clone();
    assert_eq!(
        block(c.speak_meter("x32-main".into(), dca)).unwrap(),
        "DCA 1 has no meter."
    );
}

#[test]
fn direct_mode_with_the_demo_console() {
    let c = block(connect_direct(DirectOptions {
        console_address: String::new(),
        demo: true,
        device_name: "Test iPad".into(),
        screen_reader_active: true,
    }))
    .unwrap();
    assert_eq!(c.role(), "admin");
    let devs = c.devices();
    assert_eq!(devs.len(), 1);
    assert_eq!(devs[0].name, "Demo X32");
    // Values load in the background; wait for channel 1's name.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut pages = c.pages("x32-main".into());
    while (pages.is_empty() || pages[0].strips[0].name != "Vocal 1") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        pages = c.pages("x32-main".into());
    }
    let ch1 = pages[0].strips[0].clone();
    assert_eq!(ch1.name, "Vocal 1");
    let r = block(c.set_text("x32-main".into(), "ch/01/fader".into(), "-6".into())).unwrap();
    assert_eq!(
        r,
        ActionResult::Done {
            spoken: "Vocal 1 fader: minus 6 dB".into()
        }
    );
    assert_eq!(
        block(c.speak_meter("x32-main".into(), ch1)).unwrap(),
        "Vocal 1, peak minus 18"
    );

    // Dashboards resolve against the live model: names from the console, the selected channel.
    let json = builtin_dashboard("traditional-faders".into(), "x32-main".into()).unwrap();
    let vars = HashMap::from([("sel.channel".to_string(), "1".to_string())]);
    let out = c
        .resolve_dashboard(json, None, "main".into(), "mix".into(), vars, HashMap::new())
        .unwrap();
    assert!(out.contains("\"Channel 1, Vocal 1\""), "{out}");
    assert!(out.contains("x32-main:ch/01/gain"));
    let s = c.strip_for_group("x32-main".into(), "ch/01".into()).unwrap();
    assert_eq!(s.fader.as_deref(), Some("ch/01/fader"));
    assert_eq!(
        c.set_position("x32-main".into(), "ch/01/fader".into(), 0.75).unwrap(),
        "0 dB"
    );
    assert_eq!(
        c.value_text("x32-main".into(), "ch/01/fader".into()).as_deref(),
        Some("0 dB")
    );
}

#[test]
fn direct_mode_reports_a_missing_console() {
    let r = block(connect_direct(DirectOptions {
        console_address: "127.0.0.1:9".into(),
        demo: false,
        device_name: "Test iPad".into(),
        screen_reader_active: false,
    }));
    let Err(SwitchboardError::Failed { text }) = r else {
        panic!("expected an error")
    };
    assert!(text.starts_with("Could not connect to the console."), "{text}");
}

#[track_caller]
fn wait_until(mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[test]
fn custom_panels_from_a_template_with_limits_and_test_mode() {
    let c = block(connect_direct(DirectOptions {
        console_address: String::new(),
        demo: true,
        device_name: "Test iPad".into(),
        screen_reader_active: true,
    }))
    .unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    c.set_listener(Box::new(Collect(seen.clone())));
    wait_until(|| {
        c.pages("x32-main".into())
            .first()
            .is_some_and(|p| p.strips[0].name == "Vocal 1")
    });
    assert_eq!(c.templates().len(), 3);
    assert_eq!(c.groups("x32-main".into(), "bus".into()).len(), 16);
    c.add_from_template("x32-main".into(), "meeting-room".into(), None)
        .unwrap();
    wait_until(|| !c.custom_panels().is_empty());
    assert!(seen.lock().unwrap().iter().any(|t| t == "Added panel Meeting room."));
    let p = &c.custom_panels()[0];
    assert_eq!(p.name, "Meeting room");
    let room = p.pages[0].sections[0].controls[0].clone();
    assert_eq!(room.title, "Room volume");
    assert_eq!(room.max, Some(0.0));
    // Main starts at 0 dB, the limit: stepping up stays at 0.
    wait_until(|| c.control_value(room.clone()) == "0 dB");
    c.control_adjust(room.clone(), 1, true).unwrap();
    assert_eq!(c.control_value(room.clone()), "0 dB");
    c.control_adjust(room.clone(), -1, true).unwrap();
    assert_eq!(c.control_value(room.clone()), "minus 3 dB");
    let mute = p.pages[0].sections[0].controls[1].clone();
    assert_eq!(mute.kind, "toggle");
    wait_until(|| c.control_value(mute.clone()) == "unmuted");
    // Main mute is dangerous: it asks first.
    let r = block(c.control_activate(mute.clone())).unwrap();
    assert!(matches!(r, ActionResult::NeedsConfirmation { .. }), "{r:?}");
    c.set_test_mode(true);
    let r = block(c.set_text("x32-main".into(), "ch/01/fader".into(), "-6".into())).unwrap();
    assert_eq!(
        r,
        ActionResult::Done {
            spoken: "Test mode. Would set Vocal 1 fader to minus 6 dB.".into()
        }
    );
    c.set_test_mode(false);
    // Edits: rename, undo.
    let ch = p.pages[0].sections[1].controls[0].clone();
    c.rename_control(p.id.clone(), ch.id.clone(), "Pulpit".into()).unwrap();
    wait_until(|| c.custom_panels()[0].pages[0].sections[1].controls[0].title == "Pulpit");
    c.undo_edit().unwrap();
    wait_until(|| c.custom_panels()[0].pages[0].sections[1].controls[0].title == "Vocal 1");
    c.copy_auto_panel("x32-main".into(), "Desk".into()).unwrap();
    wait_until(|| c.custom_panels().len() == 2);
    let desk = &c.custom_panels()[1];
    let strip = desk.pages[0].sections[0].controls[0].clone();
    assert_eq!(strip.kind, "strip");
    assert_eq!(strip.strip.as_ref().unwrap().name, "Vocal 1");
    assert_eq!(c.control_value(strip), "0 dB");
}

struct Bytes(Arc<Mutex<Vec<Vec<u8>>>>);

impl SurfaceSink for Bytes {
    fn send(&self, bytes: Vec<u8>) {
        self.0.lock().unwrap().push(bytes);
    }
}

#[test]
fn a_midi_surface_in_direct_mode_lights_up_speaks_and_says_goodbye() {
    let c = block(connect_direct(DirectOptions {
        console_address: String::new(),
        demo: true,
        device_name: "Test iPad".into(),
        screen_reader_active: true,
    }))
    .unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    c.set_listener(Box::new(Collect(seen.clone())));
    wait_until(|| !c.pages("x32-main".into()).is_empty());
    let sent = Arc::new(Mutex::new(Vec::new()));
    let cfg = surface_config_json("nano".into(), "Platform Nano".into());
    let h = c.attach_surface(cfg, Box::new(Bytes(sent.clone()))).unwrap();
    // Connecting sends the faders, lights and names to the surface, and announces it.
    wait_until(|| !sent.lock().unwrap().is_empty());
    wait_until(|| {
        seen.lock()
            .unwrap()
            .iter()
            .any(|t| t.starts_with("Platform Nano ready."))
    });
    // A press of an unassigned or any control is answered by speech or feedback, never silence;
    // here just prove bytes in reach the logic: Mackie fader 1 touch (note 104 on).
    h.feed(vec![0x90, 104, 127]);
    wait_until(|| {
        seen.lock()
            .unwrap()
            .iter()
            .any(|t| t.starts_with("Fader") || t.contains("Vocal 1"))
    });
    h.close();
    wait_until(|| seen.lock().unwrap().iter().any(|t| t == "Platform Nano disconnected."));
}

#[test]
fn a_surface_needs_direct_mode() {
    let r = rig();
    let b = paired(&r);
    let err = b
        .attach_surface(
            surface_config_json("n".into(), "N".into()),
            Box::new(Bytes(Arc::default())),
        )
        .err();
    assert!(err.is_some());
}

#[test]
fn channel_strip_sections_read_in_order() {
    let rig = rig();
    let c = paired(&rig);
    let s = c.channel_strip("x32-main".into(), "ch/01".into());
    let titles: Vec<_> = s.iter().map(|x| x.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Preamp",
            "High-pass",
            "Gate",
            "Compressor",
            "EQ",
            "EQ band 1",
            "EQ band 2",
            "EQ band 3",
            "EQ band 4"
        ]
    );
    let comp = s.iter().find(|x| x.title == "Compressor").unwrap();
    assert_eq!(comp.controls[0].label, "On");
    assert!(
        comp.controls
            .iter()
            .any(|c| c.label == "Threshold" && c.path == "ch/01/dyn/thr")
    );
    assert!(s[0].controls.iter().any(|c| c.label == "Preamp gain"));
    assert!(c.channel_strip("x32-main".into(), "dca/1".into()).is_empty());
    assert_eq!(c.channel_strip("x32-main".into(), "bus/01".into()).len(), 8);
}

#[test]
fn eq_view_describes_every_band() {
    let rig = rig();
    let c = paired(&rig);
    let v = c.eq_view("x32-main".into(), "ch/01".into()).unwrap();
    assert_eq!(v.bands.len(), 4);
    assert_eq!(v.curve.len(), 96);
    assert!(
        v.summary.starts_with("Vocal 1 EQ off, 4 bands. Band 1, parametric,"),
        "{}",
        v.summary
    );
    assert!(c.eq_view("x32-main".into(), "dca/1".into()).is_none());
    assert_eq!(c.eq_view("x32-main".into(), "bus/01".into()).unwrap().bands.len(), 6);
}

#[test]
fn dynamics_view_draws_compressor_and_gate() {
    let rig = rig();
    let c = paired(&rig);
    let comp = c
        .dynamics_view("x32-main".into(), "ch/01".into(), "dyn".into())
        .unwrap();
    assert_eq!(comp.kind, "compressor");
    assert_eq!(comp.curve_in.len(), 61);
    assert_eq!(comp.curve_out.len(), 61);
    assert_eq!(comp.curve_in[0], -60.0);
    assert!(comp.summary.starts_with("Compressor "), "{}", comp.summary);
    assert!(
        comp.summary.contains("threshold") && comp.summary.contains("ratio"),
        "{}",
        comp.summary
    );
    assert!(comp.controls.iter().any(|k| k.path == "ch/01/dyn/thr"));
    let gate = c
        .dynamics_view("x32-main".into(), "ch/01".into(), "gate".into())
        .unwrap();
    assert_eq!(gate.kind, "gate");
    assert!(gate.summary.contains("range"), "{}", gate.summary);
    assert!(
        c.dynamics_view("x32-main".into(), "dca/1".into(), "dyn".into())
            .is_none()
    );
    assert!(
        c.dynamics_view("x32-main".into(), "ch/01".into(), "eq".into())
            .is_none()
    );
}

#[test]
fn test_rule_says_what_it_would_do() {
    let rig = rig();
    let c = paired(&rig);
    let json = crate::dashboard::builtin_dashboard("traditional-faders".into(), "x32-main".into()).unwrap();
    let mut d: serde_json::Value = serde_json::from_str(&json).unwrap();
    fn add(n: &mut serde_json::Value) {
        if n["id"] == "gain" {
            n["rules"] = serde_json::json!([{"when": "{sel.channel} == 3", "then": [{"announce": "Three"}]}]);
        }
        if let Some(cs) = n.get_mut("children").and_then(|c| c.as_array_mut()) {
            cs.iter_mut().for_each(add);
        }
    }
    for s in d["screens"].as_array_mut().unwrap() {
        for v in s["views"].as_array_mut().unwrap() {
            add(&mut v["root"]);
        }
    }
    let json = d.to_string();
    let vars = |n: &str| std::collections::HashMap::from([("sel.channel".to_string(), n.to_string())]);
    let yes = c.test_rule(json.clone(), "gain".into(), 1, vars("3")).unwrap();
    assert_eq!(
        yes,
        "The condition is true now. The rule says: when sel.channel equals 3: announce Three. Testing changed nothing."
    );
    let no = c.test_rule(json.clone(), "gain".into(), 1, vars("1")).unwrap();
    assert!(no.starts_with("The condition is false now."), "{no}");
    assert!(c.test_rule(json, "gain".into(), 2, vars("1")).is_err());
}

#[test]
fn control_info_gives_choices_and_positions() {
    let rig = rig();
    let c = paired(&rig);
    let ty = c.control_info("x32-main".into(), "ch/01/eq/1/type".into()).unwrap();
    assert_eq!(ty.kind, "enum");
    assert!(ty.choices.len() > 2, "{:?}", ty.choices);
    let current = ty.current.clone().unwrap();
    assert!(ty.choices.iter().any(|o| o.key == current));
    let pan = c.control_info("x32-main".into(), "ch/01/pan".into()).unwrap();
    let p = pan.position.unwrap();
    assert!((0.0..=1.0).contains(&p), "{p}");
    assert!(pan.choices.is_empty());
    assert!(c.control_info("x32-main".into(), "nothing/here".into()).is_none());
}

#[test]
fn direct_mode_rejects_unknown_mixers_and_demo_for_others() {
    let opts = || DirectOptions {
        console_address: "127.0.0.1:9".into(),
        demo: false,
        device_name: "Test iPad".into(),
        screen_reader_active: false,
    };
    assert!(block(connect_direct_mixer(opts(), "nope".into(), String::new())).is_err());
    assert!(block(connect_direct_mixer(opts(), "xair".into(), "xr99".into())).is_err());
    let mut demo = opts();
    demo.demo = true;
    assert!(block(connect_direct_mixer(demo, "wing".into(), String::new())).is_err());
    assert_eq!(direct_mixer_types().len(), 6);
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("sb-ffi-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn snapshots_save_plan_recall_delete() {
    let dir = temp_dir("snap");
    let rig = rig_in(Some(dir.clone()));
    let c = paired(&rig);
    c.set_listener(Box::new(Collect(Arc::default())));
    let snap = |action: &str, name: &str, prefixes: &[&str], names: bool| {
        block(c.snapshot_command(
            action.into(),
            name.into(),
            prefixes.iter().map(|p| p.to_string()).collect(),
            names,
        ))
    };
    let r = snap("list", "", &[], false);
    assert!(r.ok && r.names.is_empty(), "{r:?}");
    let r = snap("save", "Sunday", &["ch/04/"], true);
    assert!(r.ok && r.text.starts_with("Saved Sunday"), "{r:?}");
    assert_eq!(snap("list", "", &[], false).names, vec!["Sunday".to_string()]);
    block(c.set_text("x32-main".into(), "ch/04/fader".into(), "-20".into())).unwrap();
    let r = snap("plan", "Sunday", &["ch/04/"], false);
    assert!(r.ok && !r.text.is_empty(), "{r:?}");
    let r = snap("recall", "Sunday", &["ch/04/"], false);
    assert!(r.ok && r.text.starts_with("Recalled Sunday"), "{r:?}");
    let r = snap("plan", "Nope", &[], false);
    assert!(!r.ok && !r.text.is_empty());
    let r = snap("delete", "Sunday", &[], false);
    assert!(r.ok, "{r:?}");
    assert!(snap("list", "", &[], false).names.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn snapshots_without_a_data_folder_say_so() {
    let rig = rig();
    let c = paired(&rig);
    c.set_listener(Box::new(Collect(Arc::default())));
    let r = block(c.snapshot_command("list".into(), String::new(), vec![], false));
    assert!(!r.ok);
    assert!(r.text.contains("config file"), "{r:?}");
}

#[test]
fn wizard_asks_questions_and_rejects_nonsense() {
    let dir = temp_dir("wiz");
    let rig = rig_in(Some(dir.clone()));
    let c = paired(&rig);
    c.set_listener(Box::new(Collect(Arc::default())));
    let w = |action: &str, text: &str| block(c.wizard_command(action.into(), text.into()));
    let r = w("answer", "1");
    assert!(!r.ok && r.message.contains("No setup is running"), "{r:?}");
    let r = w("start", "");
    assert!(r.ok && !r.question.is_empty() && !r.done, "{r:?}");
    let r = w("back", "");
    assert!(!r.ok && r.message.contains("first question"), "{r:?}");
    let r = w("cancel", "");
    assert!(r.ok && r.message.contains("cancelled"), "{r:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn builtin_layouts_have_no_path_warnings_and_made_up_paths_do() {
    let rig = rig();
    let c = paired(&rig);
    for (id, _, _) in sb_ui::builtin_list() {
        let json = serde_json::to_string(&sb_ui::builtin(id, "x32-main").unwrap()).unwrap();
        let text = c.layout_report_for_device(json, "x32-main".into());
        assert!(
            text.contains("no problems") || !text.contains("does not exist"),
            "{id}: {text}"
        );
    }
    let json = serde_json::to_string(&sb_ui::builtin("traditional-faders", "x32-main").unwrap())
        .unwrap()
        .replace("main/st/fader", "main/st/level");
    let text = c.layout_report_for_device(json.clone(), "x32-main".into());
    assert!(text.contains("x32-main:main/st/level does not exist"), "{text}");
    assert!(text.contains("closest real path is x32-main:main/st/"), "{text}");
    let off = c.layout_report_for_device(json, "not-connected".into());
    assert!(!off.contains("does not exist"), "{off}");
}
