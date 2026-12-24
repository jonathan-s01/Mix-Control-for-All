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

/// A built-in dashboard in the list.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BuiltinInfo {
    /// ID for builtin_dashboard.
    pub id: String,
    /// Name to show and speak.
    pub name: String,
    /// One sentence about it.
    pub about: String,
}

/// The built-in dashboards, in the order to list them.
#[uniffi::export]
pub fn builtin_dashboards() -> Vec<BuiltinInfo> {
    sb_ui::builtin_list()
        .into_iter()
        .map(|(id, name, about)| BuiltinInfo {
            id: id.into(),
            name: name.into(),
            about: about.into(),
        })
        .collect()
}

/// A built-in dashboard as JSON, bound to a device such as "x32-main". IDs:
/// traditional-faders.
#[uniffi::export]
pub fn builtin_dashboard(id: String, device: String) -> Result<String, SwitchboardError> {
    let d = sb_ui::builtin(&id, &device).ok_or_else(|| fail(format!("There is no built-in dashboard called {id}.")))?;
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

/// A file name, without its ending, for saving a layout. Made from the layout's ID, which may
/// come from anywhere, so only letters, digits, hyphens and underscores are kept: an ID such as
/// `../other` must not reach outside the layouts folder.
#[uniffi::export]
pub fn layout_file_stem(json: String) -> String {
    let id = serde_json::from_str::<serde_json::Value>(&json)
        .ok()
        .and_then(|j| j.get("id")?.as_str().map(str::to_string))
        .unwrap_or_default();
    let mut stem = String::new();
    for c in id.chars() {
        if stem.len() >= 80 {
            break;
        }
        if c.is_ascii_alphanumeric() || c == '_' {
            stem.push(c);
        } else if !stem.is_empty() && !stem.ends_with('-') {
            stem.push('-');
        }
    }
    let stem = stem.trim_end_matches('-');
    if stem.is_empty() { "layout".into() } else { stem.into() }
}

/// Every parameter and group path of a device.
fn known_paths(t: &sb_model::ParamTree) -> Vec<String> {
    t.params()
        .iter()
        .map(|p| p.path.clone())
        .chain(t.groups().iter().map(|g| g.path.clone()))
        .collect()
}

/// Checks a layout and returns text to paste back to an AI: counts, then numbered findings.
#[uniffi::export]
pub fn layout_report(json: String) -> String {
    sb_ui::layout_report(&json).text
}

/// Checks a text mapping file and returns text to paste back to an AI that wrote it.
#[uniffi::export]
pub fn mapping_report(text: String) -> String {
    sb_surface::mapping_report(&text, &[]).text
}

/// Checks a generic device profile (JSON) and returns text to paste back to an AI.
#[uniffi::export]
pub fn profile_report(text: String) -> String {
    sb_driver_generic::profile_report(&text).text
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
    resolve_json_with(json, theme, screen, view, src, pages, &BTreeMap::new())
}

pub(crate) fn resolve_json_with(
    json: &str,
    theme: Option<String>,
    screen: &str,
    view: &str,
    src: &dyn Source,
    pages: HashMap<String, u32>,
    states: &BTreeMap<String, Vec<sb_ui::Style>>,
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
    let r = sb_ui::resolve_view_with_state(&d, &themes, screen, view, src, &pages, states).ok_or_else(|| {
        fail(format!(
            "The dashboard has no view {view} on screen {screen}, or its theme is broken."
        ))
    })?;
    serde_json::to_string(&r).map_err(|e| fail(format!("Could not write the view: {e}")))
}

#[uniffi::export]
impl SwitchboardClient {
    /// As `layout_report`, and also warns about targets that do not exist on `device`, with
    /// the closest real path. Warnings never reject a layout. An unknown device skips the
    /// path check, so a layout for a device that is not connected still opens.
    pub fn layout_report_for_device(&self, json: String, device: String) -> String {
        let known = self.inner.tree(&device).map(|t| known_paths(&t)).unwrap_or_default();
        sb_ui::layout_report_for(&json, &device, &known).text
    }

    /// As `mapping_report`, and also warns about paths that do not exist on `device`.
    pub fn mapping_report_for_device(&self, text: String, device: String) -> String {
        let known = self.inner.tree(&device).map(|t| known_paths(&t)).unwrap_or_default();
        sb_surface::mapping_report(&text, &known).text
    }

    /// A compact text list of a device's parameters (paths, types, ranges, options), to paste
    /// into an AI that is writing a layout.
    pub fn parameter_list(&self, device: String) -> Result<String, SwitchboardError> {
        let tree = self
            .inner
            .tree(&device)
            .ok_or_else(|| fail("That device is not available."))?;
        Ok(sb_model::param_list(&device, &tree))
    }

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

    /// Sets a shared dashboard variable on the server, which tells every screen. The value is
    /// a number, true or false, or text.
    pub fn set_shared_variable(&self, name: String, value: String) -> Result<(), SwitchboardError> {
        let v = match var(&value) {
            sb_ui::Value::Num(n) => serde_json::json!(n),
            sb_ui::Value::Bool(b) => serde_json::json!(b),
            sb_ui::Value::Text(t) => serde_json::json!(t),
        };
        self.inner
            .send(sb_sync::Message::VarSet { name, value: v })
            .map_err(|_| fail("The connection to the server closed."))
    }

    /// Like resolve_dashboard, with the styles that rules have switched on (the styles_json
    /// from a RuleRunner tick).
    #[allow(clippy::too_many_arguments)]
    pub fn resolve_dashboard_with_rules(
        &self,
        json: String,
        theme: Option<String>,
        screen: String,
        view: String,
        variables: HashMap<String, String>,
        pages: HashMap<String, u32>,
        styles_json: String,
    ) -> Result<String, SwitchboardError> {
        let states: BTreeMap<String, Vec<sb_ui::Style>> =
            serde_json::from_str(&styles_json).map_err(|e| fail(format!("The rule styles could not be read: {e}.")))?;
        let params = |d: &str, p: &str| self.value_of(d, p);
        let trees = |d: &str| self.inner.tree(d);
        let src = ClientSource {
            vars: variables.iter().map(|(k, v)| (k.clone(), var(v))).collect(),
            params: &params,
            trees: &trees,
        };
        resolve_json_with(&json, theme, &screen, &view, &src, pages, &states)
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

    /// What a control is and where it stands now, for components that draw a parameter
    /// themselves: a selector's choices, an XY pad's positions. None if there is no such
    /// parameter.
    pub fn control_info(&self, device: String, path: String) -> Option<ControlInfo> {
        let def = self.inner.tree(&device)?.param(&path)?.clone();
        let value = self.value_of(&device, &path);
        let kind = serde_json::to_value(def.kind)
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default();
        Some(ControlInfo {
            name: def.name.clone(),
            kind,
            value: value
                .as_ref()
                .map(|v| sb_model::speak_value(&def, v, self.fmt()))
                .unwrap_or_else(|| "unknown".into()),
            position: value.as_ref().and_then(|v| sb_model::position_of(&def, v)),
            choices: def
                .options
                .iter()
                .map(|o| ControlChoice {
                    key: o.key.clone(),
                    label: o.label.clone(),
                })
                .collect(),
            current: match &value {
                Some(Value::Enum(k)) => Some(k.clone()),
                _ => None,
            },
            readonly: def.readonly,
            needs_confirmation: def.dangerous != sb_model::Danger::None,
        })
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

/// Something a rule asks the app to do. kind is announce (value is the text), set (name and
/// value of a variable), go_to_view (value is the view ID), set_theme (value is the theme ID)
/// or set_param (name is the parameter ID, value the new value). The app carries these out;
/// set_param must go through the same safety checks as a person's change.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RuleEffect {
    /// What to do.
    pub kind: String,
    /// Variable name or parameter ID, when there is one.
    pub name: String,
    /// Text, view or theme ID, or the value as text.
    pub value: String,
}

/// One choice of a selector.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ControlChoice {
    /// Stable key, to send with set_text.
    pub key: String,
    /// Spoken label.
    pub label: String,
}

/// A control as a component draws it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ControlInfo {
    /// Spoken name, such as "Vocal 1 pan".
    pub name: String,
    /// level, number, toggle, enum, text, trigger, color or meter.
    pub kind: String,
    /// The value spoken, or "unknown".
    pub value: String,
    /// Where it stands from 0 to 1, for levels, numbers and choices.
    pub position: Option<f64>,
    /// For enums: the choices in order.
    pub choices: Vec<ControlChoice>,
    /// For enums: the current key.
    pub current: Option<String>,
    /// Whether people cannot change it.
    pub readonly: bool,
    /// Whether a change asks for confirmation first.
    pub needs_confirmation: bool,
}

/// What a rule tick produced.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RuleTick {
    /// JSON: node ID to a list of styles that are on now. Give it to resolve_dashboard_with_rules.
    pub styles_json: String,
    /// Things that just fired, in order.
    pub effects: Vec<RuleEffect>,
}

