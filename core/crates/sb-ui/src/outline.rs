// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! What every editor needs besides the edit operations: the spoken outline, the palette of
//! things to add, and new views and screens with free IDs. The apps and the server's web
//! editor share it, so they say the same words.

use serde::Serialize;

use crate::node::{Dashboard, Node, NodeKind, Screen, View};
use crate::style::{SizeSpec, Style};

/// One row of the outline: a screen, a view or a node, with a sentence a screen reader can read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutlineRow {
    /// "screen", "view" or "node".
    pub row: String,
    /// Screen ID.
    pub screen: String,
    /// View ID, empty for a screen row.
    pub view: String,
    /// Node ID, empty for screen and view rows.
    pub id: String,
    /// Nesting depth, from 0.
    pub depth: u32,
    /// Node kind in snake case, empty for screen and view rows.
    pub kind: String,
    /// Whether it can hold other items.
    pub container: bool,
    /// The spoken row, for example "Fader Vocal, large, bound to 1 target, position 2 of 8".
    pub spoken: String,
}

/// What can be added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KindInfo {
    /// Snake case name, as in files.
    pub kind: String,
    /// Name to show and speak.
    pub name: String,
    /// One sentence about it.
    pub about: String,
    /// Whether it holds other items.
    pub container: bool,
    /// Whether people operate it, so it needs a label and a binding.
    pub interactive: bool,
}

/// One sentence about a kind of item.
pub fn about(k: NodeKind) -> &'static str {
    use NodeKind::*;
    match k {
        Stack => "Lays items out in a row or a column.",
        Grid => "Lays items out in columns and rows.",
        Flow => "Lays items out in a line that wraps.",
        Canvas => "Places items at exact positions.",
        Scroll => "Scrolls its items.",
        Pager => "Swipeable pages.",
        Tabs => "A tab bar over one visible page.",
        Layer => "Stacks items on top of each other, such as a popup.",
        Group => "A labelled group. Screen readers treat it as a heading.",
        Fader => "A slider for a level or a number, vertical or sideways.",
        Knob => "A rotary control for a number.",
        Button => "Runs an action once.",
        Toggle => "An on and off switch.",
        Selector => "Chooses one of several options.",
        Display => "A live number or text readout.",
        Indicator => "A large tile showing a colour, number or word for a state.",
        Meter => "A level meter.",
        EqGraph => "An equaliser graph with its bands.",
        DynamicsCurve => "A compressor or gate curve.",
        XyPad => "Sets two values at once.",
        SceneList => "Recalls scenes or cues.",
        Strip => "A whole channel strip: name, mute, solo, fader and meter.",
        Label => "Fixed or live text.",
        Image => "A picture.",
        Spacer => "An empty cell.",
        Divider => "A dividing line.",
    }
}

/// Every kind of item, in palette order.
pub const ALL_KINDS: [NodeKind; 26] = {
    use NodeKind::*;
    [
        Stack,
        Grid,
        Flow,
        Canvas,
        Scroll,
        Pager,
        Tabs,
        Layer,
        Group,
        Fader,
        Knob,
        Button,
        Toggle,
        Selector,
        Display,
        Indicator,
        Meter,
        EqGraph,
        DynamicsCurve,
        XyPad,
        SceneList,
        Strip,
        Label,
        Image,
        Spacer,
        Divider,
    ]
};

/// The palette of things that can be added, in the order to list them.
pub fn kinds() -> Vec<KindInfo> {
    ALL_KINDS
        .iter()
        .map(|k| KindInfo {
            kind: k.name(),
            name: k.name().replace('_', " "),
            about: about(*k).into(),
            container: k.is_container(),
            interactive: k.is_interactive(),
        })
        .collect()
}

/// A new item of this kind, or None for a kind that does not exist.
pub fn new_node(kind: &str, label: &str) -> Option<Node> {
    let k: NodeKind = serde_json::from_value(serde_json::Value::String(kind.to_string())).ok()?;
    let mut n = Node::new(&crate::unique_id(&Dashboard::empty(), label), k);
    if !label.trim().is_empty() {
        n.label = Some(label.to_string());
    }
    Some(n)
}

