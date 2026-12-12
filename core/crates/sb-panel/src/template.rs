// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Templates (spec 9.5) and auto-panel copies (spec 9.4).
//!
//! A template names groups by category and pattern, not fixed addresses, so it adapts to the
//! connected device. Placeholders: `${x}` is a group path such as bus/03, `${x.name}` its
//! name, and `${x.n}` its last part (03). `x` is a template argument or `item` inside a
//! section that repeats with `foreach`.

use std::collections::HashMap;

use sb_model::{GroupKind, ParamKind, ParamTree};
use serde::{Deserialize, Serialize};

use crate::model::{Binding, Control, ControlKind, Page, Panel, Section, slug};

/// A shipped template.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Template {
    /// Slug.
    pub id: String,
    /// Name.
    pub name: String,
    /// What it is for.
    pub description: String,
    /// Groups the user picks when using the template.
    #[serde(default)]
    pub args: Vec<TemplateArg>,
    /// Panel name, with placeholders.
    pub panel_name: String,
    /// Pages.
    pub pages: Vec<TemplatePage>,
}

/// A group the user picks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TemplateArg {
    /// Placeholder name.
    pub name: String,
    /// Category of group to pick from, for example bus.
    pub category: String,
    /// Question to ask.
    pub prompt: String,
}

/// A page of a template.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TemplatePage {
    /// Title.
    pub title: String,
    /// Sections.
    pub sections: Vec<TemplateSection>,
}

/// A section of a template.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TemplateSection {
    /// Heading.
    pub title: String,
    /// Repeat the controls for every group in these categories, as `item`.
    #[serde(default)]
    pub foreach: Vec<String>,
    /// At most this many groups from `foreach`.
    #[serde(default)]
    pub limit: Option<usize>,
    /// Controls. Those whose target does not exist on the device are left out.
    pub controls: Vec<TemplateControl>,
}

/// A control in a template.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TemplateControl {
    /// Kind.
    pub kind: ControlKind,
    /// Label, with placeholders. None uses the parameter's name.
    #[serde(default)]
    pub label: Option<String>,
    /// Target path, with placeholders.
    pub target: String,
    /// Lowest value allowed.
    #[serde(default)]
    pub min: Option<f64>,
    /// Highest value allowed.
    #[serde(default)]
    pub max: Option<f64>,
}

/// The templates that ship with Switchboard.
pub fn builtin() -> Vec<Template> {
    [
        include_str!("../../../../templates/monitor-mix.json"),
        include_str!("../../../../templates/front-of-house.json"),
        include_str!("../../../../templates/meeting-room.json"),
    ]
    .iter()
    .map(|t| serde_json::from_str(t).expect("built-in template parses"))
    .collect()
}

fn fill(text: &str, vars: &HashMap<&str, String>, tree: &ParamTree) -> String {
    let mut out = text.to_string();
    for (name, path) in vars {
        let gname = tree.group(path).map(|g| g.name.clone()).unwrap_or_else(|| path.clone());
        let n = path.rsplit('/').next().unwrap_or("").to_string();
        out = out
            .replace(&format!("${{{name}.name}}"), &gname)
            .replace(&format!("${{{name}.n}}"), &n)
            .replace(&format!("${{{name}}}"), path);
    }
    out
}

fn exists(tree: &ParamTree, path: &str) -> bool {
    tree.param(path).is_some() || tree.group(path).is_some()
}

