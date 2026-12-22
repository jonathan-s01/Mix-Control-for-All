// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Dashboards for thin clients that cannot run the core, such as the web client
//! (spec/dashboards.md). The server resolves a view against the live values with the same
//! sb-ui code the apps use, so layouts, themes and rules agree everywhere. The client only
//! draws the resolved tree and operates it.

use std::collections::BTreeMap;
use std::path::Path;

use sb_model::{ParamTree, Value};
use sb_ui::{Dashboard, Effect, Env, Item, RuleEngine, Source, ThemeSet};
use serde_json::{Value as Json, json};

use crate::Server;

/// Rule state kept for one connection, so hold times and cooldowns carry on between requests.
#[derive(Default)]
pub struct DashSession {
    engine: RuleEngine,
    /// The dashboard the engine was last run on, so a different one starts fresh.
    last: Option<String>,
}

struct Live<'a> {
    server: &'a Server,
    vars: BTreeMap<String, sb_ui::Value>,
}

fn from_json(j: &Json) -> Option<sb_ui::Value> {
    match j {
        Json::Number(n) => n.as_f64().map(sb_ui::Value::Num),
        Json::Bool(b) => Some(sb_ui::Value::Bool(*b)),
        Json::String(s) => Some(sb_ui::Value::Text(s.clone())),
        _ => None,
    }
}

impl Env for Live<'_> {
    fn get(&self, name: &str) -> Option<sb_ui::Value> {
        if let Some(v) = self.vars.get(name) {
            return Some(v.clone());
        }
        let id = name.parse::<sb_model::ParamId>().ok()?;
        Some(match self.server.engine.value(&id)? {
            Value::Number(n) => sb_ui::Value::Num(n),
            Value::Bool(b) => sb_ui::Value::Bool(b),
            Value::Enum(t) | Value::Text(t) => sb_ui::Value::Text(t),
            Value::Trigger => return None,
        })
    }
}

/// The categories of groups that make up each auto-panel page, the same pages the apps show.
fn categories(page: &str) -> &'static [&'static str] {
    match page {
        "inputs" => &["ch"],
        "aux-fx" => &["auxin", "fxrtn"],
        "buses" => &["bus"],
        "matrix" => &["mtx"],
        "main" => &["main"],
        "dca" => &["dca"],
        "mute-groups" => &["mutegroup"],
        _ => &[],
    }
}

fn item(path: &str, name: &str, i: usize) -> Item {
    Item {
        number: path
            .rsplit('/')
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(i as u32 + 1),
        name: name.to_string(),
        path: path.to_string(),
    }
}

/// Members of "device:group/PAGE", matching the apps' auto-panel pages.
fn members_of(tree: &ParamTree, page: &str) -> Vec<Item> {
    let cats = categories(page);
    if !cats.is_empty() {
        return cats
            .iter()
            .flat_map(|c| {
                tree.children(Some(c))
                    .map(|g| (g.path.clone(), g.name.clone()))
                    .collect::<Vec<_>>()
            })
            .enumerate()
            .map(|(i, (p, n))| item(&p, &n, i))
            .collect();
    }
    // Sends on fader: "sends-bus-03" is every input's send to bus/03.
    let Some(bus) = page.strip_prefix("sends-bus-") else {
        return vec![];
    };
    let mut out = Vec::new();
    for src in ["ch", "auxin", "fxrtn"] {
        for g in tree.children(Some(src)) {
            let send = format!("{}/send/{bus}", g.path);
            if tree.param(&format!("{send}/level")).is_some() {
                out.push(item(&send, &g.name, out.len()));
            }
        }
    }
    out
}

impl Source for Live<'_> {
    fn members(&self, group: &str) -> Vec<Item> {
        let Some((device, rest)) = group.split_once(':') else {
            return vec![];
        };
        let Some(page) = rest.strip_prefix("group/") else {
            return vec![];
        };
        self.server
            .engine
            .tree(device)
            .map(|t| members_of(&t, page))
            .unwrap_or_default()
    }
}

