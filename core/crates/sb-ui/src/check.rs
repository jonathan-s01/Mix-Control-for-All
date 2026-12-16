// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The checker. Errors stop a dashboard being saved; warnings are spoken but never block.
//! Every message names where the problem is and how to fix it.

use std::collections::BTreeSet;

use crate::color::{Rgba, contrast_words};
use crate::expr::Expr;
use crate::node::{Dashboard, Node, NodeKind};
use crate::style::{SizeSpec, Style, StyleRule};
use crate::theme::ThemeSet;

/// How serious.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// Must be fixed before saving.
    Error,
    /// Worth fixing; never blocks.
    Warning,
}

/// One finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    /// Error or warning.
    pub severity: Severity,
    /// Where, as a spoken path.
    pub path: String,
    /// What and how to fix, as a sentence.
    pub message: String,
}

impl Issue {
    /// "Error" or "Warning", the path, then the message.
    pub fn speak(&self) -> String {
        let word = if self.severity == Severity::Error {
            "Error"
        } else {
            "Warning"
        };
        format!("{word}, {}: {}", self.path, self.message)
    }
}

/// Smallest touch target in points before a warning.
pub const MIN_TOUCH: f64 = 44.0;
/// Smallest text in points before a warning.
pub const MIN_TEXT: f64 = 17.0;

struct Ctx<'a> {
    declared: Vec<String>,
    themes: &'a ThemeSet,
    theme: String,
    out: Vec<Issue>,
}

impl Ctx<'_> {
    fn push(&mut self, severity: Severity, path: &str, message: String) {
        self.out.push(Issue {
            severity,
            path: path.to_string(),
            message,
        });
    }
    fn expr(&mut self, path: &str, what: &str, src: &str) {
        if let Err(e) = Expr::parse(src) {
            self.push(
                Severity::Error,
                path,
                format!("The {what} \"{src}\" cannot be read. {e}"),
            );
        }
    }
    fn color(&mut self, path: &str, what: &str, token: &str) -> Option<Rgba> {
        let c = self.themes.color(&self.theme, token);
        if c.is_none() {
            self.push(Severity::Error, path, format!("The {what} \"{token}\" is not a colour or a theme colour name. Use a name such as accent, or six hex digits such as #FFFF00."));
        }
        c
    }
    fn style(&mut self, path: &str, s: &Style, interactive: bool) {
        let surface = self.themes.color(&self.theme, "surface");
        let mut bg = None;
        if let Some(b) = &s.background {
            bg = self.color(path, "background", b);
        }
        if let Some(o) = &s.outline
            && let Some(c) = &o.color
        {
            self.color(path, "outline colour", c);
        }
        if let Some(t) = &s.text {
            if let Some(size) = t.size
                && size < MIN_TEXT
            {
                self.push(
                    Severity::Warning,
                    path,
                    format!(
                        "Text size {size} is under {MIN_TEXT} points, which is hard to read with low vision. Raise it."
                    ),
                );
            }
            if let Some(c) = &t.color
                && let Some(fg) = self.color(path, "text colour", c)
                && let Some(back) = bg.or(surface)
            {
                let ratio = fg.over(back).contrast(back);
                if ratio < 4.5 {
                    self.push(
                        Severity::Warning,
                        path,
                        format!(
                            "Text colour on its background: {}. Pick a lighter or darker colour.",
                            contrast_words(ratio)
                        ),
                    );
                }
            }
        }
        for (name, p) in &s.parts {
            if let Some(c) = &p.color {
                self.color(path, &format!("{name} colour"), c);
            }
        }
        if interactive
            && let Some(SizeSpec::Points(p)) = s.size
            && p < MIN_TOUCH
        {
            self.push(
                Severity::Warning,
                path,
                format!(
                    "This control is {p} points, under the {MIN_TOUCH} point minimum for a finger. Make it bigger."
                ),
            );
        }
    }
    fn rules(&mut self, path: &str, rules: &[StyleRule]) {
        for (i, r) in rules.iter().enumerate() {
            self.style(&format!("{path}, style rule {}", i + 1), &r.style, false);
        }
    }
}

