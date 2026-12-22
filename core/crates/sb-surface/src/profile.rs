// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Profiles turn MIDI into surface events and feedback into MIDI (spec 10.6).
//!
//! VERIFY: the Mackie Control numbers below follow the commonly published Mackie Control
//! Universal layout. Check each against the iCON Platform Nano with a MIDI monitor (spec 21).

use std::collections::HashMap;

use crate::config::{
    Action, BankConfig, ControlKind, GenericControl, LayerConfig, LayerMode, MsgPattern, ProfileConfig, Relative,
    SurfaceBinding,
};
use crate::deck;
use crate::midi::{Combiner, MidiMsg, Parser, Wide};

/// What a surface control can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlInfo {
    /// Control ID.
    pub id: String,
    /// Kind.
    pub kind: ControlKind,
    /// Reports touch.
    pub touch: bool,
    /// Can be moved by the host (motor fader, LED ring, button light).
    pub feedback: bool,
    /// Spoken position, for example "Fader 3".
    pub position: String,
}

/// Something the person did on the surface.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    /// Finger on, without moving.
    Touch,
    /// Finger off.
    Release,
    /// An absolute position from 0.0 to 1.0.
    Position(f64),
    /// A relative turn, in steps.
    Turn(i32),
    /// Button down.
    Press,
    /// Button up.
    Unpress,
}

/// An input on one control.
#[derive(Debug, Clone, PartialEq)]
pub struct InputEvent {
    /// Control ID.
    pub control: String,
    /// What happened.
    pub input: Input,
}

/// Feedback for one control.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    /// Motor fader or LED ring position, 0.0 to 1.0.
    Position(f64),
    /// A button light.
    Led(bool),
    /// Display text for the control's strip.
    Text(String),
}

/// Feedback for one control.
#[derive(Debug, Clone, PartialEq)]
pub struct Feedback {
    /// Control ID.
    pub control: String,
    /// What to show.
    pub out: Out,
}

/// A running profile: decodes input bytes, encodes feedback.
#[derive(Debug)]
pub struct Profile {
    config: ProfileConfig,
    parser: Parser,
    combiner: Combiner,
    controls: Vec<ControlInfo>,
}

/// Mackie Control named buttons: note number, ID, spoken name.
const MC_BUTTONS: &[(u8, &str, &str)] = &[
    (40, "assign_track", "Track button"),
    (41, "assign_send", "Send button"),
    (42, "assign_pan", "Pan button"),
    (43, "assign_plugin", "Plug-in button"),
    (44, "assign_eq", "EQ button"),
    (45, "assign_instrument", "Instrument button"),
    (46, "bank_left", "Bank left button"),
    (47, "bank_right", "Bank right button"),
    (48, "channel_left", "Channel left button"),
    (49, "channel_right", "Channel right button"),
    (50, "flip", "Flip button"),
    (51, "global", "Global view button"),
    (52, "name_value", "Name and value button"),
    (53, "smpte_beats", "SMPTE and beats button"),
    (54, "f1", "F1 button"),
    (55, "f2", "F2 button"),
    (56, "f3", "F3 button"),
    (57, "f4", "F4 button"),
    (58, "f5", "F5 button"),
    (59, "f6", "F6 button"),
    (60, "f7", "F7 button"),
    (61, "f8", "F8 button"),
    (62, "midi_tracks", "MIDI tracks button"),
    (63, "inputs", "Inputs button"),
    (64, "audio_tracks", "Audio tracks button"),
    (65, "audio_instrument", "Audio instrument button"),
    (66, "aux", "Aux button"),
    (67, "busses", "Buses button"),
    (68, "outputs", "Outputs button"),
    (69, "user", "User button"),
    (70, "shift", "Shift button"),
    (71, "option", "Option button"),
    (72, "control", "Control button"),
    (73, "alt", "Alt button"),
    (74, "read", "Read button"),
    (75, "write", "Write button"),
    (76, "trim", "Trim button"),
    (77, "touch", "Touch button"),
    (78, "latch", "Latch button"),
    (79, "group", "Group button"),
    (80, "save", "Save button"),
    (81, "undo", "Undo button"),
    (82, "cancel", "Cancel button"),
    (83, "enter", "Enter button"),
    (84, "marker", "Marker button"),
    (85, "nudge", "Nudge button"),
    (86, "cycle", "Cycle button"),
    (87, "drop", "Drop button"),
    (88, "replace", "Replace button"),
    (89, "click", "Click button"),
    (90, "solo_global", "Global solo button"),
    (91, "rewind", "Rewind button"),
    (92, "forward", "Fast forward button"),
    (93, "stop", "Stop button"),
    (94, "play", "Play button"),
    (95, "record", "Record button"),
    (96, "up", "Up button"),
    (97, "down", "Down button"),
    (98, "left", "Left button"),
    (99, "right", "Right button"),
    (100, "zoom", "Zoom button"),
    (101, "scrub", "Scrub button"),
    (102, "user_a", "User switch A"),
    (103, "user_b", "User switch B"),
];