fn theme_json(t: &sb_ui::Theme) -> Json {
    json!({
        "id": t.id,
        "name": t.name,
        "appearance": t.appearance.clone().unwrap_or_else(|| "dark".into()),
        "colors": t.colors,
        "animations": t.animations.unwrap_or(true),
        "text_scale": t.text_scale.unwrap_or(1.0),
        "min_text": t.min_text.unwrap_or(17.0),
    })
}

/// A dashboard file name that cannot reach outside the dashboards folder.
fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name.ends_with(".json")
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn files_in(dir: &Path) -> Vec<Json> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut names: Vec<String> = read
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| safe_name(n))
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|n| {
            let name = std::fs::read_to_string(dir.join(&n))
                .ok()
                .and_then(|t| serde_json::from_str::<Dashboard>(&t).ok())
                .map_or_else(|| n.clone(), |d| d.name);
            json!({ "file": n, "name": name })
        })
        .collect()
}

impl Server {
    /// What `dash_list` answers with: built-in dashboards, saved files, and themes.
    pub(crate) fn dash_items(&self) -> sb_sync::Message {
        let builtins = sb_ui::builtin_list()
            .into_iter()
            .map(|(id, name, about)| json!({ "id": id, "name": name, "about": about }))
            .collect();
        let files = self
            .dashboards_dir
            .lock()
            .ok()
            .and_then(|d| d.clone())
            .map(|d| files_in(&d))
            .unwrap_or_default();
        let set = ThemeSet::builtin();
        let themes = set
            .ids()
            .into_iter()
            .filter_map(|id| set.resolve(id).ok())
            .map(|t| theme_json(&t))
            .collect();
        sb_sync::Message::DashItems {
            builtins,
            files,
            themes,
        }
    }

    fn load_dashboard(&self, source: &Json) -> Result<Dashboard, String> {
        if let Some(id) = source.get("builtin").and_then(Json::as_str) {
            let device = source
                .get("device")
                .and_then(Json::as_str)
                .ok_or("Choose which device the dashboard is for.")?;
            return sb_ui::builtin(id, device).ok_or_else(|| format!("There is no built-in dashboard called {id}."));
        }
        let name = source
            .get("file")
            .and_then(Json::as_str)
            .ok_or("A dashboard is a built-in one or a file.")?;
        if !safe_name(name) {
            return Err("That is not a dashboard file name.".into());
        }
        let dir = self
            .dashboards_dir
            .lock()
            .ok()
            .and_then(|d| d.clone())
            .ok_or("This server keeps no dashboard files.")?;
        let text = std::fs::read_to_string(dir.join(name))
            .map_err(|_| format!("The server has no dashboard file called {name}."))?;
        serde_json::from_str(&text).map_err(|e| format!("The dashboard file {name} could not be read: {e}."))
    }

