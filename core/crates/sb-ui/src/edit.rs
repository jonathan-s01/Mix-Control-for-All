// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! List-based editing of a dashboard (spec/dashboards.md section 12): every change is an
//! operation with a spoken result, and every operation can be undone and redone. The visual
//! canvas, when there is one, only produces these same operations.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::node::{Bind, Dashboard, Node, Rule, Screen, View};
use crate::style::{Selector, SizeSpec, Style, update_newest_rule};

/// Undo steps kept.
pub const HISTORY_KEPT: usize = 200;

/// One edit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "op")]
pub enum Op {
    /// Adds a node inside a container, at a position (end when none).
    AddNode {
        /// Container ID.
        parent: String,
        /// Position among its children.
        #[serde(default)]
        index: Option<usize>,
        /// The node.
        node: Node,
    },
    /// Removes a node and everything in it.
    Remove {
        /// Node ID.
        id: String,
    },
    /// Moves a node to another container or position.
    MoveNode {
        /// Node ID.
        id: String,
        /// New container ID.
        parent: String,
        /// Position among its children (end when none).
        #[serde(default)]
        index: Option<usize>,
    },
    /// Moves a node one place earlier (-1) or later (1) among its siblings.
    Nudge {
        /// Node ID.
        id: String,
        /// -1 or 1.
        by: i32,
    },
    /// Copies a node after itself, with new IDs.
    Duplicate {
        /// Node ID.
        id: String,
    },
    /// Sets or clears the label.
    SetLabel {
        /// Node ID.
        id: String,
        /// New label.
        label: Option<String>,
    },
    /// Sets or clears the binding.
    SetBind {
        /// Node ID.
        id: String,
        /// New binding.
        bind: Option<Bind>,
    },
    /// Sets or clears the visibility condition.
    SetVisible {
        /// Node ID.
        id: String,
        /// Expression.
        expr: Option<String>,
    },
    /// Sets or clears the size.
    SetSize {
        /// Node ID.
        id: String,
        /// Size.
        size: Option<SizeSpec>,
    },
    /// Lays style properties over the node's own style.
    SetStyle {
        /// Node ID.
        id: String,
        /// Properties to set.
        patch: Style,
    },
    /// Replaces the node's own style as a whole, for example to clear one property so it
    /// follows the theme again.
    ReplaceStyle {
        /// Node ID.
        id: String,
        /// The new style.
        style: Style,
    },
    /// Clears the node's own style.
    ClearStyle {
        /// Node ID.
        id: String,
    },
    /// Adds a selector rule to a container (or the view root); the newest rule is updated when
    /// it has the same selector.
    StyleRule {
        /// Container ID.
        id: String,
        /// Which descendants.
        selector: Selector,
        /// Properties to set.
        patch: Style,
    },
    /// Removes one style rule from a container, counting from 1 in the order they apply.
    RemoveStyleRule {
        /// Container ID.
        id: String,
        /// Which rule, counting from 1.
        number: usize,
    },
    /// Sets or clears one kind-specific setting (columns, direction, scale, and so on).
    SetProp {
        /// Node ID.
        id: String,
        /// Setting name.
        key: String,
        /// Value, or none to clear.
        value: Option<Json>,
    },
    /// Sets the tags.
    SetTags {
        /// Node ID.
        id: String,
        /// Tags.
        tags: Vec<String>,
    },
    /// Adds a rule to a node.
    AddRule {
        /// Node ID.
        id: String,
        /// The rule.
        rule: Rule,
    },
    /// Removes a rule by position, from 1.
    RemoveRule {
        /// Node ID.
        id: String,
        /// Position, from 1.
        number: usize,
    },
    /// Adds a screen.
    AddScreen {
        /// The screen.
        screen: Screen,
    },
    /// Removes a screen.
    RemoveScreen {
        /// Screen ID.
        id: String,
    },
    /// Adds a view to a screen.
    AddView {
        /// Screen ID.
        screen: String,
        /// The view.
        view: View,
    },
    /// Removes a view.
    RemoveView {
        /// Screen ID.
        screen: String,
        /// View ID.
        view: String,
    },
    /// Renames a screen or a view (title).
    Rename {
        /// Screen ID.
        screen: String,
        /// View ID, or none to rename the screen.
        view: Option<String>,
        /// New name or title.
        name: String,
    },
    /// Declares a variable.
    AddVariable {
        /// The variable.
        decl: crate::node::VarDecl,
    },
    /// Removes a variable declaration.
    RemoveVariable {
        /// Name.
        name: String,
    },
    /// Changes how far a variable reaches.
    SetVariableScope {
        /// Name.
        name: String,
        /// New scope.
        scope: crate::node::VarScope,
    },
    /// Sets the theme for a screen, or the whole dashboard when no screen is given.
    SetTheme {
        /// Screen ID.
        screen: Option<String>,
        /// Theme ID, or none to inherit.
        theme: Option<String>,
    },
    /// Renames the dashboard itself. The file keeps its name.
    SetName {
        /// The new name.
        name: String,
    },
}