/// Checks a dashboard. `themes` should hold the built-ins; the dashboard's own themes are added.
pub fn check(d: &Dashboard, themes: &ThemeSet) -> Vec<Issue> {
    let mut set = themes.clone();
    for t in &d.themes {
        set.insert(t.clone());
    }
    let mut ctx = Ctx {
        declared: d.variables.iter().map(|v| v.name.clone()).collect(),
        themes: &set,
        theme: "system-dark".into(),
        out: vec![],
    };
    if d.version != 1 {
        ctx.push(
            Severity::Error,
            &d.name,
            format!(
                "This is dashboard format version {}. This app reads version 1.",
                d.version
            ),
        );
    }
    for t in &d.themes {
        if let Err(e) = ctx.themes.resolve(&t.id) {
            ctx.push(Severity::Error, &format!("theme {}", t.name), e.to_string());
        }
    }
    let mut chosen = vec![];
    if let Some(t) = &d.theme {
        chosen.push((d.name.clone(), t.clone()));
    }
    for s in &d.screens {
        if let Some(t) = &s.theme {
            chosen.push((format!("screen {}", s.name), t.clone()));
        }
    }
    for (path, t) in chosen {
        if ctx.themes.resolve(&t).is_err() {
            ctx.push(
                Severity::Error,
                &path,
                format!("The theme \"{t}\" does not exist or is not valid. Pick one from the theme list."),
            );
        }
    }
    if let Some(t) = d.theme.as_deref().filter(|t| ctx.themes.resolve(t).is_ok()) {
        ctx.theme = t.to_string();
    }
    ctx.rules(&d.name, &d.styles);
    let mut seen = BTreeSet::new();
    for v in &d.variables {
        if !seen.insert(v.name.clone()) {
            ctx.push(
                Severity::Error,
                &d.name,
                format!("The variable {} is declared twice. Remove one.", v.name),
            );
        }
        if !(v.default.is_number() || v.default.is_boolean() || v.default.is_string()) {
            ctx.push(
                Severity::Error,
                &d.name,
                format!(
                    "The variable {} needs a starting value that is a number, true or false, or text.",
                    v.name
                ),
            );
        }
    }
    if d.screens.is_empty() {
        ctx.push(
            Severity::Error,
            &d.name,
            "This dashboard has no screens. Add one.".into(),
        );
    }
    let mut ids = BTreeSet::new();
    for s in &d.screens {
        let spath = format!("screen {}", s.name);
        if s.views.is_empty() {
            ctx.push(Severity::Error, &spath, "This screen has no views. Add one.".into());
        }
        let saved = ctx.theme.clone();
        if let Some(t) = s.theme.as_deref().filter(|t| ctx.themes.resolve(t).is_ok()) {
            ctx.theme = t.to_string();
        }
        ctx.rules(&spath, &s.styles);
        for v in &s.views {
            let vpath = format!("{spath}, view {}", v.title);
            if v.title.trim().is_empty() {
                ctx.push(
                    Severity::Error,
                    &vpath,
                    "A view needs a title, because it is spoken when someone arrives.".into(),
                );
            }
            ctx.rules(&vpath, &v.styles);
            v.root.walk(&vpath, &mut |path, n| node(&mut ctx, &mut ids, path, n));
        }
        ctx.theme = saved;
    }
    ctx.out
}

/// Local variable names (no device prefix, not an item field) read by an expression.
fn local_vars_in_expr(src: &str) -> Vec<String> {
    Expr::parse(src)
        .map(|e| e.variables())
        .unwrap_or_default()
        .into_iter()
        .filter(|v| is_local(v))
        .collect()
}

fn is_local(name: &str) -> bool {
    !name.contains(':') && !name.starts_with("item.")
}

/// Local variable names inside `{...}` of a template such as "x32:ch/{sel.channel:02}/fader".
fn local_vars_in_template(t: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = t;
    while let Some(a) = rest.find('{') {
        let Some(b) = rest[a..].find('}') else { break };
        let inner = &rest[a + 1..a + b];
        let name = match inner.rsplit_once(':') {
            Some((n, pad)) if !pad.is_empty() && pad.chars().all(|c| c.is_ascii_digit()) => n,
            _ => inner,
        };
        if is_local(name.trim()) {
            out.push(name.trim().to_string());
        }
        rest = &rest[a + b + 1..];
    }
    out
}