/// A new view with this title and an empty column to put items in. Its IDs are free in `d`.
pub fn new_view(d: &Dashboard, title: &str) -> View {
    let views: Vec<&str> = d
        .screens
        .iter()
        .flat_map(|s| s.views.iter().map(|v| v.id.as_str()))
        .collect();
    let base = crate::unique_id(d, title);
    let mut id = base.clone();
    let mut k = 2;
    while views.contains(&id.as_str()) {
        id = format!("{base}-{k}");
        k += 1;
    }
    let mut root = Node::new(&crate::unique_id(d, &format!("{title} items")), NodeKind::Stack);
    root.props.insert("direction".into(), serde_json::json!("column"));
    View {
        id,
        title: title.to_string(),
        root,
        styles: vec![],
    }
}

/// A new screen with this name and one view. Its IDs are free in `d`.
pub fn new_screen(d: &Dashboard, name: &str) -> Screen {
    let view = new_view(d, "Main");
    let base = crate::unique_id(&Dashboard::empty(), name);
    let mut id = base.clone();
    let mut k = 2;
    while d.screens.iter().any(|s| s.id == id) {
        id = format!("{base}-{k}");
        k += 1;
    }
    Screen {
        id,
        name: name.to_string(),
        theme: None,
        clients: vec![],
        views: vec![view],
        styles: vec![],
    }
}

/// The outline, in reading order: each screen, its views, and every item inside.
pub fn outline(d: &Dashboard) -> Vec<OutlineRow> {
    let mut rows = vec![];
    for s in &d.screens {
        rows.push(OutlineRow {
            row: "screen".into(),
            screen: s.id.clone(),
            view: String::new(),
            id: String::new(),
            depth: 0,
            kind: String::new(),
            container: true,
            spoken: format!(
                "Screen {}, {} view{}",
                s.name,
                s.views.len(),
                if s.views.len() == 1 { "" } else { "s" }
            ),
        });
        for v in &s.views {
            rows.push(OutlineRow {
                row: "view".into(),
                screen: s.id.clone(),
                view: v.id.clone(),
                id: String::new(),
                depth: 1,
                kind: String::new(),
                container: true,
                spoken: format!("View {}", v.title),
            });
            walk(&v.root, 2, 1, 1, &s.id, &v.id, &mut rows);
        }
    }
    rows
}

fn walk(n: &Node, depth: u32, pos: usize, of: usize, screen: &str, view: &str, rows: &mut Vec<OutlineRow>) {
    let kind = n.kind.name().replace('_', " ");
    let mut parts = vec![match &n.label {
        Some(l) if !l.is_empty() => format!("{kind} {l}"),
        _ => format!("{kind}, no label"),
    }];
    match &n.size {
        Some(SizeSpec::Named(s)) => parts.push(format!("{s:?}").to_lowercase()),
        Some(SizeSpec::Points(p)) => parts.push(format!("{p} points")),
        None => {}
    }
    if n.style != Style::default() {
        parts.push("own style".into());
    }
    if n.repeat.is_some() {
        parts.push("repeats over a group".into());
    }
    if let Some(b) = &n.bind {
        parts.push(format!(
            "bound to {} target{}",
            b.targets.len(),
            if b.targets.len() == 1 { "" } else { "s" }
        ));
    } else if n.kind.is_interactive() {
        parts.push("not bound".into());
    }
    if n.visible.is_some() {
        parts.push("shows on a condition".into());
    }
    if n.kind.is_container() {
        parts.push(format!(
            "{} item{} inside",
            n.children.len(),
            if n.children.len() == 1 { "" } else { "s" }
        ));
    }
    parts.push(format!("position {pos} of {of}"));
    rows.push(OutlineRow {
        row: "node".into(),
        screen: screen.into(),
        view: view.into(),
        id: n.id.clone(),
        depth,
        kind: n.kind.name(),
        container: n.kind.is_container(),
        spoken: parts.join(", "),
    });
    let len = n.children.len();
    for (i, c) in n.children.iter().enumerate() {
        walk(c, depth + 1, i + 1, len, screen, view, rows);
    }
}
