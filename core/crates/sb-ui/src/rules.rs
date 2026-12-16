// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The rule runner. A rule says "when this is true (for this long), do these things". Styles
//! last while the condition holds. Everything else fires once, when the condition becomes true
//! and its hold time has passed, and not again until it has gone false (and any cooldown is over).
//! The runner changes nothing itself: it returns effects for the caller to carry out, so the
//! device safety rules (spec 12) stay in one place.

use std::collections::BTreeMap;

use serde_json::Value as Json;

use crate::expr::{Env, Expr, Value};
use crate::node::{Dashboard, Node};
use crate::style::Style;

/// One thing a rule can do.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Lay this style over the node while the rule holds.
    Style(Style),
    /// Speak this text.
    Announce(String),
    /// Set local variables.
    Set(BTreeMap<String, Value>),
    /// Show this view.
    GoToView(String),
    /// Switch theme.
    SetTheme(String),
    /// Set a parameter.
    SetParam {
        /// Parameter ID.
        target: String,
        /// Value.
        value: Value,
    },
}

fn to_value(j: &Json) -> Result<Value, String> {
    match j {
        Json::Number(n) => n
            .as_f64()
            .map(Value::Num)
            .ok_or_else(|| "That number is too large.".into()),
        Json::Bool(b) => Ok(Value::Bool(*b)),
        Json::String(s) => Ok(Value::Text(s.clone())),
        _ => Err("Values must be a number, true or false, or text.".into()),
    }
}

/// Reads one action from its file form, such as `{"announce": "Main clipping"}`.
pub fn parse_action(j: &Json) -> Result<Action, String> {
    let obj = j
        .as_object()
        .filter(|o| o.len() == 1)
        .ok_or("An action is one setting, such as {\"announce\": \"text\"}.")?;
    let (k, v) = obj.iter().next().expect("one entry");
    match k.as_str() {
        "style" => serde_json::from_value(v.clone())
            .map(Action::Style)
            .map_err(|e| format!("The style could not be read: {e}.")),
        "announce" => v
            .as_str()
            .map(|s| Action::Announce(s.into()))
            .ok_or_else(|| "announce needs text.".into()),
        "set" => {
            let m = v
                .as_object()
                .ok_or("set needs names and values, such as {\"mode\": \"show\"}.")?;
            let mut out = BTreeMap::new();
            for (name, val) in m {
                out.insert(name.clone(), to_value(val)?);
            }
            Ok(Action::Set(out))
        }
        "go_to_view" => v
            .as_str()
            .map(|s| Action::GoToView(s.into()))
            .ok_or_else(|| "go_to_view needs a view ID.".into()),
        "set_theme" => v
            .as_str()
            .map(|s| Action::SetTheme(s.into()))
            .ok_or_else(|| "set_theme needs a theme ID.".into()),
        "set_param" => {
            let o = v.as_object().ok_or("set_param needs a target and a value.")?;
            let target = o
                .get("target")
                .and_then(Json::as_str)
                .ok_or("set_param needs a target.")?
                .to_string();
            let value = to_value(o.get("value").ok_or("set_param needs a value.")?)?;
            Ok(Action::SetParam { target, value })
        }
        other => Err(format!(
            "There is no action called {other}. The actions are style, announce, set, go_to_view, set_theme and set_param."
        )),
    }
}

/// Something for the caller to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Speak this.
    Announce(String),
    /// Set a local variable.
    Set {
        /// Name.
        name: String,
        /// Value.
        value: Value,
    },
    /// Show a view.
    GoToView(String),
    /// Switch theme.
    SetTheme(String),
    /// Set a parameter (subject to the device safety rules).
    SetParam {
        /// Parameter ID.
        target: String,
        /// Value.
        value: Value,
    },
}

/// The result of one tick.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tick {
    /// Styles that are on right now, by node ID, in rule order.
    pub styles: BTreeMap<String, Vec<Style>>,
    /// Things that just fired.
    pub effects: Vec<Effect>,
}

#[derive(Debug, Default)]
struct RuleState {
    true_since: Option<u64>,
    fired: bool,
    last_fired: Option<u64>,
}

/// Runs the rules of a dashboard over time.
#[derive(Debug, Default)]
pub struct RuleEngine {
    state: BTreeMap<(String, usize), RuleState>,
}

fn collect<'a>(n: &'a Node, out: &mut Vec<&'a Node>) {
    if !n.rules.is_empty() {
        out.push(n);
    }
    n.children.iter().for_each(|c| collect(c, out));
}

impl RuleEngine {
    /// A new runner with no memory.
    pub fn new() -> Self {
        Self::default()
    }

    /// Evaluates every rule at time `now_ms` (any steady clock). A rule whose condition cannot
    /// be read, or reads a variable that has no value yet, counts as not holding.
    pub fn tick(&mut self, d: &Dashboard, env: &dyn Env, now_ms: u64) -> Tick {
        let mut nodes = vec![];
        for s in &d.screens {
            for v in &s.views {
                collect(&v.root, &mut nodes);
            }
        }
        let mut out = Tick::default();
        let mut live = vec![];
        for n in nodes {
            for (i, rule) in n.rules.iter().enumerate() {
                let key = (n.id.clone(), i);
                live.push(key.clone());
                let st = self.state.entry(key).or_default();
                let holds = Expr::parse(&rule.when)
                    .ok()
                    .and_then(|e| e.eval_bool(env).ok())
                    .unwrap_or(false);
                if !holds {
                    st.true_since = None;
                    st.fired = false;
                    continue;
                }
                let since = *st.true_since.get_or_insert(now_ms);
                if now_ms.saturating_sub(since) < u64::from(rule.for_ms.unwrap_or(0)) {
                    continue;
                }
                let actions: Vec<Action> = rule.then.iter().filter_map(|a| parse_action(a).ok()).collect();
                for a in &actions {
                    if let Action::Style(s) = a {
                        out.styles.entry(n.id.clone()).or_default().push(s.clone());
                    }
                }
                let cooled = st
                    .last_fired
                    .is_none_or(|t| now_ms.saturating_sub(t) >= u64::from(rule.cooldown_ms.unwrap_or(0)));
                if st.fired || !cooled {
                    continue;
                }
                st.fired = true;
                st.last_fired = Some(now_ms);
                for a in actions {
                    match a {
                        Action::Style(_) => {}
                        Action::Announce(t) => out.effects.push(Effect::Announce(t)),
                        Action::Set(m) => out
                            .effects
                            .extend(m.into_iter().map(|(name, value)| Effect::Set { name, value })),
                        Action::GoToView(v) => out.effects.push(Effect::GoToView(v)),
                        Action::SetTheme(t) => out.effects.push(Effect::SetTheme(t)),
                        Action::SetParam { target, value } => out.effects.push(Effect::SetParam { target, value }),
                    }
                }
            }
        }
        self.state.retain(|k, _| live.contains(k));
        out
    }
}
