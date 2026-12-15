// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Dashboards (spec/dashboards.md) for the apps. The core does all the resolving: the cascade,
//! themes, templates, repeats and visibility. Apps get a resolved tree as JSON (sb_ui::RNode)
//! and only draw and operate it.

use std::collections::{BTreeMap, HashMap};

use sb_model::{ParamTree, Value};
use sb_ui::{Dashboard, Env, Item, Source, ThemeSet};

use crate::panel::{Strip, pages, strip_for};
use crate::{SwitchboardClient, SwitchboardError, fail};

/// A built-in theme, resolved, for a theme picker.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ThemeInfo {
    /// Slug, for example high-contrast-dark.
    pub id: String,
    /// Name, spoken in lists, for example "High contrast, white on black".
    pub name: String,
    /// "light" or "dark".
    pub appearance: String,
    /// Colour tokens to "#RRGGBB", for example surface, text, accent, danger.
    pub colors: HashMap<String, String>,
    /// False turns animation off.
    pub animations: bool,
}

/// Where a level in dB sits on a fader drawn from 0 (bottom) to 1 (top), for scale marks.
/// The same four-segment law as surfaces and the X32.
#[uniffi::export]
pub fn fader_position(db: f64) -> f64 {
    sb_model::law_position(db)
}

/// The built-in themes, in the order to list them.
#[uniffi::export]
pub fn dashboard_themes() -> Vec<ThemeInfo> {
    let set = ThemeSet::builtin();
    set.ids()
        .into_iter()
        .filter_map(|id| set.resolve(id).ok())
        .map(|t| ThemeInfo {
            appearance: t.appearance.clone().unwrap_or_else(|| "dark".into()),
            colors: t.colors.clone().into_iter().collect(),
            animations: t.animations.unwrap_or(true),
            id: t.id,
            name: t.name,
        })
        .collect()
}

/// A built-in dashboard as JSON, bound to a device such as "x32-main". IDs:
/// traditional-faders.
#[uniffi::export]
pub fn builtin_dashboard(id: String, device: String) -> Result<String, SwitchboardError> {
    let d = match id.as_str() {
        "traditional-faders" => sb_ui::traditional_faders(&device),
        _ => return Err(fail(format!("There is no built-in dashboard called {id}."))),
    };
    serde_json::to_string(&d).map_err(|e| fail(format!("Could not write the dashboard: {e}")))
}

fn parse(json: &str) -> Result<Dashboard, SwitchboardError> {
    serde_json::from_str(json).map_err(|e| fail(format!("The dashboard file could not be read: {e}.")))
}

/// Checks a dashboard and returns its problems as sentences to show and speak. Empty means
/// no problems.
#[uniffi::export]
pub fn check_dashboard(json: String) -> Vec<String> {
    match parse(&json) {
        Ok(d) => sb_ui::check(&d, &ThemeSet::builtin())
            .iter()
            .map(|i| i.speak())
            .collect(),
        Err(e) => vec![e.to_string()],
    }
}

/// Variables from the app (`sel.channel`), then parameter values (`x32-main:ch/01/fader`).
struct ClientSource<'a> {
    vars: BTreeMap<String, sb_ui::Value>,
    params: &'a dyn Fn(&str, &str) -> Option<Value>,
    trees: &'a dyn Fn(&str) -> Option<std::sync::Arc<ParamTree>>,
}

fn var(text: &str) -> sb_ui::Value {
    match text {
        "true" => sb_ui::Value::Bool(true),
        "false" => sb_ui::Value::Bool(false),
        t => t
            .trim()
            .parse::<f64>()
            .map_or_else(|_| sb_ui::Value::Text(t.to_string()), sb_ui::Value::Num),
    }
}

