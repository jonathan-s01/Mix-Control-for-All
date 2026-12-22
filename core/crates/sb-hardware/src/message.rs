// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Messages in each direction (spec 11). Tagged by "t"; unknown tags decode as `Unknown`.

use sb_surface::{Feedback, Input, InputEvent, Out};
use serde::{Deserialize, Serialize};

use crate::descriptor::Descriptor;

/// An input on the wire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum WireInput {
    /// Finger on.
    Touch,
    /// Finger off.
    Release,
    /// Absolute position, 0.0 to 1.0.
    Position {
        /// The position.
        v: f64,
    },
    /// Relative turn in steps.
    Turn {
        /// Steps, negative for anticlockwise.
        v: i32,
    },
    /// Button down.
    Press,
    /// Button up.
    Unpress,
}

/// Feedback on the wire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum WireOut {
    /// Motor or ring position.
    Position {
        /// The position.
        v: f64,
    },
    /// Button light.
    Led {
        /// On or off.
        on: bool,
    },
    /// Display text.
    Text {
        /// The text.
        s: String,
    },
}

/// Device to host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Device {
    /// First message after connect.
    Hello {
        /// What the device is.
        descriptor: Descriptor,
        /// The token it was given when it paired, if it has one. Without a valid token the
        /// server asks it to pair first.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<String>,
    },
    /// The pairing code a person read from the server, in answer to `PairRequired`.
    Pair {
        /// The code.
        code: String,
    },
    /// A control was used.
    Event {
        /// Global control ID.
        control: String,
        /// What happened.
        input: WireInput,
    },
    /// "I am alive" from a block, by serial.
    Alive {
        /// Block serial.
        serial: String,
    },
    /// A type this version does not know.
    #[serde(other)]
    Unknown,
}

/// Host to device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Host {
    /// The device must pair: show the person a prompt to read the code from the server and
    /// type it on the device, then send `Pair`.
    PairRequired {
        /// A sentence to show or speak.
        text: String,
    },
    /// Pairing worked. Keep this token and send it in every later `Hello`.
    Paired {
        /// The token. Treat it like a password.
        token: String,
    },
    /// The server will not talk to this device, and why.
    Refused {
        /// A sentence to show or speak.
        message: String,
    },
    /// Update a control.
    Feedback {
        /// Global control ID.
        control: String,
        /// What to show.
        out: WireOut,
    },
    /// Flash a block's light so a person can find it, by serial.
    Identify {
        /// Block serial.
        serial: String,
    },
    /// A short vibration, if the control supports it.
    Haptic {
        /// Global control ID.
        control: String,
    },
    /// A type this version does not know.
    #[serde(other)]
    Unknown,
}

impl From<WireInput> for Input {
    fn from(w: WireInput) -> Self {
        match w {
            WireInput::Touch => Self::Touch,
            WireInput::Release => Self::Release,
            WireInput::Position { v } => Self::Position(v.clamp(0.0, 1.0)),
            WireInput::Turn { v } => Self::Turn(v),
            WireInput::Press => Self::Press,
            WireInput::Unpress => Self::Unpress,
        }
    }
}

impl Device {
    /// The surface event for an `Event` message.
    pub fn to_event(&self) -> Option<InputEvent> {
        match self {
            Self::Event { control, input } => Some(InputEvent {
                control: control.clone(),
                input: input.clone().into(),
            }),
            _ => None,
        }
    }
}

impl Host {
    /// The wire message for surface feedback.
    pub fn from_feedback(f: &Feedback) -> Self {
        let out = match &f.out {
            Out::Position(v) => WireOut::Position { v: *v },
            Out::Led(on) => WireOut::Led { on: *on },
            Out::Text(s) => WireOut::Text { s: s.clone() },
        };
        Self::Feedback {
            control: f.control.clone(),
            out,
        }
    }
}