/// Runs a dashboard's rules over time. Call tick about ten times a second, and whenever a
/// value changes, with a steady clock in milliseconds.
#[derive(uniffi::Object)]
pub struct RuleRunner {
    engine: std::sync::Mutex<sb_ui::RuleEngine>,
}

fn show(v: &sb_ui::Value) -> String {
    v.show()
}

pub(crate) fn tick_json(
    engine: &mut sb_ui::RuleEngine,
    json: &str,
    env: &dyn Env,
    now_ms: u64,
) -> Result<RuleTick, SwitchboardError> {
    let d = parse(json)?;
    let t = engine.tick(&d, env, now_ms);
    let effects = t
        .effects
        .iter()
        .map(|e| match e {
            sb_ui::Effect::Announce(x) => RuleEffect {
                kind: "announce".into(),
                name: String::new(),
                value: x.clone(),
            },
            sb_ui::Effect::Set { name, value } => RuleEffect {
                kind: "set".into(),
                name: name.clone(),
                value: show(value),
            },
            sb_ui::Effect::GoToView(v) => RuleEffect {
                kind: "go_to_view".into(),
                name: String::new(),
                value: v.clone(),
            },
            sb_ui::Effect::SetTheme(v) => RuleEffect {
                kind: "set_theme".into(),
                name: String::new(),
                value: v.clone(),
            },
            sb_ui::Effect::SetParam { target, value } => RuleEffect {
                kind: "set_param".into(),
                name: target.clone(),
                value: show(value),
            },
        })
        .collect();
    Ok(RuleTick {
        styles_json: serde_json::to_string(&t.styles).map_err(|e| fail(e.to_string()))?,
        effects,
    })
}

