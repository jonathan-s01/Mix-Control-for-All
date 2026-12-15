// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Parameter definitions (spec section 5.2).

use serde::{Deserialize, Serialize};

/// What kind of parameter this is. Drives control choice, stepping and speech.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamKind {
    /// A level in dB, possibly with an "off" position below the range.
    Level,
    /// A plain number with a unit.
    Number,
    /// Two states with semantic labels.
    Toggle,
    /// One of a fixed list of options.
    Enum,
    /// Free text.
    Text,
    /// An action with no value.
    Trigger,
    /// A named colour from a palette (options hold the palette).
    Color,
    /// A read-only meter.
    Meter,
}

/// Display unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    /// Decibels.
    Db,
    /// Percent.
    Percent,
    /// Hertz.
    Hz,
    /// Milliseconds.
    Ms,
    /// Pan from -100 (left) to 100 (right).
    Pan,
    /// No unit.
    None,
}

/// Inclusive numeric range in display units.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Range {
    /// Lowest value.
    pub min: f64,
    /// Highest value.
    pub max: f64,
}

/// Default step sizes in display units.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Steps {
    /// Fine step.
    pub fine: f64,
    /// Coarse step.
    pub coarse: f64,
}

/// An enum option: key and spoken label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnumOption {
    /// Stable key.
    pub key: String,
    /// Spoken label.
    pub label: String,
}

/// Semantic toggle labels, so a mute speaks "muted" rather than "on".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToggleLabels {
    /// Spoken when the value is true.
    pub on: String,
    /// Spoken when the value is false.
    pub off: String,
}

/// Safety mode (spec section 12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Danger {
    /// No protection.
    #[default]
    None,
    /// Needs a second activation or a confirmation dialog.
    Confirm,
    /// Blocked while performance lock is on.
    Lockable,
}

/// A parameter definition. The device part of the ID is added by the registry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamDef {
    /// Driver path, for example `ch/01/fader`.
    pub path: String,
    /// Kind.
    pub kind: ParamKind,
    /// Short spoken name, for example "Vocal 1 fader".
    pub name: String,
    /// Path of the containing group, for example `ch/01`.
    pub group: String,
    /// Display unit.
    pub unit: Unit,
    /// Range for level and number kinds.
    pub range: Option<Range>,
    /// Default step sizes.
    pub steps: Option<Steps>,
    /// Options for enum and colour kinds.
    pub options: Vec<EnumOption>,
    /// Semantic labels for toggles.
    pub toggle_labels: Option<ToggleLabels>,
    /// True if users cannot change it.
    pub readonly: bool,
    /// Safety mode.
    pub dangerous: Danger,
    /// For levels: true if there is an "off" (negative infinity) position below the range.
    pub has_off: bool,
    /// For levels with an off position: where stepping up from off lands.
    pub off_step_up: Option<f64>,
    /// For numbers: true if the scale is logarithmic (frequencies, times). Steps then mean
    /// octave fractions, and control positions follow a log curve.
    #[serde(default)]
    pub log: bool,
    /// For text: maximum length in characters, if the device limits it.
    pub max_len: Option<usize>,
    /// Optional longer hint, spoken on request.
    pub description: Option<String>,
    /// Tags such as `mute`, `fader`, `send`, `main`.
    pub tags: Vec<String>,
}

impl ParamDef {
    /// A definition with sensible empty defaults for the given kind.
    pub fn new(path: impl Into<String>, kind: ParamKind, name: impl Into<String>) -> Self {
        let path = path.into();
        let group = path.rsplit_once('/').map(|(g, _)| g.to_string()).unwrap_or_default();
        Self {
            path,
            kind,
            name: name.into(),
            group,
            unit: Unit::None,
            range: None,
            steps: None,
            options: Vec::new(),
            toggle_labels: None,
            readonly: matches!(kind, ParamKind::Meter),
            dangerous: Danger::None,
            has_off: false,
            off_step_up: None,
            log: false,
            max_len: None,
            description: None,
            tags: Vec::new(),
        }
    }

    /// Spoken label for an enum key, falling back to the key itself.
    pub fn option_label<'a>(&'a self, key: &'a str) -> &'a str {
        self.options
            .iter()
            .find(|o| o.key == key)
            .map(|o| o.label.as_str())
            .unwrap_or(key)
    }
}