/// Per-strip button rows: first note, ID prefix, spoken name.
const MC_ROWS: &[(u8, &str, &str)] = &[
    (0, "rec", "Record arm button"),
    (8, "solo", "Solo button"),
    (16, "mute", "Mute button"),
    (24, "select", "Select button"),
    (32, "vpot_press", "Knob press"),
];

const MC_TOUCH: u8 = 104;
const MC_MASTER_TOUCH: u8 = 112;
const MC_VPOT_CC: u8 = 16;
const MC_RING_CC: u8 = 48;
const MC_JOG_CC: u8 = 60;
/// LCD sysex header: Mackie Control main unit, write to the LCD. VERIFY on the Nano.
const MC_LCD: [u8; 6] = [0xF0, 0x00, 0x00, 0x66, 0x14, 0x12];
const MC_CELL: usize = 7;

impl Profile {
    /// A profile from its config.
    pub fn new(config: ProfileConfig) -> Self {
        let controls = match &config {
            ProfileConfig::MackieControl { strips, touch, master } => mc_controls(*strips, *touch, *master),
            ProfileConfig::StreamDeck { columns, rows, knobs } => deck::controls(*columns, *rows, *knobs),
            ProfileConfig::Generic { controls } => controls.iter().map(generic_info).collect(),
            ProfileConfig::Hardware { controls } => controls
                .iter()
                .map(|c| ControlInfo {
                    id: c.id.clone(),
                    kind: c.kind,
                    touch: c.touch,
                    feedback: c.feedback,
                    position: c.position.clone(),
                })
                .collect(),
        };
        Self {
            config,
            parser: Parser::new(),
            combiner: Combiner::new(),
            controls,
        }
    }

    /// Every control on the surface.
    pub fn controls(&self) -> &[ControlInfo] {
        &self.controls
    }

    /// Feeds bytes from the surface and returns what happened.
    pub fn decode(&mut self, bytes: &[u8]) -> Vec<InputEvent> {
        let msgs = self.parser.feed(bytes);
        let mut out = Vec::new();
        for m in msgs {
            match &self.config {
                ProfileConfig::MackieControl { strips, .. } => mc_decode(*strips, &m, &mut out),
                // Not MIDI: input arrives as events.
                ProfileConfig::StreamDeck { .. } | ProfileConfig::Hardware { .. } => {}
                ProfileConfig::Generic { controls } => {
                    let wide = match m {
                        MidiMsg::Cc { ch, cc, val } => self.combiner.feed(ch, cc, val),
                        _ => None,
                    };
                    generic_decode(controls, &m, wide, &mut out);
                }
            }
        }
        out
    }

    /// The MIDI for a piece of feedback. Empty if the control cannot show it.
    pub fn encode(&self, f: &Feedback) -> Vec<MidiMsg> {
        match &self.config {
            ProfileConfig::MackieControl { strips, .. } => mc_encode(*strips, f),
            ProfileConfig::StreamDeck { .. } | ProfileConfig::Hardware { .. } => Vec::new(),
            ProfileConfig::Generic { controls } => controls
                .iter()
                .find(|c| c.id == f.control)
                .map(|c| generic_encode(c, &f.out))
                .unwrap_or_default(),
        }
    }

