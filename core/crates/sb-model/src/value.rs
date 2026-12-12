// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Typed parameter values (spec section 5.2).

use serde::{Deserialize, Serialize};

/// A parameter value in display units.
///
/// Levels are numbers in dB, with `f64::NEG_INFINITY` meaning off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum Value {
    /// Number in display units (dB, percent, Hz, ms, pan from -100 to 100).
    Number(f64),
    /// Toggle state. For a mute, `true` means muted.
    Bool(bool),
    /// Enum option key (also used for named colours).
    Enum(String),
    /// Text, for example a channel name.
    Text(String),
    /// A trigger has no value.
    Trigger,
}

impl Value {
    /// The number, if this is a number.
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    /// The boolean, if this is a toggle value.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
}