impl Env for ClientSource<'_> {
    fn get(&self, name: &str) -> Option<sb_ui::Value> {
        if let Some(v) = self.vars.get(name) {
            return Some(v.clone());
        }
        let (device, path) = name.split_once(':')?;
        Some(match (self.params)(device, path)? {
            Value::Number(n) => sb_ui::Value::Num(n),
            Value::Bool(b) => sb_ui::Value::Bool(b),
            Value::Enum(t) | Value::Text(t) => sb_ui::Value::Text(t),
            Value::Trigger => return None,
        })
    }
}

impl Source for ClientSource<'_> {
    /// "x32-main:group/inputs" is the auto-panel page "inputs" of that device, and so on for
    /// every page ID (aux-fx, buses, matrix, main, dca, mute-groups).
    fn members(&self, group: &str) -> Vec<Item> {
        let Some((device, rest)) = group.split_once(':') else {
            return vec![];
        };
        let Some(page_id) = rest.strip_prefix("group/") else {
            return vec![];
        };
        let Some(tree) = (self.trees)(device) else {
            return vec![];
        };
        pages(&tree)
            .into_iter()
            .find(|p| p.id == page_id)
            .map(|p| {
                p.strips
                    .into_iter()
                    .enumerate()
                    .map(|(i, s)| Item {
                        number: s
                            .id
                            .rsplit('/')
                            .next()
                            .and_then(|n| n.parse().ok())
                            .unwrap_or(i as u32 + 1),
                        name: s.name,
                        path: s.id,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// Resolves a view against any source. Shared by the client and tests.
pub(crate) fn resolve_json(
    json: &str,
    theme: Option<String>,
    screen: &str,
    view: &str,
    src: &dyn Source,
    pages: HashMap<String, u32>,
) -> Result<String, SwitchboardError> {
    let mut d = parse(json)?;
    let themes = ThemeSet::builtin();
    if let Some(t) = theme {
        if themes.get(&t).is_none() && !d.themes.iter().any(|x| x.id == t) {
            return Err(fail(format!("There is no theme called {t}.")));
        }
        d.theme = Some(t);
        for s in &mut d.screens {
            s.theme = None;
        }
    }
    let pages: BTreeMap<String, u32> = pages.into_iter().collect();
    let r = sb_ui::resolve_view(&d, &themes, screen, view, src, &pages).ok_or_else(|| {
        fail(format!(
            "The dashboard has no view {view} on screen {screen}, or its theme is broken."
        ))
    })?;
    serde_json::to_string(&r).map_err(|e| fail(format!("Could not write the view: {e}")))
}

#[uniffi::export]
impl SwitchboardClient {
    /// Resolves one view of a dashboard to JSON (an sb_ui RNode tree) for drawing. `theme`
    /// overrides the dashboard's theme. `variables` are local variables such as sel.channel
    /// ("3"); numbers, true and false are typed. `pages` gives the page (from 0) of each
    /// paged repeat by node ID, for example strip to 1.
    pub fn resolve_dashboard(
        &self,
        json: String,
        theme: Option<String>,
        screen: String,
        view: String,
        variables: HashMap<String, String>,
        pages: HashMap<String, u32>,
    ) -> Result<String, SwitchboardError> {
        let params = |d: &str, p: &str| self.value_of(d, p);
        let trees = |d: &str| self.inner.tree(d);
        let src = ClientSource {
            vars: variables.iter().map(|(k, v)| (k.clone(), var(v))).collect(),
            params: &params,
            trees: &trees,
        };
        resolve_json(&json, theme, &screen, &view, &src, pages)
    }

    /// Moves a control to a position from 0 to 1, as when dragging a fader, and returns the
    /// new value spoken. Sent in order with adjust, so fast drags never arrive reversed.
    pub fn set_position(&self, device: String, path: String, position: f64) -> Result<String, SwitchboardError> {
        let def = self.def(&device, &path)?;
        if def.dangerous != sb_model::Danger::None {
            return Err(fail(format!(
                "{} needs confirmation. Use the action instead.",
                def.name
            )));
        }
        let v = sb_model::value_at(&def, position).ok_or_else(|| fail(format!("{} cannot be dragged.", def.name)))?;
        let spoken = sb_model::speak_value(&def, &v, self.fmt());
        if self.test_mode.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(fail(format!("Test mode. Would set {} to {spoken}.", def.name)));
        }
        let param = format!("{device}:{path}");
        let json = sb_sync::value_to_json(&v);
        self.inner.set_local(&param, json.clone());
        self.adjust_tx
            .send((param, json))
            .map_err(|_| fail("The connection to the server closed."))?;
        Ok(spoken)
    }

    /// Whether a switch such as ch/01/hpf/on is on. None if it is not a switch or not known.
    pub fn switch_state(&self, device: String, path: String) -> Option<bool> {
        self.value_of(&device, &path)?.as_bool()
    }

    /// The strip for a group such as ch/01, to read its state with strip_state and operate
    /// it like a strip in the compact list.
    pub fn strip_for_group(&self, device: String, group: String) -> Option<Strip> {
        strip_for(&*self.inner.tree(&device)?, &group)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;
    impl Env for Fake {
        fn get(&self, name: &str) -> Option<sb_ui::Value> {
            (name == "sel.channel").then_some(sb_ui::Value::Num(3.0))
        }
    }
    impl Source for Fake {
        fn members(&self, _: &str) -> Vec<Item> {
            (1..=32)
                .map(|n| Item {
                    number: n,
                    name: format!("Input {n}"),
                    path: format!("ch/{n:02}"),
                })
                .collect()
        }
    }

    fn find<'a>(n: &'a serde_json::Value, id: &str) -> Vec<&'a serde_json::Value> {
        let mut out = vec![];
        if n["id"]
            .as_str()
            .is_some_and(|x| x == id || x.starts_with(&format!("{id}:")))
        {
            out.push(n);
        }
        for c in n["children"].as_array().into_iter().flatten() {
            out.extend(find(c, id));
        }
        out
    }

    #[test]
    fn themes_are_listed_resolved() {
        let t = dashboard_themes();
        assert!(t.len() >= 10);
        assert!(
            t.iter()
                .all(|t| t.colors.contains_key("surface") && t.colors.contains_key("text"))
        );
        assert!(t.iter().any(|t| t.id == "high-contrast-dark"));
    }

    #[test]
    fn traditional_faders_resolves_paged_and_selected() {
        let json = builtin_dashboard("traditional-faders".into(), "x32-main".into()).unwrap();
        assert!(check_dashboard(json.clone()).iter().all(|s| !s.starts_with("Error")));
        let pages = HashMap::from([("strip".to_string(), 1)]);
        let out = resolve_json(&json, Some("yellow-on-black".into()), "main", "mix", &Fake, pages).unwrap();
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        let strips = find(&v, "strip");
        assert_eq!(strips.len(), 8);
        assert_eq!(strips[0]["label"], "Channel 9, Input 9");
        assert_eq!(strips[0]["targets"][0], "x32-main:ch/09/fader");
        assert_eq!(strips[0]["paging"], serde_json::json!([2, 4]));
        assert_eq!(strips[0]["sets"], "sel.channel");
        let gain = find(&v, "gain");
        assert_eq!(gain[0]["targets"][0], "x32-main:ch/03/gain");
    }

    #[test]
    fn fader_marks_follow_the_law() {
        assert!((fader_position(0.0) - 0.75).abs() < 1e-9);
        assert!(fader_position(-100.0).abs() < 1e-9);
    }

    #[test]
    fn errors_are_sentences() {
        assert!(builtin_dashboard("nope".into(), "x".into()).is_err());
        assert!(check_dashboard("{".into())[0].starts_with("The dashboard file could not be read"));
        let json = builtin_dashboard("traditional-faders".into(), "x32-main".into()).unwrap();
        let e = resolve_json(&json, Some("nope".into()), "main", "mix", &Fake, HashMap::new()).unwrap_err();
        assert_eq!(e.to_string(), "There is no theme called nope.");
    }
}