    /// How many channels are shown at once, if the faders and knobs do not say.
    pub fn columns(&self) -> Option<u32> {
        match self.config {
            ProfileConfig::StreamDeck { columns, .. } => Some(columns.into()),
            _ => None,
        }
    }

    /// True if each button has a picture of its own, so it needs a label.
    pub fn labels_buttons(&self) -> bool {
        matches!(self.config, ProfileConfig::StreamDeck { .. })
    }

    /// The button that previews others, when the config has neither layers nor a modifier.
    pub fn default_preview_modifier(&self) -> Option<String> {
        match self.config {
            ProfileConfig::StreamDeck { columns, rows, .. } => deck::preview_modifier(columns, rows),
            _ => None,
        }
    }

    /// Layers to use when the config lists none: an X32-style mixer layout.
    pub fn default_layers(&self) -> Vec<LayerConfig> {
        match &self.config {
            ProfileConfig::MackieControl { strips, .. } => mc_layers(*strips),
            ProfileConfig::StreamDeck { columns, rows, knobs } => deck::layers(*columns, *rows, *knobs),
            ProfileConfig::Hardware { .. } => {
                // The nth fader in physical order shows the nth channel of the bank, so blocks of
                // faders read left to right however they are split into blocks.
                let b = self
                    .controls
                    .iter()
                    .filter(|c| matches!(c.kind, ControlKind::Fader))
                    .map(|c| bind(&c.id, param("ch/${nn}/fader")))
                    .collect();
                vec![LayerConfig {
                    id: "base".into(),
                    name: "Channels".into(),
                    mode: LayerMode::Base,
                    key: None,
                    bank: None,
                    when: None,
                    bindings: b,
                }]
            }
            ProfileConfig::Generic { controls } => {
                // Bind numbered faders to channels.
                // The number at the end of a control's ID is its strip, so `fader3` shows the
                // third channel of the bank.
                let b = controls
                    .iter()
                    .filter(|c| matches!(c.kind, ControlKind::Fader) && c.id.ends_with(|ch: char| ch.is_ascii_digit()))
                    .map(|c| bind(&c.id, param("ch/${nn}/fader")))
                    .collect();
                vec![LayerConfig {
                    id: "base".into(),
                    name: "Channels".into(),
                    mode: LayerMode::Base,
                    key: None,
                    bank: None,
                    when: None,
                    bindings: b,
                }]
            }
        }
    }
}

fn bind(control: &str, action: Action) -> SurfaceBinding {
    SurfaceBinding {
        control: control.into(),
        strip: None,
        when: None,
        action,
    }
}

fn param(t: &str) -> Action {
    Action::Param { target: t.into() }
}

fn mc_layers(strips: u8) -> Vec<LayerConfig> {
    let page = i32::from(strips.max(8));
    vec![
        LayerConfig {
            id: "channels".into(),
            name: "Channels".into(),
            mode: LayerMode::Base,
            key: None,
            bank: None,
            when: None,
            bindings: vec![
                bind("fader*", param("ch/${nn}/fader")),
                bind("mute*", param("ch/${nn}/mute")),
                bind("solo*", param("ch/${nn}/solo")),
                bind("vpot*", param("ch/${nn}/pan")),
                bind(
                    "select*",
                    Action::Speak {
                        target: "ch/${nn}/fader".into(),
                    },
                ),
                bind("rec*", Action::WhereAmI),
                bind("global", Action::WhereAmI),
                bind("master", param("main/st/fader")),
                bind("bank_left", Action::Bank { by: -page }),
                bind("bank_right", Action::Bank { by: page }),
                bind("channel_left", Action::Bank { by: -1 }),
                bind("channel_right", Action::Bank { by: 1 }),
            ],
        },
        LayerConfig {
            id: "buses".into(),
            name: "Buses".into(),
            mode: LayerMode::Latching,
            key: Some("flip".into()),
            bank: Some(BankConfig {
                count: 16,
                noun: "bus".into(),
            }),
            when: None,
            bindings: vec![
                bind("fader*", param("bus/${nn}/fader")),
                bind("mute*", param("bus/${nn}/mute")),
                bind("solo*", param("bus/${nn}/solo")),
                bind("vpot*", param("bus/${nn}/pan")),
                bind(
                    "select*",
                    Action::Speak {
                        target: "bus/${nn}/fader".into(),
                    },
                ),
            ],
        },
    ]
}