fn node(ctx: &mut Ctx<'_>, ids: &mut BTreeSet<String>, path: &str, n: &Node) {
    let mut used: Vec<String> = vec![];
    used.extend(n.visible.iter().flat_map(|v| local_vars_in_expr(v)));
    used.extend(n.rules.iter().flat_map(|r| local_vars_in_expr(&r.when)));
    used.extend(
        n.repeat
            .iter()
            .flat_map(|r| r.filter.iter().flat_map(|f| local_vars_in_expr(f))),
    );
    if let Some(b) = &n.bind {
        used.extend(b.targets.iter().flat_map(|t| local_vars_in_template(t)));
        used.extend(b.sets.iter().cloned());
    }
    used.extend(n.label.iter().flat_map(|l| local_vars_in_template(l)));
    used.sort();
    used.dedup();
    for v in used {
        if !ctx.declared.contains(&v) {
            ctx.push(
                Severity::Warning,
                path,
                format!("This uses the variable {v}, which is not declared. Add it under variables so you can choose how far it reaches."),
            );
        }
    }
    if n.id.trim().is_empty() {
        ctx.push(Severity::Error, path, "A node has no ID. Give it one.".into());
    } else if !ids.insert(n.id.clone()) {
        ctx.push(
            Severity::Error,
            path,
            format!("The ID {} is used twice. Each ID must be different.", n.id),
        );
    }
    if n.kind.needs_label() && n.label.as_deref().is_none_or(|l| l.trim().is_empty()) && n.repeat.is_none() {
        ctx.push(
            Severity::Error,
            path,
            format!(
                "This {} has no label. A screen reader needs a name for it; add a label.",
                n.kind.name().replace('_', " ")
            ),
        );
    }
    if n.kind.is_interactive() && n.bind.is_none() && n.children.is_empty() {
        ctx.push(
            Severity::Warning,
            path,
            "This control is not bound to anything, so it will do nothing. Bind it to a parameter.".into(),
        );
    }
    if !n.kind.is_container() && !n.children.is_empty() {
        ctx.push(
            Severity::Error,
            path,
            format!(
                "A {} cannot hold other nodes. Put them in a group or stack instead.",
                n.kind.name().replace('_', " ")
            ),
        );
    }
    if n.kind == NodeKind::Tabs || n.kind == NodeKind::Pager {
        for c in &n.children {
            if c.label.is_none() {
                ctx.push(
                    Severity::Error,
                    path,
                    format!(
                        "Each page of a {} needs a label for its tab or page name; {} has none.",
                        n.kind.name(),
                        c.id
                    ),
                );
            }
        }
    }
    if let Some(v) = &n.visible {
        ctx.expr(path, "visible condition", v);
    }
    for r in &n.rules {
        ctx.expr(path, "rule condition", &r.when);
        for a in &r.then {
            if let Err(m) = crate::rules::parse_action(a) {
                ctx.push(Severity::Error, path, format!("In the rule \"{}\": {m}", r.when));
            }
        }
        if r.then.is_empty() {
            ctx.push(
                Severity::Warning,
                path,
                format!("The rule \"{}\" does nothing. Add an action.", r.when),
            );
        }
    }
    if let Some(r) = &n.repeat {
        if let Some(f) = &r.filter {
            ctx.expr(path, "repeat filter", f);
        }
        if r.per_page == Some(0) {
            ctx.push(
                Severity::Error,
                path,
                "Items per page is zero. Use 1 or more, or leave it out.".into(),
            );
        }
    }
    if let Some(b) = &n.bind {
        if b.targets.is_empty() && b.sets.is_none() {
            ctx.push(
                Severity::Error,
                path,
                "The binding has no targets. Add a parameter, or remove the binding.".into(),
            );
        }
        if let (Some(lo), Some(hi)) = (b.min, b.max)
            && lo > hi
        {
            ctx.push(
                Severity::Error,
                path,
                format!("The lowest value {lo} is above the highest value {hi}. Swap them."),
            );
        }
    }
    let interactive = n.kind.is_interactive();
    ctx.style(path, &n.style, interactive);
    if interactive
        && let Some(SizeSpec::Points(p)) = n.size
        && p < MIN_TOUCH
    {
        ctx.push(
            Severity::Warning,
            path,
            format!("This control is {p} points, under the {MIN_TOUCH} point minimum for a finger. Make it bigger."),
        );
    }
    ctx.rules(path, &n.styles);
}
