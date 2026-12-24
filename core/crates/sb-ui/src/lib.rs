// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Dashboards (spec/dashboards.md): a no-code UI designer model. This crate holds colours and
//! contrast, partial styles with ordered selector rules, themes, safe expressions, the node
//! tree, and the checker that turns problems into speakable sentences. It draws nothing:
//! platforms render the tree.

mod builtin;
mod check;
mod color;
mod edit;
mod expr;
mod node;
mod outline;
mod render;
mod report;
mod rules;
mod style;
mod theme;

pub use builtin::{builtin, builtin_list, focus, hud, scenes, sends_on_fader, traditional_faders};
pub use check::{Issue, Severity, check};
pub use color::{ContrastVerdict, Rgba, contrast_words};
pub use edit::{EditError, Editor, HISTORY_KEPT, Op, unique_id};
pub use expr::{Env, Expr, ExprError, Value, interpolate};
pub use node::{Bind, Dashboard, Node, NodeKind, Repeat, Rule, Screen, VarDecl, VarScope, View};
pub use outline::{ALL_KINDS, KindInfo, OutlineRow, about, kinds, new_node, new_screen, new_view, outline};
pub use render::{Item, RNode, ROutline, RPart, RText, Source, resolve_view, resolve_view_with_state};
pub use report::{Report, check_paths, closest, findings_report, layout_report, layout_report_for, path_known};
pub use rules::{Action, Effect, RuleEngine, Tick, parse_action};
pub use style::{
    NamedSize, NodeContext, Outline, PartStyle, Selector, SizeSpec, Style, StyleRule, TextStyle, resolve_cascade,
    update_newest_rule,
};
pub use theme::{ContrastReport, Theme, ThemeError, ThemeSet, builtin_themes};

/// The JSON Schema for dashboard files, pretty printed. Generated from the model, so it cannot
/// drift from what the app reads. A snapshot lives in spec/ui/dashboard.schema.json.
pub fn dashboard_schema() -> String {
    let s = schemars::schema_for!(Dashboard);
    serde_json::to_string_pretty(&s).expect("schema serialises") + "\n"
}

/// The JSON Schema for edit operations (what the editor, and an AI, can send).
pub fn operation_schema() -> String {
    let s = schemars::schema_for!(Op);
    serde_json::to_string_pretty(&s).expect("schema serialises") + "\n"
}

#[cfg(test)]
mod tests;