/// Builds a panel from a template for a device. `args` maps argument names to group paths.
pub fn instantiate(
    t: &Template,
    tree: &ParamTree,
    device: &str,
    args: &HashMap<String, String>,
) -> Result<Panel, String> {
    let mut vars: HashMap<&str, String> = HashMap::new();
    for a in &t.args {
        let path = args.get(&a.name).ok_or_else(|| format!("{} {}", t.name, a.prompt))?;
        if tree.group(path).is_none() {
            return Err(format!("There is no {} called {path}.", a.category));
        }
        vars.insert(a.name.as_str(), path.clone());
    }
    let name = fill(&t.panel_name, &vars, tree);
    let mut panel = Panel {
        id: slug(&name),
        name,
        pages: Vec::new(),
    };
    for tp in &t.pages {
        let title = fill(&tp.title, &vars, tree);
        let page_id = panel.fresh_id(&title);
        panel.pages.push(Page {
            id: page_id,
            title,
            sections: Vec::new(),
        });
        let pi = panel.pages.len() - 1;
        for ts in &tp.sections {
            let title = fill(&ts.title, &vars, tree);
            let section_id = panel.fresh_id(&format!("{title}-section"));
            panel.pages[pi].sections.push(Section {
                id: section_id,
                title,
                controls: Vec::new(),
            });
            let si = panel.pages[pi].sections.len() - 1;
            let items: Vec<Option<String>> = if ts.foreach.is_empty() {
                vec![None]
            } else {
                ts.foreach
                    .iter()
                    .flat_map(|c| tree.children(Some(c)).map(|g| Some(g.path.clone())))
                    .take(ts.limit.unwrap_or(usize::MAX))
                    .collect()
            };
            for item in items {
                let mut v = vars.clone();
                if let Some(i) = item {
                    v.insert("item", i);
                }
                for tc in &ts.controls {
                    let target = fill(&tc.target, &v, tree);
                    if !exists(tree, &target) {
                        continue;
                    }
                    let label = tc.label.as_ref().map(|l| fill(l, &v, tree));
                    let id = panel.fresh_id(label.as_deref().unwrap_or(&target));
                    panel.pages[pi].sections[si].controls.push(Control {
                        id,
                        label,
                        kind: tc.kind,
                        binding: Binding {
                            targets: vec![format!("{device}:{target}")],
                            min: tc.min,
                            max: tc.max,
                            ..Default::default()
                        },
                        step: None,
                    });
                }
            }
        }
    }
    Ok(panel)
}

/// Copies a device's auto-panel into a custom panel to start editing (spec 9.4): one page
/// per kind of strip, each strip one control, then scenes.
pub fn auto_panel(tree: &ParamTree, device: &str, name: &str) -> Panel {
    let mut panel = Panel {
        id: slug(name),
        name: name.to_string(),
        pages: Vec::new(),
    };
    let top: Vec<_> = tree.children(None).cloned().collect();
    for cat in top {
        let strips: Vec<_> = tree.children(Some(&cat.path)).cloned().collect();
        if strips.is_empty() || cat.kind == GroupKind::SceneList || cat.path == "scene" {
            continue;
        }
        let page_id = panel.fresh_id(&cat.name);
        let section_id = panel.fresh_id(&format!("{}-strips", cat.name));
        panel.pages.push(Page {
            id: page_id,
            title: cat.name.clone(),
            sections: vec![Section {
                id: section_id,
                title: cat.name.clone(),
                controls: Vec::new(),
            }],
        });
        let pi = panel.pages.len() - 1;
        for g in strips {
            let has_level = tree.params_under(&g.path).any(|p| p.kind == ParamKind::Level);
            let (kind, target) = if has_level {
                (ControlKind::Strip, g.path.clone())
            } else if let Some(t) = tree.params_under(&g.path).find(|p| p.kind == ParamKind::Toggle) {
                (ControlKind::Toggle, t.path.clone())
            } else {
                continue;
            };
            let id = panel.fresh_id(&g.name);
            panel.pages[pi].sections[0]
                .controls
                .push(Control::new(id, kind, format!("{device}:{target}")));
        }
    }
    if tree.params_under("scene").next().is_some() {
        let page_id = panel.fresh_id("scenes");
        let section_id = panel.fresh_id("scene-list");
        let control_id = panel.fresh_id("scenes-control");
        panel.pages.push(Page {
            id: page_id,
            title: "Scenes".into(),
            sections: vec![Section {
                id: section_id,
                title: "Scenes".into(),
                controls: vec![Control::new(
                    control_id,
                    ControlKind::SceneList,
                    format!("{device}:scene"),
                )],
            }],
        });
    }
    panel
}
