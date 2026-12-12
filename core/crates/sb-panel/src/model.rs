// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The panel model (spec 9.1): panels hold pages, pages hold sections, sections hold
//! controls. Order is reading order.

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

/// A custom panel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Panel {
    /// Slug, unique among panels.
    pub id: String,
    /// Name.
    pub name: String,
    /// Pages in order.
    #[serde(default)]
    pub pages: Vec<Page>,
}

/// A page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    /// ID, unique within the panel.
    pub id: String,
    /// Title.
    pub title: String,
    /// Sections in order. Each is a heading and rotor stop.
    #[serde(default)]
    pub sections: Vec<Section>,
}

/// A section: a heading over a group of controls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Section {
    /// ID, unique within the panel.
    pub id: String,
    /// Heading.
    pub title: String,
    /// Controls in order.
    #[serde(default)]
    pub controls: Vec<Control>,
}

/// What a control is (spec 8.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlKind {
    /// A level or number, adjustable.
    Fader,
    /// A number or pan, adjustable.
    Knob,
    /// An on/off switch.
    Toggle,
    /// Runs a trigger or a macro.
    Button,
    /// Picks one of several options.
    Selector,
    /// Reads a meter on demand.
    Meter,
    /// Static or live text.
    Label,
    /// The device's scenes as buttons.
    SceneList,
    /// A channel strip (spec 8.2); its target is a strip group.
    Strip,
}

/// One step of a macro: set a value, or trigger when there is no value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MacroStep {
    /// Parameter ID.
    pub param: String,
    /// Value to set, in display units. None means trigger.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Json>,
}

/// How a control maps to parameters (spec 8.5).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    /// Parameter or group IDs. Several targets move together (a toggle that mutes several
    /// channels shows "mixed" when they disagree).
    #[serde(default)]
    pub targets: Vec<String>,
    /// Invert a toggle.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub invert: bool,
    /// Lowest value allowed from this control, for example -20 dB for a volunteer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    /// Highest value allowed from this control.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// For a button: the steps it runs, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<MacroStep>,
}

/// Step sizes for one control, overriding the parameter's defaults (spec 8.4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct StepOverride {
    /// Fine step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fine: Option<f64>,
    /// Coarse step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coarse: Option<f64>,
}

/// A control.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Control {
    /// ID, unique within the panel.
    pub id: String,
    /// Label. None means use the parameter's spoken name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Kind.
    pub kind: ControlKind,
    /// Binding.
    #[serde(default)]
    pub binding: Binding,
    /// Step sizes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<StepOverride>,
}

impl Control {
    /// A control with one target.
    pub fn new(id: impl Into<String>, kind: ControlKind, target: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: None,
            kind,
            binding: Binding {
                targets: vec![target.into()],
                ..Default::default()
            },
            step: None,
        }
    }

    /// The label, or the first target when there is none.
    pub fn title(&self) -> String {
        self.label
            .clone()
            .or_else(|| self.binding.targets.first().cloned())
            .unwrap_or_else(|| self.id.clone())
    }
}

impl Panel {
    /// Finds a page.
    pub fn page(&self, id: &str) -> Option<&Page> {
        self.pages.iter().find(|p| p.id == id)
    }

    /// Finds a section and the page holding it.
    pub fn section(&self, id: &str) -> Option<(&Page, &Section)> {
        self.pages
            .iter()
            .find_map(|p| p.sections.iter().find(|s| s.id == id).map(|s| (p, s)))
    }

    /// Finds a control and the section holding it.
    pub fn control(&self, id: &str) -> Option<(&Section, &Control)> {
        self.pages
            .iter()
            .flat_map(|p| &p.sections)
            .find_map(|s| s.controls.iter().find(|c| c.id == id).map(|c| (s, c)))
    }

    /// Every parameter or group a control on this panel targets, including macro steps.
    pub fn targets(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .pages
            .iter()
            .flat_map(|p| &p.sections)
            .flat_map(|s| &s.controls)
            .flat_map(|c| {
                c.binding
                    .targets
                    .iter()
                    .cloned()
                    .chain(c.binding.actions.iter().map(|a| a.param.clone()))
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// True if an ID is used by a page, section or control.
    pub fn id_in_use(&self, id: &str) -> bool {
        self.page(id).is_some() || self.section(id).is_some() || self.control(id).is_some()
    }

    /// A fresh ID from a base, for example "vocal-1", "vocal-1-2".
    pub fn fresh_id(&self, base: &str) -> String {
        let base = slug(base);
        if !self.id_in_use(&base) {
            return base;
        }
        (2..)
            .map(|n| format!("{base}-{n}"))
            .find(|c| !self.id_in_use(c))
            .unwrap()
    }
}

/// Lower-case letters, digits and hyphens, as the config schema's slug.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "item".into() } else { out }
}
