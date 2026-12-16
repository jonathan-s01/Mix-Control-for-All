// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

use std::collections::HashMap;

use sb_driver_x32::map::AddressMap;
use sb_model::{ParamTree, Value};

use crate::*;

struct W {
    tree: ParamTree,
    values: HashMap<String, Value>,
}

impl World for W {
    fn tree(&self) -> &ParamTree {
        &self.tree
    }
    fn value(&self, path: &str) -> Option<Value> {
        self.values.get(path).cloned()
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
    W { tree, values }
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
    assert_eq!(says(&e), vec!["Buses, over Channels. Channels 1 to 8"]);
    assert_eq!(feedback(&e, "flip"), vec![&Out::Led(true)]);
    let e = s.handle(&ev("fader2", Input::Touch), &w, 0);
    assert_eq!(
        says(&e)[0].split(", ").take(2).collect::<Vec<_>>(),
        vec!["Fader 2", "Bus 2"]
    );
    // Bank buttons are not bound on the bus layer: they fall through to channels.
    let e = s.handle(&ev("bank_right", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Channels 9 to 16"]);
    let e = s.handle(&ev("rec1", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Buses, over Channels. Channels 9 to 16. On Bus 10"]);
    // Bus 17 does not exist: that strip is silent rather than falling through.
    let e = s.handle(&ev("fader8", Input::Touch), &w, 0);
    assert_eq!(says(&e), vec!["Fader 8, Bus 16, unknown"]);
    s.handle(&ev("bank_right", Input::Press), &w, 0);
    let e = s.handle(&ev("fader2", Input::Touch), &w, 0);
    assert_eq!(says(&e), vec!["Fader 2, nothing assigned"]);
    let e = s.handle(&ev("flip", Input::Press), &w, 0);
    assert_eq!(says(&e), vec!["Buses off. Channels. Channels 17 to 24. On Channel 18"]);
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
            bindings: vec![SurfaceBinding {
                control: "mute1".into(),
                strip: None,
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
        bindings: vec![SurfaceBinding {
            control: "f1".into(),
            strip: None,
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
