// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The dashboard editor for the apps (spec/dashboards.md section 12). Everything is a list and
//! every change is an operation with a spoken result, so the editor works fully with a screen
//! reader. Apps own the files; the core owns what is in them.

use std::sync::Mutex;

use sb_ui::{Dashboard, Editor, Op, ThemeSet};

use crate::{SwitchboardError, fail};

/// One row of the outline: a screen, a view or a node, with a sentence a screen reader can read.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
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
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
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

/// The palette of things that can be added, in the order to list them.
#[uniffi::export]
pub fn dashboard_kinds() -> Vec<KindInfo> {
    sb_ui::kinds()
        .into_iter()
        .map(|k| KindInfo {
            kind: k.kind,
            name: k.name,
            about: k.about,
            container: k.container,
            interactive: k.interactive,
        })
        .collect()
}

/// A new item of this kind as JSON, ready to give to an add operation.
#[uniffi::export]
pub fn dashboard_new_node(kind: String, label: String) -> Result<String, SwitchboardError> {
    let n = sb_ui::new_node(&kind, &label).ok_or_else(|| fail(format!("There is no kind of item called {kind}.")))?;
    serde_json::to_string(&n).map_err(|e| fail(e.to_string()))
}

/// A sentence about how readable a text colour is on a background, for example "Contrast 7.2
/// to 1, easy to read". Colours are theme tokens (resolved in `theme`) or "#RRGGBB".
#[uniffi::export]
pub fn color_contrast(foreground: String, background: String, theme: String) -> String {
    let set = ThemeSet::builtin();
    match (set.color(&theme, &foreground), set.color(&theme, &background)) {
        (Some(f), Some(b)) => sb_ui::contrast_words(f.contrast(b)),
        (None, _) => format!("The colour {foreground} is not known, so contrast cannot be measured."),
        (_, None) => format!("The colour {background} is not known, so contrast cannot be measured."),
    }
}

/// A copy of a dashboard file with a new name, and an ID made from it, ready to save as the
/// person's own. Pretty printed.
#[uniffi::export]
pub fn dashboard_renamed(json: String, name: String) -> Result<String, SwitchboardError> {
    let mut d: Dashboard =
        serde_json::from_str(&json).map_err(|e| fail(format!("The dashboard file could not be read: {e}.")))?;
    let name = name.trim();
    if name.is_empty() {
        return Err(fail("A layout needs a name."));
    }
    d.name = name.to_string();
    d.id = sb_ui::unique_id(&Dashboard::empty(), name);
    serde_json::to_string_pretty(&d).map_err(|e| fail(e.to_string()))
}

/// An editing session over one dashboard.
#[derive(uniffi::Object)]
pub struct DashboardEditor {
    inner: Mutex<Editor>,
}

#[uniffi::export]
impl DashboardEditor {
    /// Starts editing a dashboard file's JSON.
    #[uniffi::constructor]
    pub fn open(json: String) -> Result<std::sync::Arc<Self>, SwitchboardError> {
        let d: Dashboard =
            serde_json::from_str(&json).map_err(|e| fail(format!("The dashboard file could not be read: {e}.")))?;
        Ok(std::sync::Arc::new(Self {
            inner: Mutex::new(Editor::new(d)),
        }))
    }

    /// Applies one operation, given as JSON such as {"op":"set_label","id":"gain","label":"Preamp"}.
    /// Returns a sentence to speak. On failure nothing changes.
    pub fn apply(&self, op_json: String) -> Result<String, SwitchboardError> {
        let op: Op =
            serde_json::from_str(&op_json).map_err(|e| fail(format!("That change could not be understood: {e}.")))?;
        self.inner.lock().expect("editor lock").apply(op).map_err(|e| fail(e.0))
    }

    /// Undoes the last change. None when there is nothing to undo.
    pub fn undo(&self) -> Option<String> {
        self.inner.lock().expect("editor lock").undo()
    }