#[uniffi::export]
impl RuleRunner {
    /// A new runner.
    #[uniffi::constructor]
    pub fn new() -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            engine: std::sync::Mutex::new(sb_ui::RuleEngine::new()),
        })
    }

    /// Evaluates the rules now. `variables` are as in resolve_dashboard.
    pub fn tick(
        &self,
        client: std::sync::Arc<SwitchboardClient>,
        json: String,
        variables: HashMap<String, String>,
        now_ms: u64,
    ) -> Result<RuleTick, SwitchboardError> {
        let params = |d: &str, p: &str| client.value_of(d, p);
        let trees = |d: &str| client.inner.tree(d);
        let src = ClientSource {
            vars: variables.iter().map(|(k, v)| (k.clone(), var(v))).collect(),
            params: &params,
            trees: &trees,
        };
        tick_json(&mut self.engine.lock().expect("rule lock"), &json, &src, now_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_file_names_stay_in_their_folder() {
        let stem = |id: &str| layout_file_stem(serde_json::json!({ "id": id }).to_string());
        assert_eq!(stem("my-foh_mix"), "my-foh_mix");
        assert_eq!(stem("../Mappings/evil"), "Mappings-evil");
        assert_eq!(stem("Front of house"), "Front-of-house");
        assert_eq!(stem("../.."), "layout");
        assert_eq!(stem(""), "layout");
        assert_eq!(stem(&"a".repeat(500)).len(), 80);
        assert_eq!(layout_file_stem("not json".into()), "layout");
    }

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

    #[test]
    fn rules_tick_gives_styles_and_effects() {
        let d = sb_ui::traditional_faders("x32-main");
        // Add a rule through the editor path instead of raw pointers.
        let json = serde_json::to_string(&d).unwrap();
        let ed = crate::editor::DashboardEditor::open(json).unwrap();
        ed.apply(
            r#"{"op":"add_rule","id":"gain","rule":{"when":"{sel.channel} == 3","then":[{"announce":"Three"},{"style":{"background":"danger"}}]}}"#
                .into(),
        )
        .unwrap();
        let json = ed.to_json().unwrap();
        let mut eng = sb_ui::RuleEngine::new();
        let t = tick_json(&mut eng, &json, &Fake, 0).unwrap();
        assert_eq!(
            t.effects,
            vec![RuleEffect {
                kind: "announce".into(),
                name: String::new(),
                value: "Three".into()
            }]
        );
        let states: BTreeMap<String, Vec<sb_ui::Style>> = serde_json::from_str(&t.styles_json).unwrap();
        assert_eq!(states["gain"].len(), 1);
        let again = tick_json(&mut eng, &json, &Fake, 100).unwrap();
        assert!(again.effects.is_empty());
        let view = resolve_json_with(&json, None, "main", "mix", &Fake, HashMap::new(), &states).unwrap();
        assert!(view.contains("#FF7070"));
    }
}

/// A condition in words: "{sel.channel} == 3" reads "sel.channel equals 3".
fn speak_condition(src: &str) -> String {
    let mut s = src.replace(['{', '}'], "");
    for (from, to) in [
        ("!=", " does not equal "),
        ("==", " equals "),
        (">=", " is at least "),
        ("<=", " is at most "),
        (">", " is more than "),
        ("<", " is less than "),
        ("&&", " and "),
        ("||", " or "),
        ("!", " not "),
    ] {
        s = s.replace(from, to);
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn speak_action(a: &serde_json::Value) -> String {
    let Some((k, v)) = a.as_object().and_then(|o| o.iter().next()) else {
        return "do something that cannot be read".into();
    };
    let text = |v: &serde_json::Value| v.as_str().map(String::from).unwrap_or_else(|| v.to_string());
    match k.as_str() {
        "style" => "set style".into(),
        "announce" => format!("announce {}", text(v)),
        "set" => v
            .as_object()
            .map(|m| {
                m.iter()
                    .map(|(n, x)| format!("set {n} to {}", text(x)))
                    .collect::<Vec<_>>()
                    .join("; ")
            })
            .unwrap_or_else(|| "set variables".into()),
        "go_to_view" => format!("go to view {}", text(v)),
        "set_theme" => format!("switch to theme {}", text(v)),
        "set_param" => format!(
            "set {} to {}",
            v.get("target").map(text).unwrap_or_default(),
            v.get("value").map(text).unwrap_or_default()
        ),
        other => format!("do {other}, which is not an action"),
    }
}

fn rule_words(r: &sb_ui::Rule) -> String {
    let mut s = format!("When {}", speak_condition(&r.when));
    if let Some(ms) = r.for_ms.filter(|m| *m > 0) {
        s.push_str(&format!(" for {ms} milliseconds"));
    }
    let then: Vec<String> = r.then.iter().map(speak_action).collect();
    format!(
        "{s}: {}.",
        if then.is_empty() {
            "nothing".into()
        } else {
            then.join("; ")
        }
    )
}

/// One rule as a sentence, such as "When sel.channel equals 3 for 200 milliseconds: announce
/// Three; set style." The rule is JSON as in a dashboard file.
#[uniffi::export]
pub fn rule_sentence(rule_json: String) -> String {
    match serde_json::from_str::<sb_ui::Rule>(&rule_json) {
        Ok(r) => rule_words(&r),
        Err(e) => format!("This rule cannot be read: {e}."),
    }
}

#[uniffi::export]
impl SwitchboardClient {
    /// What one rule of an item would do now, without doing it. `number` counts from 1.
    pub fn test_rule(
        &self,
        json: String,
        node_id: String,
        number: u32,
        variables: HashMap<String, String>,
    ) -> Result<String, SwitchboardError> {
        let d = parse(&json)?;
        let mut found: Option<sb_ui::Rule> = None;
        for s in &d.screens {
            for v in &s.views {
                v.root.walk("", &mut |_, n| {
                    if found.is_none() && n.id == node_id {
                        found = n.rules.get(number.saturating_sub(1) as usize).cloned();
                    }
                });
            }
        }
        let rule = found.ok_or_else(|| fail(format!("{node_id} has no rule {number}.")))?;
        let params = |dev: &str, p: &str| self.value_of(dev, p);
        let trees = |dev: &str| self.inner.tree(dev);
        let src = ClientSource {
            vars: variables.iter().map(|(k, v)| (k.clone(), var(v))).collect(),
            params: &params,
            trees: &trees,
        };
        let now = match sb_ui::Expr::parse(&rule.when).and_then(|e| e.eval_bool(&src)) {
            Ok(true) => "The condition is true now".to_string(),
            Ok(false) => "The condition is false now".to_string(),
            Err(e) => format!("The condition cannot be read now: {e}"),
        };
        Ok(format!(
            "{}. {} Testing changed nothing.",
            now,
            rule_words(&rule).replacen("When", "The rule says: when", 1)
        ))
    }
}

#[cfg(test)]
mod rule_words_tests {
    use super::*;

    #[test]
    fn rules_read_as_sentences() {
        let r = r#"{"when":"{sel.channel} == 3","for_ms":200,"then":[{"announce":"Three"},{"style":{"background":"danger"}}]}"#;
        assert_eq!(
            rule_sentence(r.into()),
            "When sel.channel equals 3 for 200 milliseconds: announce Three; set style."
        );
        let r = r#"{"when":"{a} >= 2 && {b} != 1","then":[{"set":{"mode":"show"}},{"go_to_view":"fx"},{"set_param":{"target":"x32-main:ch/01/mix/on","value":false}}]}"#;
        assert_eq!(
            rule_sentence(r.into()),
            "When a is at least 2 and b does not equal 1: set mode to show; go to view fx; set x32-main:ch/01/mix/on to false."
        );
        assert!(rule_sentence("{".into()).starts_with("This rule cannot be read"));
    }
}
