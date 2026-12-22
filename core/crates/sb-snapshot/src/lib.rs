// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Whole-system snapshots (modular AV concept, section 7: "snapshots of the whole system").
//!
//! A snapshot holds the values of chosen parameters across any number of devices, so one
//! action returns a mixer, lights and room to a known state. Recall first plans the changes
//! so they can be spoken, then applies them. Dangerous parameters are never applied silently:
//! they are reported and left alone.

mod store;

use std::collections::BTreeMap;

use sb_engine::{Engine, Outcome};
use sb_model::{Danger, ParamId, ParamKind, Value};
use serde::{Deserialize, Serialize};

pub use store::{Store, StoreError};

/// What a snapshot covers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scope {
    /// Device IDs to include. Empty means every device.
    #[serde(default)]
    pub devices: Vec<String>,
    /// Path prefixes to include, for example `ch/` or `bus/`. Empty means everything.
    #[serde(default)]
    pub prefixes: Vec<String>,
    /// Also include names and colours.
    #[serde(default)]
    pub names: bool,
}

impl Scope {
    fn covers(&self, id: &ParamId) -> bool {
        (self.devices.is_empty() || self.devices.contains(&id.device))
            && (self.prefixes.is_empty() || self.prefixes.iter().any(|p| id.path.starts_with(p.as_str())))
    }
}

/// A saved state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Spoken name.
    pub name: String,
    /// When it was taken, in milliseconds since 1970.
    pub created_ms: u64,
    /// Values by parameter ID (`device:path`).
    #[serde(with = "stored")]
    pub values: BTreeMap<String, Value>,
}

/// One difference between the snapshot and now.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// The parameter.
    pub id: ParamId,
    /// Its spoken name.
    pub name: String,
    /// The value now.
    pub from: Option<Value>,
    /// The value in the snapshot.
    pub to: Value,
}

/// How a recall went.
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    /// Parameters changed.
    pub applied: usize,
    /// Dangerous parameters left alone, by spoken name.
    pub needs_confirm: Vec<String>,
    /// Parameters that could not be set, with the reason.
    pub failed: Vec<String>,
}

impl Report {
    /// A sentence to speak.
    pub fn spoken(&self) -> String {
        let mut s = format!("{} changed.", self.applied);
        if !self.needs_confirm.is_empty() {
            s.push_str(&format!(
                " {} left alone because they need confirmation: {}.",
                self.needs_confirm.len(),
                join(&self.needs_confirm)
            ));
        }
        if !self.failed.is_empty() {
            s.push_str(&format!(
                " {} could not be set: {}.",
                self.failed.len(),
                join(&self.failed)
            ));
        }
        s
    }
}

fn join(v: &[String]) -> String {
    const SHOWN: usize = 5;
    let mut s = v.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
    if v.len() > SHOWN {
        s.push_str(&format!(", and {} more", v.len() - SHOWN));
    }
    s
}

fn wanted(kind: ParamKind, names: bool) -> bool {
    match kind {
        ParamKind::Level | ParamKind::Number | ParamKind::Toggle | ParamKind::Enum => true,
        ParamKind::Text | ParamKind::Color => names,
        ParamKind::Trigger | ParamKind::Meter => false,
    }
}

/// Takes a snapshot of the current values.
pub fn capture(engine: &Engine, name: &str, now_ms: u64, scope: &Scope) -> Snapshot {
    let mut values = BTreeMap::new();
    for d in engine.devices() {
        if !scope.devices.is_empty() && !scope.devices.contains(&d.id) {
            continue;
        }
        let Ok(tree) = engine.tree(&d.id) else { continue };
        for (id, v) in engine.values(&d.id) {
            let Some(def) = tree.param(&id.path) else { continue };
            if def.readonly || !wanted(def.kind, scope.names) || !scope.covers(&id) {
                continue;
            }
            values.insert(id.to_string(), v);
        }
    }
    Snapshot {
        name: name.into(),
        created_ms: now_ms,
        values,
    }
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => (x - y).abs() < 0.05 || (x.is_infinite() && x == y),
        _ => a == b,
    }
}

