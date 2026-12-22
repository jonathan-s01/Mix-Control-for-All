// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

use std::collections::HashMap;

use sb_driver_x32::map::AddressMap;
use sb_model::{ParamTree, Value};

use crate::*;

struct W {
    tree: ParamTree,
    values: HashMap<String, Value>,
    vars: HashMap<String, Value>,
}

impl World for W {
    fn tree(&self) -> &ParamTree {
        &self.tree
    }
    fn value(&self, path: &str) -> Option<Value> {
        self.values.get(path).cloned()
    }
    fn var(&self, name: &str) -> Option<Value> {
        self.vars.get(name).cloned()
    }
    fn component_target(&self, id: &str) -> Option<String> {
        let n = self.vars.get("sel.channel")?.as_number()?;
        (id == "strip-fader").then(|| format!("ch/{:02}/fader", n as u32))
    }
}

fn world() -> W {
    let names = HashMap::from([
        ("ch/01".to_string(), "Vocal 1".to_string()),
        ("ch/09".to_string(), "Keys".to_string()),
    ]);
    let tree = AddressMap::v1().build_tree(&names);
    let mut values = HashMap::new();
    for i in 1..=32 {
        values.insert(format!("ch/{i:02}/fader"), Value::Number(-6.0));
        values.insert(format!("ch/{i:02}/mute"), Value::Bool(false));
        values.insert(format!("ch/{i:02}/pan"), Value::Number(0.0));
    }
    values.insert("ch/01/mute".into(), Value::Bool(true));
    values.insert("main/st/mute".into(), Value::Bool(false));
    W {
        tree,
        values,
        vars: HashMap::new(),
    }
}

fn surface(strips: u8) -> Surface {
    Surface::new(SurfaceConfig {
        id: "nano".into(),
        name: "Platform Nano".into(),
        profile: ProfileConfig::MackieControl {
            strips,
            touch: true,
            master: false,
        },
        port: None,
        device: "x32".into(),
        announcer: Announcer::All,
        bank: BankConfig::default(),
        layers: vec![],
        preview_modifier: Some("shift".into()),
        publish: None,
        follow: None,
        feedback: Vec::new(),
    })
}

fn ev(control: &str, input: Input) -> InputEvent {
    InputEvent {
        control: control.into(),
        input,
    }
}