    /// Answers `dash_view`. `now_ms` is a steady clock for the rules.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dash_view(
        &self,
        session: &mut DashSession,
        req: u64,
        source: &Json,
        theme: Option<String>,
        screen: &str,
        view: &str,
        variables: &BTreeMap<String, Json>,
        pages: &BTreeMap<String, u32>,
        now_ms: u64,
    ) -> sb_sync::Message {
        let fail = |error: String| sb_sync::Message::DashResolved {
            req,
            tree: None,
            effects: vec![],
            issues: vec![],
            error: Some(error),
            outline: None,
        };
        let mut d = match self.load_dashboard(source) {
            Ok(d) => d,
            Err(e) => return fail(e),
        };
        let themes = ThemeSet::builtin();
        if let Some(t) = theme.filter(|t| !t.is_empty()) {
            if themes.get(&t).is_none() && !d.themes.iter().any(|x| x.id == t) {
                return fail(format!("There is no theme called {t}."));
            }
            d.theme = Some(t);
            for s in &mut d.screens {
                s.theme = None;
            }
        }
        let mut vars: BTreeMap<String, sb_ui::Value> = self
            .vars
            .lock()
            .map(|v| v.iter().filter_map(|(k, j)| Some((k.clone(), from_json(j)?))).collect())
            .unwrap_or_default();
        vars.extend(variables.iter().filter_map(|(k, j)| Some((k.clone(), from_json(j)?))));
        let live = Live { server: self, vars };
        let key = format!("{source}");
        if session.last.as_deref() != Some(&key) {
            session.engine = RuleEngine::new();
            session.last = Some(key);
        }
        // No screen or view named means the first.
        let first = d.screens.first();
        let screen = if screen.is_empty() {
            first.map_or("", |s| s.id.as_str())
        } else {
            screen
        };
        let view = if view.is_empty() {
            d.screens
                .iter()
                .find(|s| s.id == screen)
                .and_then(|s| s.views.first())
                .map_or("", |v| v.id.as_str())
        } else {
            view
        };
        let tick = session.engine.tick(&d, &live, now_ms);
        let Some(tree) = sb_ui::resolve_view_with_state(&d, &themes, screen, view, &live, pages, &tick.styles) else {
            return fail(format!(
                "The dashboard has no view {view} on screen {screen}, or its theme is broken."
            ));
        };
        let mut set = themes.clone();
        for t in &d.themes {
            set.insert(t.clone());
        }
        let theme_id = d
            .screens
            .iter()
            .find(|s| s.id == screen)
            .and_then(|s| s.theme.clone())
            .or_else(|| d.theme.clone())
            .unwrap_or_else(|| "system-dark".into());
        let mut has_rules = false;
        for sc in &d.screens {
            for v in &sc.views {
                v.root.walk("", &mut |_, n| has_rules |= !n.rules.is_empty());
            }
        }
        let outline = json!({
            "has_rules": has_rules,
            "screen": screen,
            "view": view,
            "id": d.id,
            "name": d.name,
            "theme": set.resolve(&theme_id).ok().map(|t| theme_json(&t)),
            "screens": d.screens.iter().map(|s| json!({
                "id": s.id,
                "name": s.name,
                "views": s.views.iter().map(|v| json!({ "id": v.id, "title": v.title })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "variables": d.variables,
        });
        let effects = tick
            .effects
            .iter()
            .map(|e| match e {
                Effect::Announce(t) => json!({ "kind": "announce", "value": t }),
                Effect::Set { name, value } => json!({ "kind": "set", "name": name, "value": value.show() }),
                Effect::GoToView(v) => json!({ "kind": "go_to_view", "value": v }),
                Effect::SetTheme(v) => json!({ "kind": "set_theme", "value": v }),
                Effect::SetParam { target, value } => {
                    json!({ "kind": "set_param", "name": target, "value": value.show() })
                }
            })
            .collect();
        let issues = sb_ui::check(&d, &themes).iter().map(sb_ui::Issue::speak).collect();
        sb_sync::Message::DashResolved {
            req,
            tree: serde_json::to_value(&tree).ok(),
            effects,
            issues,
            error: None,
            outline: Some(outline),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_json_names_are_files() {
        assert!(safe_name("wall.json"));
        assert!(safe_name("foh_2-a.json"));
        for bad in ["", ".hidden.json", "../x.json", "a/b.json", "x.txt", "a b.json"] {
            assert!(!safe_name(bad), "{bad}");
        }
    }

    #[test]
    fn files_are_listed_by_their_names() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("b.json"), "{").unwrap();
        let d = sb_ui::builtin("focus", "x").unwrap();
        std::fs::write(dir.path().join("a.json"), serde_json::to_string(&d).unwrap()).unwrap();
        std::fs::write(dir.path().join("ignored.txt"), "x").unwrap();
        let list = files_in(dir.path());
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["file"], "a.json");
        assert_eq!(list[0]["name"], d.name);
        // A file that cannot be read is still listed, by file name.
        assert_eq!(list[1]["name"], "b.json");
    }
}
