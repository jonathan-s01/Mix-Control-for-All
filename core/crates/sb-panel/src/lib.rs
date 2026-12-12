// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Custom panels (spec 9): the panel model, list-based edit operations with undo and redo,
//! templates and auto-panel copies.

mod history;
mod model;
mod ops;
mod template;

pub use history::{Change, Entry, HISTORY_KEPT, History};
pub use model::{Binding, Control, ControlKind, MacroStep, Page, Panel, Section, StepOverride, slug};
pub use ops::{Applied, Op, apply, apply_all};
pub use template::{
    Template, TemplateArg, TemplateControl, TemplatePage, TemplateSection, auto_panel, builtin, instantiate,
};

#[cfg(test)]
mod tests;