fn says(e: &[Effect]) -> Vec<&str> {
    e.iter()
        .filter_map(|e| match e {
            Effect::Say { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn sets(e: &[Effect]) -> Vec<(&str, &Value)> {
    e.iter()
        .filter_map(|e| match e {
            Effect::Set { path, value } => Some((path.as_str(), value)),
            _ => None,
        })
        .collect()
}

fn feedback<'a>(e: &'a [Effect], control: &str) -> Vec<&'a Out> {
    e.iter()
        .filter_map(|e| match e {
            Effect::Feedback(f) if f.control == control => Some(&f.out),
            _ => None,
        })
        .collect()
}

#[test]
fn touch_previews_without_changing_anything() {
    let w = world();
    let mut s = surface(8);
    // Touch on fader 1 (note 104) as raw MIDI.
    let e = s.feed(&[0x90, 104, 127], &w, 0);
    assert_eq!(says(&e), vec!["Fader 1, Vocal 1, minus 6 dB, muted"]);
    assert!(sets(&e).is_empty());
    let e = s.handle(&ev("mute2", Input::Touch), &w, 0);
    assert_eq!(says(&e), vec!["Mute button 2, Channel 2 mute, unmuted"]);
}

#[test]
fn faders_set_values_and_motors_stay_put_while_touched() {
    let mut w = world();
    let mut s = surface(8);
    s.refresh_all(&w);
    s.handle(&ev("fader1", Input::Touch), &w, 0);
    let e = s.handle(&ev("fader1", Input::Position(0.75)), &w, 0);
    assert_eq!(sets(&e), vec![("ch/01/fader", &Value::Number(0.0))]);
    // The console echoes the value, and someone else moves it again: no motor while touched.
    w.values.insert("ch/01/fader".into(), Value::Number(0.0));
    assert!(feedback(&s.param_changed("ch/01/fader", &w), "fader1").is_empty());
    w.values.insert("ch/01/fader".into(), Value::Number(-10.0));
    assert!(feedback(&s.param_changed("ch/01/fader", &w), "fader1").is_empty());
    // On release the motor goes to where the value really is.
    let e = s.handle(&ev("fader1", Input::Release), &w, 0);
    assert_eq!(feedback(&e, "fader1"), vec![&Out::Position(0.5)]);
}

#[test]
fn echo_from_an_untouched_control_is_not_sent_back() {
    let mut w = world();
    let mut s = surface(8);
    s.refresh_all(&w);
    let e = s.handle(&ev("vpot2", Input::Turn(1)), &w, 0);
    let (path, v) = sets(&e)[0];
    assert_eq!(path, "ch/02/pan");
    assert_eq!(says(&e).len(), 1, "encoders speak the new value");
    w.values.insert(path.into(), v.clone());
    // A pan turned by the encoder updates its ring (the ring is not the encoder's input).
    let fb = s.param_changed("ch/02/pan", &w);
    assert!(feedback(&fb, "vpot2").len() <= 1);
    // A fader moved without touch: the echo is suppressed.
    let e = s.handle(&ev("fader3", Input::Position(0.75)), &w, 0);
    w.values.insert("ch/03/fader".into(), sets(&e)[0].1.clone());
    assert!(feedback(&s.param_changed("ch/03/fader", &w), "fader3").is_empty());
}

#[test]
fn banks_move_strips_and_are_announced() {
    let w = world();
    let mut s = surface(8);
    s.refresh_all(&w);
    let e = s.handle(&ev("bank_right", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Channels 9 to 16"]);
    assert_eq!(feedback(&e, "fader1"), vec![&Out::Text("Keys".into())]);
    let e = s.handle(&ev("fader1", Input::Touch), &w, 0);
    assert_eq!(says(&e), vec!["Fader 1, Keys, minus 6 dB"]);
    for _ in 0..5 {
        s.handle(&ev("bank_right", Input::Press), &w, 0);
    }
    assert_eq!(s.bank_start(), 25);
    let e = s.handle(&ev("bank_right", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Already at the last channel. Channels 25 to 32"]);
    let e = s.handle(&ev("channel_left", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Channels 24 to 31"]);
}

#[test]
fn one_fader_surface_banks_one_channel_at_a_time() {
    let w = world();
    let mut s = surface(1);
    let e = s.handle(&ev("channel_right", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Channel 2"]);
    let e = s.handle(&ev("bank_right", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Channel 10"]);
    let e = s.handle(&ev("bank_left", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Channel 2"]);
    let e = s.handle(&ev("fader1", Input::Touch), &w, 0);
    assert_eq!(says(&e), vec!["Fader, Channel 2, minus 6 dB"]);
}

#[test]
fn layers_overlay_fall_through_and_where_am_i() {
    let w = world();
    let mut s = surface(8);
    let e = s.handle(&ev("flip", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Buses, over Channels. Buses 1 to 8"]);
    assert_eq!(feedback(&e, "flip"), vec![&Out::Led(true)]);
    let e = s.handle(&ev("fader2", Input::Touch), &w, 0);
    assert_eq!(
        says(&e)[0].split(", ").take(2).collect::<Vec<_>>(),
        vec!["Fader 2", "Bus 2"]
    );
    // The bus layer banks across its own 16 buses, so every strip always has one.
    let e = s.handle(&ev("bank_right", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Buses 9 to 16"]);
    let e = s.handle(&ev("rec1", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Buses, over Channels. Buses 9 to 16. On Bus 10"]);
    let e = s.handle(&ev("fader8", Input::Touch), &w, 0);
    assert_eq!(says(&e), vec!["Fader 8, Bus 16, unknown"]);
    let e = s.handle(&ev("bank_right", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Already at the last bus. Buses 9 to 16"]);
    // Channels stay where they were, and so do the buses.
    let e = s.handle(&ev("flip", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Buses off. Channels. Channels 1 to 8. On Channel 8"]);
    s.handle(&ev("bank_right", Input::Press), &w, 0);
    s.handle(&ev("bank_right", Input::Press), &w, 0);
    let e = s.handle(&ev("flip", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Buses, over Channels. Buses 9 to 16. On Bus 16"]);
}

#[test]
fn a_layer_with_no_bank_of_its_own_follows_the_one_below() {
    let w = world();
    let base = surface(8);
    let mut layers = base.layers().to_vec();
    layers[1].bank = None;
    let mut s = Surface::new(SurfaceConfig {
        layers,
        ..base.config().clone()
    });
    for _ in 0..2 {
        s.handle(&ev("bank_right", Input::Press), &w, 0);
    }
    let e = s.handle(&ev("flip", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Buses, over Channels. Channels 17 to 24"]);
    // Bus 18 does not exist: that strip is silent rather than falling through.
    let e = s.handle(&ev("fader2", Input::Touch), &w, 0);
    assert_eq!(says(&e), vec!["Fader 2, nothing assigned"]);
}

#[test]
fn every_mute_and_solo_button_speaks_from_raw_midi() {
    // The Platform Nano sends mute as notes 16 to 23 and solo as notes 8 to 15.
    let w = world();
    for strip in 0..8u8 {
        for (note, what) in [(16, "mute"), (8, "solo")] {
            let mut s = surface(8);
            let e = s.feed(&[0x90, note + strip, 127, 0x90, note + strip, 0], &w, 0);
            let path = format!("ch/{:02}/{what}", strip + 1);
            assert_eq!(sets(&e).len(), 1, "{path}");
            assert_eq!(sets(&e)[0].0, path);
            assert!(says(&e)[0].contains(what), "{path}: {:?}", says(&e));
        }
    }
}

#[test]
fn buttons_toggle_preview_modifier_and_confirm() {
    let w = world();
    let mut s = surface(8);
    let e = s.handle(&ev("mute2", Input::Press), &w, 0);
    assert_eq!(sets(&e), vec![("ch/02/mute", &Value::Bool(true))]);
    assert_eq!(says(&e), vec!["Channel 2 mute, muted"]);
    // Hold shift: buttons speak instead of acting.
    s.handle(&ev("shift", Input::Press), &w, 0);
    let e = s.handle(&ev("mute3", Input::Press), &w, 0);
    assert!(sets(&e).is_empty());
    assert_eq!(says(&e), vec!["Mute button 3, Channel 3 mute, unmuted"]);
    let e = s.handle(&ev("bank_left", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Bank left button, moves channel by -8"]);
    s.handle(&ev("shift", Input::Unpress), &w, 0);
    // Main mute needs a second press within 3 seconds.
    let mut s = Surface::new(SurfaceConfig {
        layers: vec![LayerConfig {
            id: "base".into(),
            name: "Main".into(),
            mode: LayerMode::Base,
            key: None,
            bank: None,
            when: None,
            bindings: vec![SurfaceBinding {
                control: "mute1".into(),
                strip: None,
                when: None,
                action: Action::Param {
                    target: "main/st/mute".into(),
                },
            }],
        }],
        ..s.config().clone()
    });
    let e = s.handle(&ev("mute1", Input::Press), &w, 1000);
    assert!(sets(&e).is_empty());
    assert_eq!(says(&e), vec!["Main stereo mute. Press again to confirm."]);
    let e = s.handle(&ev("mute1", Input::Press), &w, 5000);
    assert!(sets(&e).is_empty(), "too late: starts again");
    let e = s.handle(&ev("mute1", Input::Press), &w, 6000);
    assert_eq!(sets(&e), vec![("main/st/mute", &Value::Bool(true))]);
}

#[test]
fn feedback_drives_leds_and_the_display() {
    let mut w = world();
    let mut s = surface(8);
    let e = s.refresh_all(&w);
    assert_eq!(feedback(&e, "mute1"), vec![&Out::Led(true)]);
    assert_eq!(
        feedback(&e, "fader1"),
        vec![&Out::Position(0.6), &Out::Text("Vocal 1".into())]
    );
    assert!(s.refresh(&w).is_empty(), "nothing changed");
    w.values.insert("ch/01/mute".into(), Value::Bool(false));
    let e = s.param_changed("ch/01/mute", &w);
    assert_eq!(feedback(&e, "mute1"), vec![&Out::Led(false)]);
    let bytes = s.midi_for(&Feedback {
        control: "mute1".into(),
        out: Out::Led(false),
    });
    assert_eq!(bytes, vec![0x90, 16, 0]);
}

#[test]
fn nano_style_strip_stepping_speaks_and_is_remembered() {
    // The Platform Nano reports its channel buttons as select N plus a touch on fader N.
    let w = world();
    let mut s = surface(8);
    let e = s.feed(&[0x90, 25, 127, 0x90, 105, 127, 0x90, 25, 0, 0x90, 105, 0], &w, 0);
    assert_eq!(
        says(&e),
        vec!["Channel 2, minus 6 dB", "Fader 2, Channel 2, minus 6 dB"]
    );
    let e = s.handle(&ev("rec1", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Channels. Channels 1 to 8. On Channel 2"]);
    let e = s.handle(&ev("f1", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["F1 button, not used"]);
}

fn deck(columns: u8, rows: u8, knobs: u8) -> Surface {
    Surface::new(SurfaceConfig {
        profile: ProfileConfig::StreamDeck { columns, rows, knobs },
        preview_modifier: None,
        ..surface(8).config().clone()
    })
}

#[test]
fn a_stream_deck_labels_its_keys() {
    let mut w = world();
    let mut s = deck(5, 3, 0);
    let e = s.refresh_all(&w);
    let key = |e: &[Effect], id: &str| -> (String, bool) {
        let mut look = (String::new(), false);
        for o in feedback(e, id) {
            match o {
                Out::Text(t) => look.0 = t.clone(),
                Out::Led(on) => look.1 = *on,
                Out::Position(_) => {}
            }
        }
        look
    };
    assert_eq!(key(&e, "key1"), ("Vocal 1\nmuted".into(), true));
    assert_eq!(key(&e, "key2"), ("Channel 2\nunmuted".into(), false));
    assert_eq!(key(&e, "key11"), ("Back\n5".into(), false));
    assert_eq!(key(&e, "key13"), ("Where\nam I".into(), false));
    assert_eq!(key(&e, "key14"), ("Buses".into(), false));
    assert_eq!(key(&e, "key15"), ("Hear\nkey".into(), false));
    w.values.insert("ch/01/mute".into(), Value::Bool(false));
    let e = s.param_changed("ch/01/mute", &w);
    assert_eq!(key(&e, "key1"), ("Vocal 1\nunmuted".into(), false));
}

#[test]
fn a_stream_deck_acts_previews_and_banks() {
    let w = world();
    let mut s = deck(5, 3, 0);
    s.refresh_all(&w);
    let e = s.handle(&ev("key2", Input::Press), &w, 0);
    assert_eq!(sets(&e), vec![("ch/02/mute", &Value::Bool(true))]);
    assert_eq!(says(&e), vec!["Channel 2 mute, muted"]);
    // The second row is solo, for the same channels.
    let e = s.handle(&ev("key7", Input::Press), &w, 0);
    assert_eq!(sets(&e)[0].0, "ch/02/solo");
    // Hold the last key to hear another without using it.
    assert_eq!(s.preview_key().as_deref(), Some("Row 3, key 5"));
    let e = s.handle(&ev("key15", Input::Press), &w, 0);
    assert_eq!(feedback(&e, "key15"), vec![&Out::Led(true)]);
    let e = s.handle(&ev("key1", Input::Press), &w, 0);
    assert!(sets(&e).is_empty());
    assert_eq!(says(&e), vec!["Row 1, key 1, Vocal 1 mute, muted"]);
    s.handle(&ev("key15", Input::Unpress), &w, 0);
    let e = s.handle(&ev("key12", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Channels 6 to 10"]);
    let e = s.handle(&ev("key4", Input::Press), &w, 0);
    assert_eq!(sets(&e)[0].0, "ch/09/mute");
}

#[test]
fn every_stream_deck_size_has_sensible_layers() {
    let w = world();
    // Mini, Plus, Neo, standard, XL, Plus XL and Pedal.
    for (columns, rows, knobs) in [
        (3, 2, 0),
        (4, 2, 4),
        (4, 2, 0),
        (5, 3, 0),
        (8, 4, 0),
        (9, 4, 6),
        (3, 1, 0),
    ] {
        let mut s = deck(columns, rows, knobs);
        let ids: Vec<String> = s.controls().iter().map(|c| c.id.clone()).collect();
        for l in s.layers() {
            let controls = l.bindings.iter().map(|b| &b.control).chain(l.key.iter());
            for c in controls.filter(|c| !c.ends_with('*')) {
                assert!(ids.contains(c), "{columns} by {rows} has no {c}");
            }
        }
        let modifier = s.config().preview_modifier.clone();
        for l in s.layers() {
            assert!(!l.bindings.iter().any(|b| Some(&b.control) == modifier.as_ref()));
        }
        let e = s.handle(&ev("key1", Input::Press), &w, 0);
        assert_eq!(sets(&e).is_empty(), rows == 1, "a pedal only speaks");
        assert_eq!(says(&e).len(), 1);
    }
    let e = deck(4, 2, 4).handle(&ev("knob3", Input::Turn(2)), &w, 0);
    assert_eq!(sets(&e), vec![("ch/03/fader", &Value::Number(-5.0))]);
}

fn setvars(e: &[Effect]) -> Vec<(&str, &str)> {
    e.iter()
        .filter_map(|e| match e {
            Effect::SetVar { name, value } => Some((name.as_str(), value.as_str())),
            _ => None,
        })
        .collect()
}

#[test]
fn surface_publishes_the_channel_it_touches() {
    let w = world();
    let mut s = surface(8);
    s.refresh_all(&w);
    // Not published unless asked for.
    assert!(setvars(&s.handle(&ev("fader3", Input::Touch), &w, 0)).is_empty());
    let mut cfg = s.config().clone();
    cfg.publish = Some("sel.channel".into());
    let mut s = Surface::new(cfg);
    s.refresh_all(&w);
    assert_eq!(
        setvars(&s.handle(&ev("fader3", Input::Touch), &w, 0)),
        vec![("sel.channel", "3")]
    );
    s.handle(&ev("bank_right", Input::Press), &w, 0);
    assert_eq!(
        setvars(&s.handle(&ev("fader3", Input::Touch), &w, 0)),
        vec![("sel.channel", "11")]
    );
}

#[test]
fn surface_follows_a_channel_chosen_on_a_screen() {
    let w = world();
    let mut s = surface(8);
    s.refresh_all(&w);
    // Already on the strips: nothing moves.
    assert!(s.follow_channel(5, &w).is_empty());
    assert_eq!(s.bank_start(), 1);
    // Off the strips: the bank moves to the page that holds it, and says so.
    let e = s.follow_channel(12, &w);
    assert_eq!(says(&e), vec!["Channels 9 to 16"]);
    assert_eq!(s.bank_start(), 9);
    // Following what it published itself changes nothing.
    assert!(s.follow_channel(12, &w).is_empty());
    // Out of range is ignored.
    assert!(s.follow_channel(0, &w).is_empty() && s.follow_channel(99, &w).is_empty());
    // One-fader surface moves one channel at a time.
    let mut one = surface(1);
    one.refresh_all(&w);
    assert_eq!(says(&one.follow_channel(7, &w)), vec!["Channel 7"]);
    assert_eq!(one.bank_start(), 7);
}

#[test]
fn a_button_can_set_a_shared_variable() {
    let w = world();
    let mut cfg = surface(8).config().clone();
    cfg.layers = vec![LayerConfig {
        id: "base".into(),
        name: "Base".into(),
        mode: LayerMode::Base,
        key: None,
        bank: None,
        when: None,
        bindings: vec![SurfaceBinding {
            control: "f1".into(),
            strip: None,
            when: None,
            action: Action::SetVar {
                name: "mode".into(),
                value: "show".into(),
            },
        }],
    }];
    let mut s = Surface::new(cfg);
    s.refresh_all(&w);
    let e = s.handle(&ev("f1", Input::Press), &w, 0);
    assert_eq!(setvars(&e), vec![("mode", "show")]);
}

#[test]
fn holding_the_preview_button_describes_moved_controls_without_changing_them() {
    let w = world();
    let mut s = surface(8);
    s.handle(&ev("shift", Input::Press), &w, 0);
    // Moving a fader says what it is once, however far it moves, and sets nothing.
    let e = s.handle(&ev("fader1", Input::Position(0.75)), &w, 0);
    assert_eq!(says(&e), vec!["Fader 1, Vocal 1, minus 6 dB, muted"]);
    assert!(sets(&e).is_empty());
    let e = s.handle(&ev("fader1", Input::Position(0.8)), &w, 0);
    assert!(says(&e).is_empty() && sets(&e).is_empty());
    // Another control is described; coming back to the first describes it again.
    let e = s.handle(&ev("vpot2", Input::Turn(1)), &w, 0);
    assert_eq!(says(&e).len(), 1);
    assert!(sets(&e).is_empty());
    let e = s.handle(&ev("fader1", Input::Position(0.7)), &w, 0);
    assert_eq!(says(&e).len(), 1);
    // Released: controls act again.
    s.handle(&ev("shift", Input::Unpress), &w, 0);
    let e = s.handle(&ev("fader1", Input::Position(0.75)), &w, 0);
    assert_eq!(sets(&e).len(), 1);
}

fn two_layer_text() -> &'static str {
    "# Nano\n\
     surface nano\n\
     name Platform Nano\n\
     device x32\n\
     profile mackie strips=8\n\
     announcer all\n\
     publish sel.channel\n\
     \n\
     layer base\n\
     name Channels\n\
       fader* -> param ch/${nn}/fader when {mode} != \"locked\"\n\
       fader* -> speak ch/${nn}/fader\n\
       mute* -> param ch/${nn}/mute\n\
       f1 -> setvar mode show\n\
       rec* -> bank -8 strip=1\n"
}

#[test]
fn a_binding_with_a_condition_applies_only_while_it_holds() {
    let mut w = world();
    let cfg = text::parse(two_layer_text()).unwrap();
    let mut s = Surface::new(cfg);
    s.refresh_all(&w);
    assert!(s.is_conditional());
    // No variable set: the condition is mode != locked, and an unset mode is an error, so
    // the first binding does not apply and the fader falls to the speak binding.
    let e = s.handle(&ev("fader1", Input::Position(0.5)), &w, 0);
    assert!(sets(&e).is_empty());
    w.vars.insert("mode".into(), Value::Enum("show".into()));
    let e = s.handle(&ev("fader1", Input::Position(0.5)), &w, 0);
    assert_eq!(sets(&e).len(), 1);
    w.vars.insert("mode".into(), Value::Enum("locked".into()));
    let e = s.handle(&ev("fader1", Input::Position(0.6)), &w, 0);
    assert!(sets(&e).is_empty());
}

#[test]
fn conditions_can_read_device_parameters_and_the_bank() {
    let mut w = world();
    let mut cfg = text::parse(two_layer_text()).unwrap();
    cfg.layers[0].bindings[0].when = Some("{x32:ch/01/mute} == false and {bank.start} == 1".into());
    let mut s = Surface::new(cfg);
    s.refresh_all(&w);
    // Channel 1 is muted in the test world, so the condition fails.
    assert!(sets(&s.handle(&ev("fader1", Input::Position(0.5)), &w, 0)).is_empty());
    w.values.insert("ch/01/mute".into(), Value::Bool(false));
    assert_eq!(sets(&s.handle(&ev("fader1", Input::Position(0.5)), &w, 0)).len(), 1);
}

#[test]
fn text_mapping_reads_and_writes_the_same_config() {
    let cfg = text::parse(two_layer_text()).unwrap();
    assert_eq!(cfg.id, "nano");
    assert_eq!(cfg.publish.as_deref(), Some("sel.channel"));
    assert_eq!(cfg.layers[0].name, "Channels");
    assert_eq!(cfg.layers[0].bindings.len(), 5);
    assert_eq!(cfg.layers[0].bindings[0].when.as_deref(), Some("{mode} != \"locked\""));
    assert_eq!(cfg.layers[0].bindings[4].strip, Some(1));
    let again = text::parse(&text::to_text(&cfg).unwrap()).unwrap();
    assert_eq!(cfg, again);
}

#[test]
fn text_mapping_reports_every_mistake_with_its_line() {
    let errs = text::parse(
        "surface x\nwibble 3\nlayer l momentary\n  a -> fly\n  b -> param ch/01/fader when {a} +\nprofile oops\n",
    )
    .unwrap_err();
    let all = errs.join("\n");
    assert!(all.contains("Line 2: I do not know \"wibble\""), "{all}");
    assert!(all.contains("Line 3: Layer l is momentary but has no key"), "{all}");
    assert!(all.contains("Line 4: \"fly\" is not an action"), "{all}");
    assert!(all.contains("Line 6: The profile is mackie or streamdeck"), "{all}");
    assert!(all.contains("not valid"), "{all}");
    assert!(all.contains("no \"device\" line"), "{all}");
    assert!(text::parse("").unwrap_err()[0].contains("no \"surface\" line"));
}

#[test]
fn the_shipped_example_mapping_reads_and_resolves_on_the_x32_tree() {
    let text = include_str!("../../../../spec/mappings/nano-follow-mode.map");
    let cfg = text::parse(text).unwrap();
    assert_eq!(cfg.device, "x32-main");
    let mut cfg = cfg;
    cfg.device = "x32".into();
    let mut w = world();
    w.vars.insert("mode".into(), Value::Enum("show".into()));
    let mut s = Surface::new(cfg);
    s.refresh_all(&w);
    assert_eq!(sets(&s.handle(&ev("fader1", Input::Position(0.5)), &w, 0)).len(), 1);
    w.vars.insert("mode".into(), Value::Enum("locked".into()));
    assert!(sets(&s.handle(&ev("fader1", Input::Position(0.6)), &w, 0)).is_empty());
}

#[test]
fn feedback_rules_drive_lights_and_text_from_expressions() {
    let mut w = world();
    let mut cfg = text::parse(two_layer_text()).unwrap();
    cfg.feedback = text::parse(
        "surface s\ndevice x32\nfeedback f1 led {mode} == \"show\"\nfeedback f1 text Mode {mode} when {mode} != \"off\"\n",
    )
    .unwrap()
    .feedback;
    assert_eq!(cfg.feedback.len(), 2);
    let mut s = Surface::new(cfg);
    w.vars.insert("mode".into(), Value::Enum("show".into()));
    let fb = s.refresh_all(&w);
    let f1: Vec<_> = fb
        .iter()
        .filter_map(|e| match e {
            Effect::Feedback(f) if f.control == "f1" => Some(f.out.clone()),
            _ => None,
        })
        .collect();
    assert!(f1.contains(&Out::Led(true)), "{f1:?}");
    assert!(f1.contains(&Out::Text("Mode show".into())), "{f1:?}");
    // The variable changes; a refresh turns the light off.
    w.vars.insert("mode".into(), Value::Enum("locked".into()));
    let fb = s.refresh_all(&w);
    assert!(
        fb.iter()
            .any(|e| matches!(e, Effect::Feedback(f) if f.control == "f1" && f.out == Out::Led(false)))
    );
    // Rules survive a text round trip.
    let cfg = s.config().clone();
    assert_eq!(
        text::parse(&text::to_text(&cfg).unwrap()).unwrap().feedback,
        cfg.feedback
    );
}

#[test]
fn a_binding_can_follow_a_dashboard_component() {
    let mut w = world();
    let cfg = text::parse("surface s\ndevice x32\nlayer base\n  fader1 -> component strip-fader\n").unwrap();
    assert_eq!(text::parse(&text::to_text(&cfg).unwrap()).unwrap(), cfg);
    let mut s = Surface::new(cfg);
    assert!(s.is_conditional());
    // No selection yet: the component has no target, so nothing is set.
    s.refresh_all(&w);
    assert!(sets(&s.handle(&ev("fader1", Input::Position(0.5)), &w, 0)).is_empty());
    w.vars.insert("sel.channel".into(), Value::Number(5.0));
    let e = s.handle(&ev("fader1", Input::Position(0.5)), &w, 0);
    assert_eq!(sets(&e).len(), 1);
    assert!(format!("{e:?}").contains("ch/05/fader"));
}

#[test]
fn a_layer_with_a_condition_is_off_while_it_is_false() {
    let mut w = world();
    let text = "surface s\ndevice x32\nlayer base\n  fader1 -> param ch/01/fader\nlayer sends latching key=f1\nname Sends\nwhen {mode} == \"show\"\n  fader1 -> param ch/02/fader\n";
    let cfg = text::parse(text).unwrap();
    assert_eq!(text::parse(&text::to_text(&cfg).unwrap()).unwrap(), cfg);
    let mut s = Surface::new(cfg);
    assert!(s.is_conditional());
    s.refresh_all(&w);
    // Latch the layer on while its condition is false: the key does nothing useful.
    s.handle(&ev("f1", Input::Press), &w, 0);
    let e = s.handle(&ev("fader1", Input::Position(0.5)), &w, 0);
    assert!(format!("{e:?}").contains("ch/01/fader"), "{e:?}");
    // The condition becomes true: announced, and the latched layer takes over.
    w.vars.insert("mode".into(), Value::Enum("show".into()));
    let e = s.refresh(&w);
    assert!(says(&e).contains(&"Sends layer available"), "{:?}", says(&e));
    let e = s.handle(&ev("fader1", Input::Position(0.9)), &w, 0);
    assert!(format!("{e:?}").contains("ch/02/fader"), "{e:?}");
    w.vars.insert("mode".into(), Value::Enum("off".into()));
    let e = s.handle(&ev("fader1", Input::Position(0.7)), &w, 0);
    assert!(says(&e).contains(&"Sends layer unavailable"));
    assert!(format!("{e:?}").contains("ch/01/fader"));
}

mod wizard_tests {
    use crate::config::{Announcer, ProfileConfig};
    use crate::wizard::Wizard;

    fn wizard() -> Wizard {
        Wizard::new(
            vec![
                ("x32-main".into(), "Main X32".into()),
                ("lights".into(), "Stage lights".into()),
            ],
            vec![("ipad".into(), "Jonathan's iPad".into())],
        )
    }

    fn run(w: &mut Wizard, replies: &[&str]) {
        for r in replies {
            w.answer(r).unwrap_or_else(|e| panic!("{r}: {e}"));
        }
    }

    #[test]
    fn a_one_fader_surface_without_touch_asks_for_a_preview_button() {
        let mut w = wizard();
        assert!(w.question().unwrap().options.is_empty());
        run(&mut w, &["Platform Nano", "1", "1", "no", "no", "1", "3"]);
        let q = w.question().unwrap();
        assert!(q.text.contains("cannot sense touch"), "{q:?}");
        assert!(w.answer("nonsense").unwrap_err().contains("no button called nonsense"));
        run(&mut w, &["shift"]);
        assert!(w.question().unwrap().text.contains("Hold shift"));
        run(&mut w, &["yes"]);
        assert!(w.question().is_none());
        let c = w.finish().unwrap();
        assert_eq!(c.id, "platform-nano");
        assert_eq!(c.device, "x32-main");
        assert_eq!(c.announcer, Announcer::Client("ipad".into()));
        assert_eq!(c.preview_modifier.as_deref(), Some("shift"));
        assert_eq!(
            c.profile,
            ProfileConfig::MackieControl {
                strips: 1,
                touch: false,
                master: false
            }
        );
        // The same surface survives being written as a text mapping file and read back.
        let text = crate::text::to_text(&c).unwrap();
        assert_eq!(crate::text::parse(&text).unwrap().profile, c.profile);
    }

    #[test]
    fn bad_answers_explain_and_keep_the_question() {
        let mut w = wizard();
        assert_eq!(w.answer("  ").unwrap_err(), "Give the surface a name.");
        run(&mut w, &["Desk", "1"]);
        assert_eq!(w.answer("40").unwrap_err(), "Give a number of faders from 1 to 32.");
        assert!(w.question().unwrap().text.contains("How many faders"));
        run(&mut w, &["8", "yes", "yes"]);
        assert_eq!(w.answer("9").unwrap_err(), "Answer with a number from 1 to 2.");
        assert!(w.finish().is_none());
    }

    #[test]
    fn going_back_and_starting_again_work() {
        let mut w = wizard();
        run(&mut w, &["Desk", "1", "8"]);
        assert!(w.back());
        assert!(w.question().unwrap().text.contains("How many faders"));
        run(&mut w, &["8", "yes", "no", "2", "1"]);
        assert!(w.question().unwrap().text.contains("8 faders, with touch"));
        run(&mut w, &["no"]);
        assert!(w.question().unwrap().text.contains("called"));
        assert!(!w.back());
    }

    #[test]
    fn a_network_column_listens_on_the_network_only_when_asked() {
        let mut local = wizard();
        run(&mut local, &["Column", "3", "1", "1", "1", "yes"]);
        assert_eq!(local.finish().unwrap().port, None);
        let mut open = wizard();
        run(&mut open, &["Column", "3", "2", "1", "1", "yes"]);
        let c = open.finish().unwrap();
        assert_eq!(c.port.as_deref(), Some("0.0.0.0:7340"));
        assert!(matches!(c.profile, ProfileConfig::Hardware { .. }));
    }
}