/// An edit that could not be made, as a sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditError(pub String);

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EditError {}

fn fail<T>(m: impl Into<String>) -> Result<T, EditError> {
    Err(EditError(m.into()))
}

/// A dashboard being edited, with undo and redo.
#[derive(Debug, Clone)]
pub struct Editor {
    dash: Dashboard,
    undo: Vec<Dashboard>,
    redo: Vec<Dashboard>,
}

fn find<'a>(d: &'a Dashboard, id: &str) -> Option<&'a Node> {
    fn go<'a>(n: &'a Node, id: &str) -> Option<&'a Node> {
        if n.id == id {
            return Some(n);
        }
        n.children.iter().find_map(|c| go(c, id))
    }
    d.screens.iter().flat_map(|s| &s.views).find_map(|v| go(&v.root, id))
}

fn find_mut<'a>(d: &'a mut Dashboard, id: &str) -> Option<&'a mut Node> {
    fn go<'a>(n: &'a mut Node, id: &str) -> Option<&'a mut Node> {
        if n.id == id {
            return Some(n);
        }
        n.children.iter_mut().find_map(|c| go(c, id))
    }
    d.screens
        .iter_mut()
        .flat_map(|s| s.views.iter_mut())
        .find_map(|v| go(&mut v.root, id))
}

fn all_ids(d: &Dashboard) -> Vec<String> {
    let mut out = vec![];
    for s in &d.screens {
        for v in &s.views {
            v.root.walk("", &mut |_, n| out.push(n.id.clone()));
        }
    }
    out
}

fn name_of(n: &Node) -> String {
    match &n.label {
        Some(l) if !l.is_empty() => format!("{} {}", n.kind.name().replace('_', " "), l),
        _ => format!("{} {}", n.kind.name().replace('_', " "), n.id),
    }
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// A free ID based on a label or kind.
pub fn unique_id(d: &Dashboard, base: &str) -> String {
    let base = if slug(base).is_empty() {
        "node".to_string()
    } else {
        slug(base)
    };
    let used = all_ids(d);
    if !used.contains(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|c| !used.contains(c))
        .expect("endless range")
}

fn reid(d: &Dashboard, n: &mut Node, taken: &mut Vec<String>) {
    let base = slug(&n.id);
    let mut cand = format!("{base}-copy");
    let mut k = 2;
    while all_ids(d).contains(&cand) || taken.contains(&cand) {
        cand = format!("{base}-copy-{k}");
        k += 1;
    }
    taken.push(cand.clone());
    n.id = cand;
    for c in &mut n.children {
        reid(d, c, taken);
    }
}

fn contains(n: &Node, id: &str) -> bool {
    n.id == id || n.children.iter().any(|c| contains(c, id))
}

fn position_word(i: usize, len: usize) -> String {
    format!("position {} of {}", i + 1, len)
}

impl Editor {
    /// Starts editing.
    pub fn new(dash: Dashboard) -> Self {
        Self {
            dash,
            undo: vec![],
            redo: vec![],
        }
    }

    /// The dashboard as it is now.
    pub fn dashboard(&self) -> &Dashboard {
        &self.dash
    }

    /// Whether there is something to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether there is something to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Undoes the last change. Returns what was undone, spoken.
    pub fn undo(&mut self) -> Option<String> {
        let prev = self.undo.pop()?;
        self.redo.push(std::mem::replace(&mut self.dash, prev));
        Some("Undid the last change.".into())
    }

    /// Redoes the last undone change.
    pub fn redo(&mut self) -> Option<String> {
        let next = self.redo.pop()?;
        self.undo.push(std::mem::replace(&mut self.dash, next));
        Some("Redid the change.".into())
    }

    /// Applies an edit. On success returns a sentence to speak; on failure nothing changes.
    pub fn apply(&mut self, op: Op) -> Result<String, EditError> {
        let mut work = self.dash.clone();
        let said = run(&mut work, op)?;
        if work != self.dash {
            self.undo.push(std::mem::replace(&mut self.dash, work));
            if self.undo.len() > HISTORY_KEPT {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        Ok(said)
    }
}

fn container_mut<'a>(d: &'a mut Dashboard, id: &str) -> Result<&'a mut Node, EditError> {
    let Some(n) = find_mut(d, id) else {
        return fail(format!("There is no item with the ID {id}."));
    };
    if !n.kind.is_container() {
        return fail(format!(
            "{} cannot hold other items. Choose a stack, grid, group or another container.",
            name_of(n)
        ));
    }
    Ok(n)
}

fn parent_of<'a>(d: &'a mut Dashboard, id: &str) -> Option<&'a mut Node> {
    fn go<'a>(n: &'a mut Node, id: &str) -> Option<&'a mut Node> {
        if n.children.iter().any(|c| c.id == id) {
            return Some(n);
        }
        n.children.iter_mut().find_map(|c| go(c, id))
    }
    d.screens
        .iter_mut()
        .flat_map(|s| s.views.iter_mut())
        .find_map(|v| go(&mut v.root, id))
}