    /// Redoes the last undone change.
    pub fn redo(&self) -> Option<String> {
        self.inner.lock().expect("editor lock").redo()
    }

    /// A new view with this title and an empty column to put items in, as JSON for add_view.
    /// Its IDs are free in this dashboard.
    pub fn new_view(&self, title: String) -> String {
        let g = self.inner.lock().expect("editor lock");
        serde_json::to_string(&sb_ui::new_view(g.dashboard(), &title)).expect("view to JSON")
    }

    /// A new screen with this name and one view, as JSON for add_screen.
    pub fn new_screen(&self, name: String) -> String {
        let g = self.inner.lock().expect("editor lock");
        serde_json::to_string(&sb_ui::new_screen(g.dashboard(), &name)).expect("screen to JSON")
    }

    /// The dashboard's name.
    pub fn name(&self) -> String {
        self.inner.lock().expect("editor lock").dashboard().name.clone()
    }

    /// Whether there is something to undo.
    pub fn can_undo(&self) -> bool {
        self.inner.lock().expect("editor lock").can_undo()
    }

    /// Whether there is something to redo.
    pub fn can_redo(&self) -> bool {
        self.inner.lock().expect("editor lock").can_redo()
    }

    /// The dashboard file as JSON, pretty printed, ready to save.
    pub fn to_json(&self) -> Result<String, SwitchboardError> {
        serde_json::to_string_pretty(self.inner.lock().expect("editor lock").dashboard())
            .map_err(|e| fail(e.to_string()))
    }

    /// One item as JSON, for a details screen.
    pub fn node_json(&self, id: String) -> Option<String> {
        let g = self.inner.lock().expect("editor lock");
        let mut found = None;
        for s in &g.dashboard().screens {
            for v in &s.views {
                v.root.walk("", &mut |_, n| {
                    if n.id == id {
                        found = serde_json::to_string_pretty(n).ok();
                    }
                });
            }
        }
        found
    }

    /// Problems that stop saving (errors) or are worth fixing (warnings), as sentences.
    pub fn check(&self) -> Vec<String> {
        let g = self.inner.lock().expect("editor lock");
        sb_ui::check(g.dashboard(), &ThemeSet::builtin())
            .iter()
            .map(|i| i.speak())
            .collect()
    }

    /// Whether the dashboard has any errors. Warnings do not block saving.
    pub fn has_errors(&self) -> bool {
        let g = self.inner.lock().expect("editor lock");
        sb_ui::check(g.dashboard(), &ThemeSet::builtin())
            .iter()
            .any(|i| i.severity == sb_ui::Severity::Error)
    }