/// What recalling would change. Parameters that no longer exist are skipped.
pub fn plan(engine: &Engine, snap: &Snapshot, scope: &Scope) -> Vec<Change> {
    let mut out = Vec::new();
    for (key, want) in &snap.values {
        let Ok(id) = key.parse::<ParamId>() else { continue };
        if !scope.covers(&id) {
            continue;
        }
        let Ok(tree) = engine.tree(&id.device) else { continue };
        let Some(def) = tree.param(&id.path) else { continue };
        if def.readonly || !wanted(def.kind, scope.names) {
            continue;
        }
        let now = engine.value(&id);
        if now.as_ref().is_some_and(|n| same(n, want)) {
            continue;
        }
        out.push(Change {
            name: def.name.clone(),
            id,
            from: now,
            to: want.clone(),
        });
    }
    out
}

/// A short spoken summary of a plan: how many changes, and where.
pub fn summarize(changes: &[Change]) -> String {
    if changes.is_empty() {
        return "Nothing would change.".into();
    }
    let mut groups: BTreeMap<String, usize> = BTreeMap::new();
    for c in changes {
        let top = c.id.path.split('/').next().unwrap_or("").to_string();
        *groups.entry(format!("{} {}", c.id.device, top)).or_default() += 1;
    }
    let parts: Vec<String> = groups.iter().map(|(g, n)| format!("{g} {n}")).collect();
    let n = changes.len();
    format!("{n} change{}: {}.", if n == 1 { "" } else { "s" }, join(&parts))
}

/// Applies a plan. Dangerous parameters are reported, not changed.
pub async fn recall(engine: &Engine, changes: &[Change]) -> Report {
    let mut r = Report::default();
    for c in changes {
        let dangerous = engine
            .tree(&c.id.device)
            .ok()
            .and_then(|t| t.param(&c.id.path).map(|d| d.dangerous == Danger::Confirm))
            .unwrap_or(false);
        if dangerous {
            r.needs_confirm.push(c.name.clone());
            continue;
        }
        match engine.set(&c.id, c.to.clone(), None).await {
            Ok(Outcome::Done(_)) => r.applied += 1,
            Ok(Outcome::NeedsConfirm { .. }) => r.needs_confirm.push(c.name.clone()),
            Err(e) => r.failed.push(format!("{}: {e}", c.name)),
        }
    }
    r
}

/// File form of values. JSON has no negative infinity, which is how a fader at "off" is
/// held, so it gets its own entry rather than silently becoming null.
mod stored {
    use std::collections::BTreeMap;

    use sb_model::Value;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(tag = "type", content = "value", rename_all = "snake_case")]
    enum Stored {
        Number(f64),
        Off,
        Bool(bool),
        Enum(String),
        Text(String),
        Trigger,
    }

    pub fn serialize<S: Serializer>(m: &BTreeMap<String, Value>, s: S) -> Result<S::Ok, S::Error> {
        let out: BTreeMap<&String, Stored> = m
            .iter()
            .map(|(k, v)| {
                let st = match v {
                    Value::Number(n) if *n == f64::NEG_INFINITY => Stored::Off,
                    Value::Number(n) => Stored::Number(*n),
                    Value::Bool(b) => Stored::Bool(*b),
                    Value::Enum(t) => Stored::Enum(t.clone()),
                    Value::Text(t) => Stored::Text(t.clone()),
                    Value::Trigger => Stored::Trigger,
                };
                (k, st)
            })
            .collect();
        out.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, Value>, D::Error> {
        let m = BTreeMap::<String, Stored>::deserialize(d)?;
        Ok(m.into_iter()
            .map(|(k, v)| {
                let v = match v {
                    Stored::Number(n) => Value::Number(n),
                    Stored::Off => Value::Number(f64::NEG_INFINITY),
                    Stored::Bool(b) => Value::Bool(b),
                    Stored::Enum(t) => Value::Enum(t),
                    Stored::Text(t) => Value::Text(t),
                    Stored::Trigger => Value::Trigger,
                };
                (k, v)
            })
            .collect())
    }
}
