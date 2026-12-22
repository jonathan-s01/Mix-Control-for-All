// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The dashboard tree: dashboard, screens, views, and nodes (containers and components).

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::style::{SizeSpec, Style, StyleRule};

/// What a node is: a container that arranges children, or a component from the fixed palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    /// Row or column.
    Stack,
    /// Columns and rows.
    Grid,
    /// Wraps to the next line.
    Flow,
    /// Free positions.
    Canvas,
    /// Scrolls.
    Scroll,
    /// Swipeable pages.
    Pager,
    /// Tab bar over one visible child.
    Tabs,
    /// Overlays.
    Layer,
    /// Labelled group, a heading for screen readers.
    Group,
    /// Fader, vertical or horizontal.
    Fader,
    /// Rotary control.
    Knob,
    /// Button.
    Button,
    /// On/off.
    Toggle,
    /// Choice of one.
    Selector,
    /// Live number or text readout.
    Display,
    /// Large state tile.
    Indicator,
    /// Level meter.
    Meter,
    /// Equaliser graph.
    EqGraph,
    /// Compressor or gate curve.
    DynamicsCurve,
    /// Two parameters at once.
    XyPad,
    /// Scenes or cues.
    SceneList,
    /// Compound channel strip.
    Strip,
    /// Static or live text.
    Label,
    /// Picture.
    Image,
    /// Empty cell, ignored by screen readers.
    Spacer,
    /// Divider line, ignored by screen readers.
    Divider,
}

impl NodeKind {
    /// Snake case name, as in files.
    pub fn name(self) -> String {
        serde_json::to_value(self)
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default()
    }

    /// Whether it arranges children.
    pub fn is_container(self) -> bool {
        use NodeKind::*;
        matches!(
            self,
            Stack | Grid | Flow | Canvas | Scroll | Pager | Tabs | Layer | Group
        )
    }

    /// Whether a person operates it, and so it needs a name and a big enough target.
    pub fn is_interactive(self) -> bool {
        use NodeKind::*;
        matches!(
            self,
            Fader | Knob | Button | Toggle | Selector | EqGraph | XyPad | SceneList | Strip
        )
    }

    /// Whether screen readers should reach it at all.
    pub fn is_decorative(self) -> bool {
        matches!(self, NodeKind::Spacer | NodeKind::Divider)
    }

    /// Whether a screen reader needs a spoken name for it.
    pub fn needs_label(self) -> bool {
        !self.is_decorative()
            && (self.is_interactive()
                || matches!(
                    self,
                    NodeKind::Group
                        | NodeKind::Display
                        | NodeKind::Indicator
                        | NodeKind::Meter
                        | NodeKind::Image
                        | NodeKind::DynamicsCurve
                ))
    }
}

/// What a control writes to or reads from.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Bind {
    /// Parameter IDs, or templates such as "x32-main:ch/{sel.channel:02}/mix/fader". Several
    /// targets are set together.
    pub targets: Vec<String>,
    /// Lowest value a person can set (display units).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    /// Highest value a person can set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// Fine and coarse steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fine: Option<f64>,
    /// Coarse step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coarse: Option<f64>,
    /// A local variable to set when the control is used (for example `sel.channel`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sets: Option<String>,
}

/// Repeat a node over a group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Repeat {
    /// Group ID, such as "x32-main:group/inputs", or a list expression.
    pub over: String,
    /// Optional filter expression using `{item.name}`, `{item.tag}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    /// Items per page. None scrolls or lays out all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_page: Option<u32>,
}

/// A rule: when something becomes true, do things.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// Condition expression.
    pub when: String,
    /// Hold time in ms before it fires.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub for_ms: Option<u32>,
    /// Do not fire again within this many ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_ms: Option<u32>,
    /// Actions, such as `{"style": {...}}`, `{"announce": "..."}`, `{"set": {"mode": "show"}}`.
    pub then: Vec<Json>,
}