fn mc_controls(strips: u8, touch: bool, master: bool) -> Vec<ControlInfo> {
    let mut v = Vec::new();
    let num = |i: u8| {
        if strips == 1 && i == 1 {
            String::new()
        } else {
            format!(" {i}")
        }
    };
    for i in 1..=strips {
        v.push(ControlInfo {
            id: format!("fader{i}"),
            kind: ControlKind::Fader,
            touch,
            feedback: true,
            position: format!("Fader{}", num(i)),
        });
    }
    for i in 1..=8u8 {
        v.push(ControlInfo {
            id: format!("vpot{i}"),
            kind: ControlKind::Encoder,
            touch: false,
            feedback: true,
            position: format!("Knob{}", num(i)),
        });
        for (_, id, name) in MC_ROWS {
            v.push(ControlInfo {
                id: format!("{id}{i}"),
                kind: ControlKind::Button,
                touch: false,
                feedback: true,
                position: format!("{name}{}", num(i)),
            });
        }
    }
    if master {
        v.push(ControlInfo {
            id: "master".into(),
            kind: ControlKind::Fader,
            touch,
            feedback: true,
            position: "Master fader".into(),
        });
    }
    for (_, id, name) in MC_BUTTONS {
        v.push(ControlInfo {
            id: (*id).into(),
            kind: ControlKind::Button,
            touch: false,
            feedback: true,
            position: (*name).into(),
        });
    }
    v.push(ControlInfo {
        id: "jog".into(),
        kind: ControlKind::Jog,
        touch: false,
        feedback: false,
        position: "Jog wheel".into(),
    });
    v
}

fn ev(control: impl Into<String>, input: Input) -> InputEvent {
    InputEvent {
        control: control.into(),
        input,
    }
}

fn mc_note_id(note: u8) -> Option<String> {
    for (base, id, _) in MC_ROWS {
        if (*base..base + 8).contains(&note) {
            return Some(format!("{id}{}", note - base + 1));
        }
    }
    MC_BUTTONS.iter().find(|b| b.0 == note).map(|b| b.1.to_string())
}

fn mc_decode(strips: u8, m: &MidiMsg, out: &mut Vec<InputEvent>) {
    match *m {
        MidiMsg::PitchBend { ch, val } => {
            let id = if ch == 8 {
                "master".to_string()
            } else if ch < strips {
                format!("fader{}", ch + 1)
            } else {
                return;
            };
            out.push(ev(id, Input::Position(f64::from(val) / 16383.0)));
        }
        MidiMsg::NoteOn { note, .. } | MidiMsg::NoteOff { note, .. } => {
            let down = matches!(m, MidiMsg::NoteOn { .. });
            if (MC_TOUCH..MC_MASTER_TOUCH).contains(&note) && note - MC_TOUCH < strips {
                let id = format!("fader{}", note - MC_TOUCH + 1);
                out.push(ev(id, if down { Input::Touch } else { Input::Release }));
            } else if note == MC_MASTER_TOUCH {
                out.push(ev("master", if down { Input::Touch } else { Input::Release }));
            } else if let Some(id) = mc_note_id(note) {
                out.push(ev(id, if down { Input::Press } else { Input::Unpress }));
            }
        }
        MidiMsg::Cc { cc, val, .. } => {
            let steps = Relative::SignMagnitude.decode(val);
            // Knobs and strip buttons are decoded for all 8 strips, whatever the number of
            // faders: the Platform Nano has one fader but sends knobs 1 and 5 to 8.
            if (MC_VPOT_CC..MC_VPOT_CC + 8).contains(&cc) {
                out.push(ev(format!("vpot{}", cc - MC_VPOT_CC + 1), Input::Turn(steps)));
            } else if cc == MC_JOG_CC {
                out.push(ev("jog", Input::Turn(steps)));
            }
        }
        _ => {}
    }
}

