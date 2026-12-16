// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Partial styles, ordered selector rules, and the cascade.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A named size step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NamedSize {
    /// Small.
    Small,
    /// Medium.
    Medium,
    /// Large.
    Large,
    /// Huge.
    Huge,
    /// Fill the space given.
    Fill,
}

/// A size: a name, or exact points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SizeSpec {
    /// A named step.
    Named(NamedSize),
    /// Exact points.
    Points(f64),
}

/// An outline.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Outline {
    /// Colour token or "#RRGGBB".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Width in points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    /// Corner radius in points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
}

/// Text style.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TextStyle {
    /// Size in points, or a step such as "xl".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    /// Weight: regular, medium, semibold, bold, heavy, black.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<String>,
    /// Colour token or "#RRGGBB".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// Style for one named part of a component (thumb, track, scale, mute, and so on).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartStyle {
    /// Colour token or "#RRGGBB".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<SizeSpec>,
}

/// A partial style. Anything left out falls through to the next layer of the cascade.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Style {
    /// Background colour token or "#RRGGBB".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    /// Outline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<Outline>,
    /// Text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<TextStyle>,
    /// Per-part styles.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<String, PartStyle>,
    /// Overall size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<SizeSpec>,
}

fn pick<T: Clone>(base: &Option<T>, patch: &Option<T>) -> Option<T> {
    patch.clone().or_else(|| base.clone())
}

impl Style {
    /// This style with `patch` laid over it. Properties the patch leaves out are kept.
    pub fn merged(&self, patch: &Style) -> Style {
        let outline = match (&self.outline, &patch.outline) {
            (None, None) => None,
            (a, b) => {
                let (a, b) = (a.clone().unwrap_or_default(), b.clone().unwrap_or_default());
                Some(Outline {
                    color: pick(&a.color, &b.color),
                    width: pick(&a.width, &b.width),
                    radius: pick(&a.radius, &b.radius),
                })
            }
        };
        let text = match (&self.text, &patch.text) {
            (None, None) => None,
            (a, b) => {
                let (a, b) = (a.clone().unwrap_or_default(), b.clone().unwrap_or_default());
                Some(TextStyle {
                    size: pick(&a.size, &b.size),
                    weight: pick(&a.weight, &b.weight),
                    color: pick(&a.color, &b.color),
                })
            }
        };
        let mut parts = self.parts.clone();
        for (name, p) in &patch.parts {
            let base = parts.get(name).cloned().unwrap_or_default();
            parts.insert(
                name.clone(),
                PartStyle {
                    color: pick(&base.color, &p.color),
                    size: pick(&base.size, &p.size),
                },
            );
        }
        Style {
            background: pick(&self.background, &patch.background),
            outline,
            text,
            parts,
            size: pick(&self.size, &patch.size),
        }
    }

    /// True when nothing is set.
    pub fn is_empty(&self) -> bool {
        *self == Style::default()
    }
}

/// Which nodes a rule applies to (from the keyboard project's selectors, adapted).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Selector {
    /// Every node.
    All,
    /// Nodes of this kind, such as "fader".
    Kind(String),
    /// Nodes with this tag, such as "mute".
    Tag(String),
    /// The node with this ID.
    Id(String),
    /// Nodes in this row of their parent grid, counting from 1.
    Row(usize),
    /// Nodes in this column of their parent grid, counting from 1.
    Column(usize),
    /// Every other row. `odd: false` starts with the first.
    AlternatingRows {
        /// Odd rows (2, 4, ...) when true.
        odd: bool,
    },
    /// Every other column.
    AlternatingColumns {
        /// Odd columns (2, 4, ...) when true.
        odd: bool,
    },
    /// Like a chessboard. `odd: false` includes the first cell.
    Checkerboard {
        /// Opposite colour of the first cell when true.
        odd: bool,
    },
}

/// What a selector is matched against.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NodeContext {
    /// Node ID.
    pub id: String,
    /// Node kind, snake case.
    pub kind: String,
    /// Tags.
    pub tags: Vec<String>,
    /// Row in the parent grid, from 1, or 0 when not in a grid.
    pub row: usize,
    /// Column in the parent grid, from 1, or 0 when not in a grid.
    pub column: usize,
}

impl Selector {
    /// Whether this selector picks the node.
    pub fn matches(&self, n: &NodeContext) -> bool {
        match self {
            Selector::All => true,
            Selector::Kind(k) => &n.kind == k,
            Selector::Tag(t) => n.tags.iter().any(|x| x == t),
            Selector::Id(i) => &n.id == i,
            Selector::Row(r) => n.row == *r,
            Selector::Column(c) => n.column == *c,
            Selector::AlternatingRows { odd } => n.row > 0 && n.row.is_multiple_of(2) == *odd,
            Selector::AlternatingColumns { odd } => n.column > 0 && n.column.is_multiple_of(2) == *odd,
            Selector::Checkerboard { odd } => n.row > 0 && n.column > 0 && ((n.row + n.column) % 2 == 1) == *odd,
        }
    }
}

/// A selector and the style it applies. Later rules win.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StyleRule {
    /// Which nodes.
    #[serde(rename = "match")]
    pub selector: Selector,
    /// What to apply.
    pub style: Style,
}

/// Adds a change to a rule list. When the newest rule has the same selector it is updated in
/// place, so the newest change always shows and the list does not pile up.
pub fn update_newest_rule(rules: &mut Vec<StyleRule>, selector: Selector, patch: Style) {
    if let Some(last) = rules.last_mut()
        && last.selector == selector
    {
        last.style = last.style.merged(&patch);
        return;
    }
    rules.push(StyleRule { selector, style: patch });
}

/// Resolves the cascade for one node. `layers` run lowest to highest (theme and component
/// defaults, then dashboard, screen, view and container rules); the node's own style and state
/// styles come last.
pub fn resolve_cascade(layers: &[&[StyleRule]], node: &Style, state: &[Style], ctx: &NodeContext) -> Style {
    let mut out = Style::default();
    for rules in layers {
        for r in rules.iter().filter(|r| r.selector.matches(ctx)) {
            out = out.merged(&r.style);
        }
    }
    out = out.merged(node);
    for s in state {
        out = out.merged(s);
    }
    out
}
