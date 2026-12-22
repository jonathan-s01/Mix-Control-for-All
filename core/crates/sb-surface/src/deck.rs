// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The Stream Deck profile: its keys and knobs, and the layers used when the config has none.
//!
//! Keys are `key1`, `key2` and so on, in reading order. A key has no number of its own on the
//! device, so it is spoken by place: "Row 2, key 3".

use crate::config::{Action, BankConfig, ControlKind, LayerConfig, LayerMode, SurfaceBinding};
use crate::profile::ControlInfo;

pub(crate) fn controls(columns: u8, rows: u8, knobs: u8) -> Vec<ControlInfo> {
    let button = |id: String, position: String| ControlInfo {
        id,
        kind: ControlKind::Button,
        touch: false,
        feedback: true,
        position,
    };
    let mut v = Vec::new();
    for r in 0..rows {
        for c in 1..=columns {
            let position = if rows == 1 {
                format!("Key {c}")
            } else {
                format!("Row {}, key {c}", r + 1)
            };
            v.push(button(key(columns, r, c), position));
        }
    }
    for k in 1..=knobs {
        v.push(ControlInfo {
            id: format!("knob{k}"),
            kind: ControlKind::Encoder,
            touch: false,
            feedback: true,
            position: format!("Knob {k}"),
        });
        v.push(ControlInfo {
            feedback: false,
            ..button(format!("knob_press{k}"), format!("Knob press {k}"))
        });
    }
    v
}

/// The ID of a key. Rows count from 0 here and columns from 1.
fn key(columns: u8, row: u8, column: u8) -> String {
    format!("key{}", u32::from(row) * u32::from(columns) + u32::from(column))
}

/// The last key: held to hear another key without using it.
pub(crate) fn preview_modifier(columns: u8, rows: u8) -> Option<String> {
    (rows > 1).then(|| key(columns, rows - 1, columns))
}

/// The bottom row moves around and explains. The rows above it are mute, solo, then speak the
/// level, one column for each channel. Any further rows are free. One-row decks, such as the
/// Pedal, only speak: a foot should not mute a channel until someone has chosen that.
pub(crate) fn layers(columns: u8, rows: u8, knobs: u8) -> Vec<LayerConfig> {
    let strips = |cat: &str| {
        let param = |leaf: &str| Action::Param {
            target: format!("{cat}/${{nn}}/{leaf}"),
        };
        let speak = Action::Speak {
            target: format!("{cat}/${{nn}}/fader"),
        };
        let uses = if rows == 1 {
            vec![speak.clone()]
        } else {
            vec![param("mute"), param("solo"), speak.clone()]
        };
        let free = usize::from(rows.max(2) - 1);
        let mut v = Vec::new();
        for (r, action) in (0u8..).zip(uses.into_iter().take(free)) {
            for c in 1..=columns {
                v.push(SurfaceBinding {
                    control: key(columns, r, c),
                    strip: Some(c.into()),
                    when: None,
                    action: action.clone(),
                });
            }
        }
        if knobs > 0 {
            for (control, action) in [("knob*", param("fader")), ("knob_press*", speak)] {
                v.push(SurfaceBinding {
                    control: control.into(),
                    strip: None,
                    when: None,
                    action,
                });
            }
        }
        v
    };
    let mut base = strips("ch");
    let page = i32::from(columns);
    let moves = [Action::Bank { by: -page }, Action::Bank { by: page }, Action::WhereAmI];
    if rows > 1 {
        // The last key is the preview modifier.
        for (c, action) in (1..columns).zip(moves) {
            base.push(SurfaceBinding {
                control: key(columns, rows - 1, c),
                strip: None,
                when: None,
                action,
            });
        }
    }
    let mut v = vec![LayerConfig {
        id: "channels".into(),
        name: "Channels".into(),
        mode: LayerMode::Base,
        key: None,
        bank: None,
        when: None,
        bindings: base,
    }];
    if rows > 1 && columns >= 5 {
        v.push(LayerConfig {
            id: "buses".into(),
            name: "Buses".into(),
            mode: LayerMode::Latching,
            key: Some(key(columns, rows - 1, 4)),
            bank: Some(BankConfig {
                count: 16,
                noun: "bus".into(),
            }),
            when: None,
            bindings: strips("bus"),
        });
    }
    v
}