fn strip_of(id: &str, prefix: &str) -> Option<u8> {
    id.strip_prefix(prefix)?.parse().ok().filter(|n| (1..=8).contains(n))
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn mc_encode(strips: u8, f: &Feedback) -> Vec<MidiMsg> {
    let id = f.control.as_str();
    match &f.out {
        Out::Position(p) => {
            let val = (p.clamp(0.0, 1.0) * 16383.0).round() as u16;
            if let Some(i) = strip_of(id, "fader").filter(|i| *i <= strips) {
                vec![MidiMsg::PitchBend { ch: i - 1, val }]
            } else if id == "master" {
                vec![MidiMsg::PitchBend { ch: 8, val }]
            } else if let Some(i) = strip_of(id, "vpot") {
                // LED ring, single-dot mode: positions 1 to 11.
                let dot = 1 + (p.clamp(0.0, 1.0) * 10.0).round() as u8;
                vec![MidiMsg::Cc {
                    ch: 0,
                    cc: MC_RING_CC + i - 1,
                    val: dot,
                }]
            } else {
                vec![]
            }
        }
        Out::Led(on) => {
            let note = MC_ROWS
                .iter()
                .find_map(|(base, p, _)| strip_of(id, p).map(|i| base + i - 1))
                .or_else(|| MC_BUTTONS.iter().find(|b| b.1 == id).map(|b| b.0));
            match note {
                Some(note) => vec![MidiMsg::NoteOn {
                    ch: 0,
                    note,
                    vel: if *on { 127 } else { 0 },
                }],
                None => vec![],
            }
        }
        Out::Text(t) => {
            let Some(i) = strip_of(id, "fader") else { return vec![] };
            let mut b = MC_LCD.to_vec();
            b.push(((usize::from(i) - 1) * MC_CELL) as u8);
            b.extend(lcd_cell(t));
            b.push(0xF7);
            vec![MidiMsg::SysEx(b)]
        }
    }
}

/// Seven printable ASCII characters, padded with spaces. Others become spaces.
fn lcd_cell(t: &str) -> Vec<u8> {
    let mut v: Vec<u8> = t
        .chars()
        .map(|c| {
            if c.is_ascii() && !c.is_ascii_control() {
                c as u8
            } else {
                b' '
            }
        })
        .take(MC_CELL - 1)
        .collect();
    v.resize(MC_CELL, b' ');
    v
}

fn generic_info(c: &GenericControl) -> ControlInfo {
    ControlInfo {
        id: c.id.clone(),
        kind: c.kind,
        touch: c.touch_note.is_some(),
        feedback: !matches!(c.kind, ControlKind::Jog | ControlKind::Encoder),
        position: c.position.clone().unwrap_or_else(|| spoken_id(&c.id)),
    }
}

/// "fader3" becomes "Fader 3"; "bank_left" becomes "Bank left".
fn spoken_id(id: &str) -> String {
    let mut s = String::new();
    let mut prev_alpha = false;
    for (i, ch) in id.chars().enumerate() {
        if ch == '_' {
            s.push(' ');
            prev_alpha = false;
            continue;
        }
        if ch.is_ascii_digit() && prev_alpha {
            s.push(' ');
        }
        if i == 0 {
            s.extend(ch.to_uppercase());
        } else {
            s.push(ch);
        }
        prev_alpha = ch.is_alphabetic();
    }
    s
}

fn generic_decode(controls: &[GenericControl], m: &MidiMsg, wide: Option<Wide>, out: &mut Vec<InputEvent>) {
    for c in controls {
        if let Some(t) = c.touch_note {
            match *m {
                MidiMsg::NoteOn { ch, note, .. } if ch + 1 == t.ch && note == t.note => {
                    out.push(ev(&c.id, Input::Touch));
                }
                MidiMsg::NoteOff { ch, note } if ch + 1 == t.ch && note == t.note => {
                    out.push(ev(&c.id, Input::Release));
                }
                _ => {}
            }
        }
        let input = match (c.msg, wide) {
            (MsgPattern::Cc14 { ch, cc }, Some(Wide::Cc14 { ch: c2, cc: n, val }))
                if ch.wrapping_sub(1) == c2 && cc == n =>
            {
                Some(Input::Position(f64::from(val) / 16383.0))
            }
            (MsgPattern::Nrpn { ch, param }, Some(Wide::Nrpn { ch: c2, param: p, val }))
                if ch.wrapping_sub(1) == c2 && param == p =>
            {
                Some(Input::Position(f64::from(val) / 16383.0))
            }
            (pat, _) if pat.matches(m) => generic_input(c, m),
            _ => None,
        };
        if let Some(i) = input {
            if matches!(c.msg, MsgPattern::Program { .. }) {
                out.push(ev(&c.id, Input::Press));
                out.push(ev(&c.id, Input::Unpress));
            } else {
                out.push(ev(&c.id, i));
            }
        }
    }
}

fn generic_input(c: &GenericControl, m: &MidiMsg) -> Option<Input> {
    let button = matches!(c.kind, ControlKind::Button);
    let relative = matches!(c.kind, ControlKind::Encoder | ControlKind::Jog);
    Some(match *m {
        MidiMsg::NoteOn { vel, .. } if !button => Input::Position(f64::from(vel) / 127.0),
        MidiMsg::NoteOn { .. } => Input::Press,
        MidiMsg::NoteOff { .. } if button => Input::Unpress,
        MidiMsg::NoteOff { .. } => return None,
        MidiMsg::Cc { val, .. } if button => {
            if val >= 64 {
                Input::Press
            } else {
                Input::Unpress
            }
        }
        MidiMsg::Cc { val, .. } if relative => Input::Turn(c.relative.unwrap_or_default().decode(val)),
        MidiMsg::Cc { val, .. } => Input::Position(f64::from(val) / 127.0),
        MidiMsg::PitchBend { val, .. } => Input::Position(f64::from(val) / 16383.0),
        MidiMsg::Program { .. } => Input::Press,
        MidiMsg::SysEx(_) => return None,
    })
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn generic_encode(c: &GenericControl, out: &Out) -> Vec<MidiMsg> {
    let p = match out {
        Out::Position(p) => p.clamp(0.0, 1.0),
        Out::Led(on) => {
            if *on {
                1.0
            } else {
                0.0
            }
        }
        Out::Text(_) => return vec![],
    };
    let v7 = (p * 127.0).round() as u8;
    let v14 = (p * 16383.0).round() as u16;
    match c.msg {
        MsgPattern::Cc { ch, cc } => vec![MidiMsg::Cc {
            ch: ch - 1,
            cc,
            val: v7,
        }],
        MsgPattern::Cc14 { ch, cc } => vec![
            MidiMsg::Cc {
                ch: ch - 1,
                cc,
                val: (v14 >> 7) as u8,
            },
            MidiMsg::Cc {
                ch: ch - 1,
                cc: cc + 32,
                val: (v14 & 127) as u8,
            },
        ],
        MsgPattern::Note { ch, note } => vec![MidiMsg::NoteOn {
            ch: ch - 1,
            note,
            vel: v7,
        }],
        MsgPattern::PitchBend { ch } => vec![MidiMsg::PitchBend { ch: ch - 1, val: v14 }],
        MsgPattern::Nrpn { ch, param } => {
            let ch = ch - 1;
            vec![
                MidiMsg::Cc {
                    ch,
                    cc: 99,
                    val: (param >> 7) as u8,
                },
                MidiMsg::Cc {
                    ch,
                    cc: 98,
                    val: (param & 127) as u8,
                },
                MidiMsg::Cc {
                    ch,
                    cc: 6,
                    val: (v14 >> 7) as u8,
                },
                MidiMsg::Cc {
                    ch,
                    cc: 38,
                    val: (v14 & 127) as u8,
                },
            ]
        }
        MsgPattern::Program { .. } => vec![],
    }
}

/// Spoken names of the controls, by ID.
pub fn positions(p: &Profile) -> HashMap<String, String> {
    p.controls()
        .iter()
        .map(|c| (c.id.clone(), c.position.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mackie_faders_touch_buttons_and_encoders() {
        let mut p = Profile::new(ProfileConfig::MackieControl {
            strips: 8,
            touch: true,
            master: true,
        });
        let e = p.decode(&[
            0x90, 104, 127, 0xE2, 0x7F, 0x7F, 0x90, 104, 0, 0x90, 18, 127, 0xB0, 17, 0x41, 0x90, 47, 127,
        ]);
        assert_eq!(
            e,
            vec![
                ev("fader1", Input::Touch),
                ev("fader3", Input::Position(1.0)),
                ev("fader1", Input::Release),
                ev("mute3", Input::Press),
                ev("vpot2", Input::Turn(-1)),
                ev("bank_right", Input::Press),
            ]
        );
        assert_eq!(
            p.encode(&Feedback {
                control: "fader2".into(),
                out: Out::Position(0.5)
            }),
            vec![MidiMsg::PitchBend { ch: 1, val: 8192 }]
        );
        assert_eq!(
            p.encode(&Feedback {
                control: "mute8".into(),
                out: Out::Led(true)
            }),
            vec![MidiMsg::NoteOn {
                ch: 0,
                note: 23,
                vel: 127
            }]
        );
        let lcd = p.encode(&Feedback {
            control: "fader2".into(),
            out: Out::Text("Vocal 1 long".into()),
        });
        assert_eq!(
            lcd,
            vec![MidiMsg::SysEx(vec![
                0xF0, 0, 0, 0x66, 0x14, 0x12, 7, b'V', b'o', b'c', b'a', b'l', b' ', b' ', 0xF7
            ])]
        );
        let names = positions(&p);
        assert_eq!(names["fader3"], "Fader 3");
        assert_eq!(names["bank_left"], "Bank left button");
    }

    #[test]
    fn one_strip_surface_has_unnumbered_names() {
        let mut p = Profile::new(ProfileConfig::MackieControl {
            strips: 1,
            touch: true,
            master: false,
        });
        assert_eq!(positions(&p)["fader1"], "Fader");
        // A second fader's messages are ignored, but every knob is read.
        assert!(p.decode(&[0xE1, 0, 64]).is_empty());
        assert_eq!(p.decode(&[0xB0, 20, 1]), vec![ev("vpot5", Input::Turn(1))]);
    }

    #[test]
    fn generic_controls_decode_and_encode() {
        let controls: Vec<GenericControl> = serde_json_like();
        let mut p = Profile::new(ProfileConfig::Generic { controls });
        let e = p.decode(&[
            0xB0, 7, 64, 0xB0, 39, 0, 0xB0, 20, 127, 0x91, 60, 127, 0x91, 60, 0, 0xB0, 21, 0x7F,
        ]);
        assert_eq!(
            e,
            vec![
                ev("fader1", Input::Position(8192.0 / 16383.0)),
                ev("fader1", Input::Position(8192.0 / 16383.0)),
                ev("knob1", Input::Position(1.0)),
                ev("button1", Input::Press),
                ev("button1", Input::Unpress),
                ev("enc1", Input::Turn(-1)),
            ]
        );
        assert_eq!(positions(&p)["button1"], "Button 1");
        assert_eq!(
            p.encode(&Feedback {
                control: "button1".into(),
                out: Out::Led(true)
            }),
            vec![MidiMsg::NoteOn {
                ch: 1,
                note: 60,
                vel: 127
            }]
        );
    }

    fn serde_json_like() -> Vec<GenericControl> {
        let c = |id: &str, kind, msg| GenericControl {
            id: id.into(),
            kind,
            position: None,
            msg,
            relative: None,
            touch_note: None,
        };
        let mut enc = c("enc1", ControlKind::Encoder, MsgPattern::Cc { ch: 1, cc: 21 });
        enc.relative = Some(Relative::TwosComplement);
        vec![
            c("fader1", ControlKind::Fader, MsgPattern::Cc14 { ch: 1, cc: 7 }),
            c("knob1", ControlKind::Knob, MsgPattern::Cc { ch: 1, cc: 20 }),
            c("button1", ControlKind::Button, MsgPattern::Note { ch: 2, note: 60 }),
            enc,
        ]
    }
}