    /// The outline, in reading order: each screen, its views, and every item inside.
    pub fn outline(&self) -> Vec<OutlineRow> {
        let g = self.inner.lock().expect("editor lock");
        sb_ui::outline(g.dashboard())
            .into_iter()
            .map(|r| OutlineRow {
                row: r.row,
                screen: r.screen,
                view: r.view,
                id: r.id,
                depth: r.depth,
                kind: r.kind,
                container: r.container,
                spoken: r.spoken,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> std::sync::Arc<DashboardEditor> {
        let json = crate::dashboard::builtin_dashboard("traditional-faders".into(), "x32-main".into()).unwrap();
        DashboardEditor::open(json).unwrap()
    }

    #[test]
    fn outline_is_spoken_and_ordered() {
        let e = editor();
        let rows = e.outline();
        assert_eq!(rows[0].row, "screen");
        assert_eq!(rows[1].spoken, "View Mix");
        let gain = rows.iter().find(|r| r.id == "gain").unwrap();
        assert!(
            gain.spoken
                .starts_with("knob Gain, large, bound to 1 target, position 2 of 9"),
            "{}",
            gain.spoken
        );
        let panel = rows.iter().position(|r| r.id == "panel").unwrap();
        let bank = rows.iter().position(|r| r.id == "bank").unwrap();
        assert!(panel < bank);
    }

    #[test]
    fn apply_undo_and_save_round_trip() {
        let e = editor();
        let node = dashboard_new_node("button".into(), "Panic mute".into()).unwrap();
        let op = format!(r#"{{"op":"add_node","parent":"panel","node":{node}}}"#);
        let said = e.apply(op).unwrap();
        assert!(said.contains("Added button Panic mute"), "{said}");
        assert!(e.can_undo());
        let saved = e.to_json().unwrap();
        assert!(e.node_json("panic-mute".into()).is_some());
        let again = DashboardEditor::open(saved).unwrap();
        assert!(again.outline().iter().any(|r| r.id == "panic-mute"));
        assert!(e.undo().is_some());
        assert!(e.node_json("panic-mute".into()).is_none());
        assert!(e.redo().is_some());
        assert!(e.apply("{\"op\":\"nope\"}".into()).is_err());
        assert!(e.apply(r#"{"op":"remove","id":"missing"}"#.into()).is_err());
        assert!(!e.has_errors());
    }

    #[test]
    fn contrast_and_copies() {
        assert!(color_contrast("text".into(), "surface".into(), "high-contrast-dark".into()).contains("easy to read"));
        assert!(color_contrast("#777777".into(), "#888888".into(), "system-dark".into()).contains("very hard"));
        assert!(color_contrast("nope".into(), "surface".into(), "system-dark".into()).contains("not known"));
        let json = crate::dashboard::builtin_dashboard("traditional-faders".into(), "x32-main".into()).unwrap();
        let copy = dashboard_renamed(json.clone(), "My FOH mix".into()).unwrap();
        assert!(copy.contains("\"id\": \"my-foh-mix\""), "{copy}");
        assert!(dashboard_renamed(json, " ".into()).is_err());
    }

    #[test]
    fn new_screens_and_views_add_cleanly_and_style_can_be_replaced() {
        let e = editor();
        let v = e.new_view("Scenes".into());
        let said = e
            .apply(format!(r#"{{"op":"add_view","screen":"main","view":{v}}}"#))
            .unwrap();
        assert!(said.contains("Scenes"), "{said}");
        let v2 = e.new_view("Scenes".into());
        assert!(
            e.apply(format!(r#"{{"op":"add_view","screen":"main","view":{v2}}}"#))
                .is_ok()
        );
        let s = e.new_screen("Wall".into());
        assert!(e.apply(format!(r#"{{"op":"add_screen","screen":{s}}}"#)).is_ok());
        assert_eq!(e.outline().iter().filter(|r| r.row == "screen").count(), 2);
        e.apply(
            r##"{"op":"set_style","id":"gain","patch":{"background":"accent","text":{"color":"#FFFFFF"}}}"##.into(),
        )
        .unwrap();
        e.apply(r#"{"op":"replace_style","id":"gain","style":{"background":"accent"}}"#.into())
            .unwrap();
        let n = e.node_json("gain".into()).unwrap();
        assert!(n.contains("accent") && !n.contains("#FFFFFF"), "{n}");
        let gain = e.outline().into_iter().find(|r| r.id == "gain").unwrap();
        assert!(gain.spoken.contains("large, own style"), "{}", gain.spoken);
        e.apply(r#"{"op":"set_size","id":"gain","size":120}"#.into()).unwrap();
        let gain = e.outline().into_iter().find(|r| r.id == "gain").unwrap();
        assert!(gain.spoken.contains("120 points"), "{}", gain.spoken);
        assert!(!e.has_errors(), "{:?}", e.check());
        assert_eq!(e.name(), "Traditional faders");
    }

    #[test]
    fn kinds_cover_every_node_kind() {
        let kinds = dashboard_kinds();
        assert_eq!(kinds.len(), 26);
        assert!(kinds.iter().any(|k| k.kind == "eq_graph" && k.interactive));
        assert!(dashboard_new_node("nope".into(), "x".into()).is_err());
    }
}