fn run(d: &mut Dashboard, op: Op) -> Result<String, EditError> {
    match op {
        Op::AddNode {
            parent,
            index,
            mut node,
        } => {
            if all_ids(d).contains(&node.id) || node.id.trim().is_empty() {
                node.id = unique_id(d, node.label.as_deref().unwrap_or(&node.id));
            }
            let said = format!("Added {} to {}.", name_of(&node), parent);
            let p = container_mut(d, &parent)?;
            let at = index.unwrap_or(p.children.len()).min(p.children.len());
            let n = p.children.len() + 1;
            p.children.insert(at, node);
            Ok(format!("{said} It is {}.", position_word(at, n)))
        }
        Op::Remove { id } => {
            if d.screens.iter().flat_map(|s| &s.views).any(|v| v.root.id == id) {
                return fail("This is the top of the view and cannot be removed. Remove the view instead.");
            }
            let Some(n) = find(d, &id) else {
                return fail(format!("There is no item with the ID {id}."));
            };
            let said = format!("Removed {}.", name_of(n));
            let p = parent_of(d, &id).expect("non-root has a parent");
            p.children.retain(|c| c.id != id);
            Ok(said)
        }
        Op::MoveNode { id, parent, index } => {
            let Some(n) = find(d, &id) else {
                return fail(format!("There is no item with the ID {id}."));
            };
            if contains(n, &parent) {
                return fail("An item cannot be moved inside itself.");
            }
            if d.screens.iter().flat_map(|s| &s.views).any(|v| v.root.id == id) {
                return fail("The top of a view cannot be moved.");
            }
            let said = format!("Moved {} to {}.", name_of(n), parent);
            container_mut(d, &parent)?;
            let p = parent_of(d, &id).expect("non-root has a parent");
            let at = p.children.iter().position(|c| c.id == id).expect("is a child");
            let node = p.children.remove(at);
            let target = container_mut(d, &parent)?;
            let to = index.unwrap_or(target.children.len()).min(target.children.len());
            target.children.insert(to, node);
            Ok(said)
        }
        Op::Nudge { id, by } => {
            let Some(n) = find(d, &id) else {
                return fail(format!("There is no item with the ID {id}."));
            };
            let name = name_of(n);
            let Some(p) = parent_of(d, &id) else {
                return fail("The top of a view has no siblings to move among.");
            };
            let len = p.children.len();
            let i = p.children.iter().position(|c| c.id == id).expect("is a child");
            let j = i as i64 + i64::from(by.signum());
            if j < 0 || j >= len as i64 {
                return fail(format!(
                    "{name} is already {} in its group.",
                    if by < 0 { "first" } else { "last" }
                ));
            }
            p.children.swap(i, j as usize);
            Ok(format!("Moved {name} to {}.", position_word(j as usize, len)))
        }
        Op::Duplicate { id } => {
            let Some(n) = find(d, &id) else {
                return fail(format!("There is no item with the ID {id}."));
            };
            let mut copy = n.clone();
            reid(d, &mut copy, &mut vec![]);
            let said = format!("Duplicated {}.", name_of(n));
            let Some(p) = parent_of(d, &id) else {
                return fail("The top of a view cannot be duplicated.");
            };
            let i = p.children.iter().position(|c| c.id == id).expect("is a child");
            p.children.insert(i + 1, copy);
            Ok(said)
        }
        Op::SetLabel { id, label } => with(d, &id, |n| {
            n.label = label.filter(|l| !l.trim().is_empty());
            match &n.label {
                Some(l) => format!("Renamed to {l}."),
                None => "Cleared the label. Controls need a label before the dashboard can be saved.".into(),
            }
        }),
        Op::SetBind { id, bind } => with(d, &id, |n| {
            n.bind = bind;
            match &n.bind {
                Some(b) => format!(
                    "Bound {} to {} target{}.",
                    name_of(n),
                    b.targets.len(),
                    if b.targets.len() == 1 { "" } else { "s" }
                ),
                None => format!("Cleared the binding of {}.", name_of(n)),
            }
        }),
        Op::SetVisible { id, expr } => {
            if let Some(e) = &expr
                && let Err(x) = crate::expr::Expr::parse(e)
            {
                return fail(format!("That condition cannot be read. {x}"));
            }
            with(d, &id, |n| {
                n.visible = expr;
                match &n.visible {
                    Some(e) => format!("{} now shows only when {e}.", name_of(n)),
                    None => format!("{} now always shows.", name_of(n)),
                }
            })
        }
        Op::SetSize { id, size } => with(d, &id, |n| {
            n.size = size;
            format!("Set the size of {}.", name_of(n))
        }),
        Op::SetStyle { id, patch } => with(d, &id, |n| {
            n.style = n.style.merged(&patch);
            format!("Changed the style of {}.", name_of(n))
        }),
        Op::ReplaceStyle { id, style } => with(d, &id, |n| {
            n.style = style;
            format!("Changed the style of {}.", name_of(n))
        }),
        Op::ClearStyle { id } => with(d, &id, |n| {
            n.style = Style::default();
            format!("Cleared the style of {}; it follows the theme again.", name_of(n))
        }),
        Op::StyleRule { id, selector, patch } => {
            let n = container_mut(d, &id)?;
            update_newest_rule(&mut n.styles, selector, patch);
            Ok(format!(
                "Updated style rules for {}. There are now {}.",
                name_of(n),
                n.styles.len()
            ))
        }
        Op::RemoveStyleRule { id, number } => {
            let n = container_mut(d, &id)?;
            if number == 0 || number > n.styles.len() {
                return fail(format!(
                    "{} has {} style rules, so there is no rule {number}.",
                    name_of(n),
                    n.styles.len()
                ));
            }
            n.styles.remove(number - 1);
            Ok(format!(
                "Removed style rule {number} from {}. There are now {}.",
                name_of(n),
                n.styles.len()
            ))
        }
        Op::SetProp { id, key, value } => with(d, &id, |n| {
            match value {
                Some(v) => n.props.insert(key.clone(), v),
                None => n.props.remove(&key),
            };
            format!("Changed {} on {}.", key.replace('_', " "), name_of(n))
        }),
        Op::SetTags { id, tags } => with(d, &id, |n| {
            n.tags = tags;
            format!("Set the tags of {}.", name_of(n))
        }),
        Op::AddRule { id, rule } => {
            if let Err(x) = crate::expr::Expr::parse(&rule.when) {
                return fail(format!("The rule's condition cannot be read. {x}"));
            }
            with(d, &id, |n| {
                n.rules.push(rule);
                format!("Added rule {} to {}.", n.rules.len(), name_of(n))
            })
        }
        Op::RemoveRule { id, number } => {
            let Some(n) = find_mut(d, &id) else {
                return fail(format!("There is no item with the ID {id}."));
            };
            if number == 0 || number > n.rules.len() {
                return fail(format!("There is no rule {number}. This item has {}.", n.rules.len()));
            }
            n.rules.remove(number - 1);
            Ok(format!("Removed rule {number}."))
        }
        Op::AddScreen { screen } => {
            if d.screens.iter().any(|s| s.id == screen.id) {
                return fail(format!("There is already a screen with the ID {}.", screen.id));
            }
            let said = format!("Added screen {}.", screen.name);
            d.screens.push(screen);
            Ok(said)
        }
        Op::RemoveScreen { id } => {
            if d.screens.len() == 1 {
                return fail("A dashboard needs at least one screen.");
            }
            let Some(i) = d.screens.iter().position(|s| s.id == id) else {
                return fail(format!("There is no screen {id}."));
            };
            let s = d.screens.remove(i);
            Ok(format!("Removed screen {}.", s.name))
        }
        Op::AddView { screen, view } => {
            let ids = all_ids(d);
            let mut clash = vec![];
            view.root.walk("", &mut |_, n| {
                if ids.contains(&n.id) {
                    clash.push(n.id.clone());
                }
            });
            if !clash.is_empty() {
                return fail(format!(
                    "These IDs are already used elsewhere: {}. Change them first.",
                    clash.join(", ")
                ));
            }
            let Some(s) = d.screens.iter_mut().find(|s| s.id == screen) else {
                return fail(format!("There is no screen {screen}."));
            };
            if s.views.iter().any(|v| v.id == view.id) {
                return fail(format!("There is already a view with the ID {}.", view.id));
            }
            let said = format!("Added view {} to {}.", view.title, s.name);
            s.views.push(view);
            Ok(said)
        }
        Op::RemoveView { screen, view } => {
            let Some(s) = d.screens.iter_mut().find(|s| s.id == screen) else {
                return fail(format!("There is no screen {screen}."));
            };
            if s.views.len() == 1 {
                return fail("A screen needs at least one view.");
            }
            let Some(i) = s.views.iter().position(|v| v.id == view) else {
                return fail(format!("There is no view {view}."));
            };
            let v = s.views.remove(i);
            Ok(format!("Removed view {}.", v.title))
        }
        Op::Rename { screen, view, name } => {
            if name.trim().is_empty() {
                return fail("A name cannot be empty.");
            }
            let Some(s) = d.screens.iter_mut().find(|s| s.id == screen) else {
                return fail(format!("There is no screen {screen}."));
            };
            match view {
                None => s.name = name.clone(),
                Some(vid) => {
                    let Some(v) = s.views.iter_mut().find(|v| v.id == vid) else {
                        return fail(format!("There is no view {vid}."));
                    };
                    v.title = name.clone();
                }
            }
            Ok(format!("Renamed to {name}."))
        }
        Op::AddVariable { decl } => {
            if d.variables.iter().any(|v| v.name == decl.name) {
                return fail(format!("There is already a variable called {}.", decl.name));
            }
            if decl.name.trim().is_empty() || decl.name.contains(['{', '}', ':', ' ']) {
                return fail(
                    "A variable name cannot be empty or contain spaces, braces or colons. Use letters and dots, such as sel.channel.",
                );
            }
            let said = format!("Added variable {}, {}.", decl.label, scope_words(decl.scope));
            d.variables.push(decl);
            Ok(said)
        }
        Op::RemoveVariable { name } => {
            let Some(i) = d.variables.iter().position(|v| v.name == name) else {
                return fail(format!("There is no variable {name}."));
            };
            d.variables.remove(i);
            Ok(format!("Removed variable {name}."))
        }
        Op::SetVariableScope { name, scope } => {
            let Some(v) = d.variables.iter_mut().find(|v| v.name == name) else {
                return fail(format!("There is no variable {name}."));
            };
            v.scope = scope;
            Ok(format!("{} is now {}.", v.label, scope_words(scope)))
        }
        Op::SetName { name } => {
            let name = name.trim();
            if name.is_empty() {
                return fail("A dashboard needs a name.");
            }
            d.name = name.to_string();
            Ok(format!("The dashboard is now called {name}."))
        }
        Op::SetTheme { screen, theme } => match screen {
            None => {
                d.theme = theme.clone();
                Ok(format!(
                    "The dashboard theme is now {}.",
                    theme.as_deref().unwrap_or("the system default")
                ))
            }
            Some(sid) => {
                let Some(s) = d.screens.iter_mut().find(|s| s.id == sid) else {
                    return fail(format!("There is no screen {sid}."));
                };
                s.theme = theme.clone();
                Ok(format!(
                    "Screen {} now uses {}.",
                    s.name,
                    theme.as_deref().unwrap_or("the dashboard theme")
                ))
            }
        },
    }
}

fn scope_words(s: crate::node::VarScope) -> &'static str {
    match s {
        crate::node::VarScope::Shared => "shared by every screen and surface",
        crate::node::VarScope::Screen => "separate on each screen",
        crate::node::VarScope::Client => "separate on each device",
    }
}

fn with(d: &mut Dashboard, id: &str, f: impl FnOnce(&mut Node) -> String) -> Result<String, EditError> {
    let Some(n) = find_mut(d, id) else {
        return fail(format!("There is no item with the ID {id}."));
    };
    Ok(f(n))
}