/// A node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Node {
    /// ID, unique in the dashboard.
    pub id: String,
    /// What it is.
    pub kind: NodeKind,
    /// Spoken and shown name. Required for anything a person uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Tags for selector rules.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Binding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind: Option<Bind>,
    /// Visible only while this expression is true. Hidden nodes leave the accessibility tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<String>,
    /// Repeat over a group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
    /// Size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<SizeSpec>,
    /// Own style.
    #[serde(default, skip_serializing_if = "Style::is_empty")]
    pub style: Style,
    /// Selector rules for descendants.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<StyleRule>,
    /// State rules.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<Rule>,
    /// Kind-specific settings (orientation, columns, bands, and so on).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, Json>,
    /// Children, in reading order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
    /// Free comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Node {
    /// A new node with no content.
    pub fn new(id: &str, kind: NodeKind) -> Self {
        Node {
            id: id.into(),
            kind,
            label: None,
            tags: vec![],
            bind: None,
            visible: None,
            repeat: None,
            size: None,
            style: Style::default(),
            styles: vec![],
            rules: vec![],
            props: BTreeMap::new(),
            children: vec![],
            note: None,
        }
    }

    /// Sets the label.
    pub fn labelled(mut self, label: &str) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Adds a child.
    pub fn with(mut self, child: Node) -> Self {
        self.children.push(child);
        self
    }

    /// Visits this node and all descendants, in reading order, with their path.
    pub fn walk<'a>(&'a self, path: &str, f: &mut dyn FnMut(&str, &'a Node)) {
        let here = if path.is_empty() {
            self.id.clone()
        } else {
            format!("{path} > {}", self.id)
        };
        f(&here, self);
        for c in &self.children {
            c.walk(&here, f);
        }
    }
}

/// A view: one page of a screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct View {
    /// ID.
    pub id: String,
    /// Title, spoken on arrival.
    pub title: String,
    /// The tree.
    pub root: Node,
    /// Selector rules for this view.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<StyleRule>,
}

/// A screen: what one display shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Screen {
    /// ID.
    pub id: String,
    /// Name.
    pub name: String,
    /// Theme for this screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    /// Clients that show it (empty means chosen at launch).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clients: Vec<String>,
    /// Views in order.
    pub views: Vec<View>,
    /// Selector rules for this screen.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<StyleRule>,
}

/// How far a variable reaches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VarScope {
    /// Every screen and surface that uses this dashboard shares one value.
    Shared,
    /// Each screen keeps its own value.
    #[default]
    Screen,
    /// Each client device keeps its own value, across screens.
    Client,
}

/// A local variable the dashboard uses (selection, mode, page, anything).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VarDecl {
    /// Name used in expressions, such as `sel.channel`.
    pub name: String,
    /// Spoken name, for the editor.
    pub label: String,
    /// How far it reaches.
    #[serde(default)]
    pub scope: VarScope,
    /// Starting value.
    pub default: Json,
}

/// A dashboard file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dashboard {
    /// Format version.
    pub version: u32,
    /// ID.
    pub id: String,
    /// Name.
    pub name: String,
    /// Default theme.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    /// Extra themes defined in this file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub themes: Vec<crate::theme::Theme>,
    /// Selector rules for everything.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<StyleRule>,
    /// Variables the dashboard uses, and how far each reaches.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<VarDecl>,
    /// Screens.
    pub screens: Vec<Screen>,
    /// Free comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Dashboard {
    /// The targets of the first node with this ID that has a binding, with `{variables}` filled
    /// in from `env`. A surface mapped to a component follows whatever it is bound to now.
    pub fn component_targets(&self, id: &str, env: &dyn crate::expr::Env) -> Option<Vec<String>> {
        let mut found = None;
        for s in &self.screens {
            for v in &s.views {
                v.root.walk("", &mut |_, n| {
                    if found.is_none()
                        && n.id == id
                        && let Some(b) = &n.bind
                    {
                        found = Some(b.targets.clone());
                    }
                });
            }
        }
        found?.iter().map(|t| crate::expr::interpolate(t, env).ok()).collect()
    }

    /// A dashboard with nothing in it, for ID generation and tests.
    pub fn empty() -> Self {
        Dashboard {
            version: 1,
            id: "empty".into(),
            name: "Empty".into(),
            theme: None,
            themes: vec![],
            styles: vec![],
            variables: vec![],
            screens: vec![],
            note: None,
        }
    }
}
