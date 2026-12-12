// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Custom panels for the app (milestone M5): reading, using and editing panels, templates,
//! learn mode, the performance lock and test mode.

use std::collections::HashMap;
use std::sync::atomic::Ordering;

use sb_model::{ParamKind, StepSize, Value, step_value};
use sb_panel::{ControlKind, Op, Panel};
use sb_sync::{Message, value_from_json, value_to_json};

use crate::{ActionResult, Pending, SwitchboardClient, SwitchboardError, fail, panel};

/// A custom panel.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CustomPanel {
    /// ID.
    pub id: String,
    /// Name.
    pub name: String,
    /// Pages.
    pub pages: Vec<CustomPage>,
}

/// A page of a custom panel.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CustomPage {
    /// ID.
    pub id: String,
    /// Title.
    pub title: String,
    /// Sections, each a heading.
    pub sections: Vec<CustomSection>,
}

/// A section.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CustomSection {
    /// ID.
    pub id: String,
    /// Heading.
    pub title: String,
    /// Controls.
    pub controls: Vec<CustomControl>,
}

/// A control on a custom panel.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CustomControl {
    /// ID.
    pub id: String,
    /// Label to show and speak.
    pub title: String,
    /// fader, knob, toggle, button, selector, meter, label, scene_list or strip.
    pub kind: String,
    /// Targets as device:path.
    pub targets: Vec<String>,
    /// Lowest value allowed from this control.
    pub min: Option<f64>,
    /// Highest value allowed from this control.
    pub max: Option<f64>,
    /// For a strip control: the strip, to use with the strip functions.
    pub strip: Option<panel::Strip>,
}

/// A template to make a panel from.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TemplateInfo {
    /// ID.
    pub id: String,
    /// Name.
    pub name: String,
    /// What it is for.
    pub description: String,
    /// Category of group to ask for, if any (for example bus).
    pub needs: Option<String>,
    /// Question to ask for it.
    pub prompt: Option<String>,
}

/// A group to pick, for example a bus for a template.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct GroupChoice {
    /// Group path.
    pub path: String,
    /// Name.
    pub name: String,
}

fn kind_text(k: ControlKind) -> &'static str {
    match k {
        ControlKind::Fader => "fader",
        ControlKind::Knob => "knob",
        ControlKind::Toggle => "toggle",
        ControlKind::Button => "button",
        ControlKind::Selector => "selector",
        ControlKind::Meter => "meter",
        ControlKind::Label => "label",
        ControlKind::SceneList => "scene_list",
        ControlKind::Strip => "strip",
    }
}

impl SwitchboardClient {
    fn panels_model(&self) -> Vec<Panel> {
        self.inner
            .config()
            .and_then(|(c, _)| c.get("panels").cloned())
            .and_then(|p| serde_json::from_value(p).ok())
            .unwrap_or_default()
    }

    fn split(target: &str) -> Option<(String, String)> {
        target.split_once(':').map(|(d, p)| (d.to_string(), p.to_string()))
    }

    fn send_ops(&self, ops: Vec<Op>) -> Result<(), SwitchboardError> {
        let rev = self.inner.config().map(|(_, r)| r).unwrap_or(0);
        let ops = ops.iter().filter_map(|o| serde_json::to_value(o).ok()).collect();
        self.inner
            .send(Message::ConfigApply { ops, base_rev: rev })
            .map_err(|e| fail(e.to_string()))
    }

    fn send_msg(&self, m: Message) -> Result<(), SwitchboardError> {
        self.inner.send(m).map_err(|e| fail(e.to_string()))
    }

    /// Values of every target that has a known value.
    fn target_values(&self, c: &CustomControl) -> Vec<(String, String, sb_model::ParamDef, Value)> {
        c.targets
            .iter()
            .filter_map(|t| {
                let (d, p) = Self::split(t)?;
                let def = self.inner.tree(&d)?.param(&p)?.clone();
                let v = self.value_of(&d, &p)?;
                Some((d, p, def, v))
            })
            .collect()
    }
}

#[uniffi::export]
impl SwitchboardClient {
    /// The custom panels, as last received. `on_panels_changed` says when to read again.
    pub fn custom_panels(&self) -> Vec<CustomPanel> {
        self.panels_model()
            .into_iter()
            .map(|p| CustomPanel {
                id: p.id,
                name: p.name,
                pages: p
                    .pages
                    .into_iter()
                    .map(|g| CustomPage {
                        id: g.id,
                        title: g.title,
                        sections: g
                            .sections
                            .into_iter()
                            .map(|s| CustomSection {
                                id: s.id,
                                title: s.title,
                                controls: s.controls.into_iter().map(|c| self.custom_control(c)).collect(),
                            })
                            .collect(),
                    })
                    .collect(),
            })
            .collect()
    }

    /// The control's spoken value: a level, "muted", "mixed" when several targets disagree,
    /// or empty for buttons.
    pub fn control_value(&self, control: CustomControl) -> String {
        if let Some(s) = &control.strip
            && let Some((d, _)) = control.targets.first().and_then(|t| Self::split(t))
        {
            return self.strip_state(d, s.clone()).value;
        }
        if matches!(control.kind.as_str(), "button" | "scene_list" | "meter") {
            return String::new();
        }
        let vals = self.target_values(&control);
        let Some((d, p, _, first)) = vals.first() else {
            return "unknown".into();
        };
        if vals.iter().any(|(_, _, _, v)| v != first) {
            return "mixed".into();
        }
        self.value_text(d.clone(), p.clone())
            .unwrap_or_else(|| "unknown".into())
    }

    /// Steps a fader or knob control, kept within its limits. Several targets step together.
    pub fn control_adjust(&self, control: CustomControl, steps: i32, coarse: bool) -> Result<(), SwitchboardError> {
        let size = if coarse { StepSize::Coarse } else { StepSize::Fine };
        let mut any = false;
        for (d, p, def, cur) in self.target_values(&control) {
            let Some(mut next) = step_value(&def, &cur, steps, size) else {
                continue;
            };
            if let Value::Number(n) = next {
                let lo = control.min.unwrap_or(f64::NEG_INFINITY);
                let hi = control.max.unwrap_or(f64::INFINITY).max(lo);
                // Off (negative infinity) is below any minimum, so a limited fader stops there.
                next = Value::Number(n.clamp(lo, hi));
            }
            if self.test_mode.load(Ordering::Relaxed) {
                let text = sb_model::speak_value(&def, &next, self.fmt());
                if let Some(l) = self.sink.lock().unwrap().clone() {
                    l.on_announcement(
                        format!("Test mode. Would set {} to {text}.", def.name),
                        crate::AnnouncementPriority::High,
                        false,
                    );
                }
                any = true;
                continue;
            }
            let param = format!("{d}:{p}");
            let json = value_to_json(&next);
            self.inner.set_local(&param, json.clone());
            self.adjust_tx
                .send((param, json))
                .map_err(|_| fail("The connection to the server closed."))?;
            any = true;
        }
        if any {
            Ok(())
        } else {
            Err(fail(format!("{} cannot be stepped.", control.title)))
        }
    }

    /// Activates a toggle (all on, or all off when all are on) or runs a button's steps.
    pub async fn control_activate(&self, control: CustomControl) -> Result<ActionResult, SwitchboardError> {
        let model = self
            .panels_model()
            .into_iter()
            .find_map(|p| p.control(&control.id).map(|(_, c)| c.clone()));
        match control.kind.as_str() {
            "toggle" => {
                // With invert, the control is "on" when the parameter is off.
                let invert = model.as_ref().is_some_and(|m| m.binding.invert);
                let vals = self.target_values(&control);
                let all_on = !vals.is_empty()
                    && vals
                        .iter()
                        .all(|(_, _, _, v)| v.as_bool().map(|b| b != invert) == Some(true));
                let target = !all_on;
                let mut last = ActionResult::Done { spoken: String::new() };
                for t in &control.targets {
                    let Some((d, p)) = Self::split(t) else { continue };
                    last = self
                        .send(&d, &p, Pending::Set(serde_json::Value::Bool(target != invert)), None)
                        .await?;
                    if matches!(last, ActionResult::NeedsConfirmation { .. }) {
                        return Ok(last);
                    }
                }
                if control.targets.len() > 1 {
                    let state = if target { "on" } else { "off" };
                    return Ok(ActionResult::Done {
                        spoken: format!("{}: all {state}.", control.title),
                    });
                }
                Ok(last)
            }
            "button" => {
                let steps = model.map(|m| m.binding.actions).unwrap_or_default();
                if steps.is_empty() {
                    let Some((d, p)) = control.targets.first().and_then(|t| Self::split(t)) else {
                        return Err(fail(format!("{} has nothing to do.", control.title)));
                    };
                    return self.trigger(d, p).await;
                }
                for s in steps {
                    let Some((d, p)) = Self::split(&s.param) else { continue };
                    let r = match s.value {
                        Some(v) => {
                            let def = self.def(&d, &p)?;
                            let value = value_from_json(&def, &v).map_err(fail)?;
                            self.send(&d, &p, Pending::Set(value_to_json(&value)), None).await?
                        }
                        None => self.send(&d, &p, Pending::Trigger, None).await?,
                    };
                    if matches!(r, ActionResult::NeedsConfirmation { .. }) {
                        return Ok(r);
                    }
                }
                Ok(ActionResult::Done {
                    spoken: format!("{}: done.", control.title),
                })
            }
            other => Err(fail(format!("A {other} cannot be activated."))),
        }
    }

    /// Applies edit operations, written as JSON (see sb-panel's Op). The spoken result arrives
    /// as an announcement, and `on_panels_changed` follows.
    pub fn edit_panels(&self, ops_json: String) -> Result<(), SwitchboardError> {
        let v: serde_json::Value =
            serde_json::from_str(&ops_json).map_err(|e| fail(format!("That edit is not understood. {e}")))?;
        let list = if v.is_array() {
            v
        } else {
            serde_json::Value::Array(vec![v])
        };
        let ops: Vec<Op> =
            serde_json::from_value(list).map_err(|e| fail(format!("That edit is not understood. {e}")))?;
        self.send_ops(ops)
    }

    /// Renames a control (empty clears the label).
    pub fn rename_control(&self, panel: String, control: String, label: String) -> Result<(), SwitchboardError> {
        let label = (!label.trim().is_empty()).then(|| label.trim().to_string());
        self.send_ops(vec![Op::RenameControl { panel, control, label }])
    }

    /// Moves a control up (-1) or down (+1) within its section.
    pub fn move_control(&self, panel: String, control: String, by: i32) -> Result<(), SwitchboardError> {
        let panels = self.panels_model();
        let (section, _) = panels
            .iter()
            .find(|p| p.id == panel)
            .and_then(|p| p.control(&control))
            .ok_or_else(|| fail("That control is no longer there."))?;
        let i = section.controls.iter().position(|c| c.id == control).unwrap_or(0) as i64;
        let to = i + i64::from(by);
        if to < 0 || to >= section.controls.len() as i64 {
            return Err(fail(if by < 0 {
                "It is already first."
            } else {
                "It is already last."
            }));
        }
        self.send_ops(vec![Op::MoveControl {
            panel,
            control,
            to_section: None,
            to: to as usize,
        }])
    }

    /// Removes a control.
    pub fn remove_control(&self, panel: String, control: String) -> Result<(), SwitchboardError> {
        self.send_ops(vec![Op::RemoveControl { panel, control }])
    }

    /// Adds a control for a parameter or strip to a section; the kind follows the parameter.
    pub fn add_control(
        &self,
        panel: String,
        section: String,
        device: String,
        path: String,
    ) -> Result<(), SwitchboardError> {
        let tree = self
            .inner
            .tree(&device)
            .ok_or_else(|| fail("That device is not available."))?;
        let (kind, base) = match tree.param(&path) {
            Some(d) => (
                match d.kind {
                    ParamKind::Level => ControlKind::Fader,
                    ParamKind::Number => ControlKind::Knob,
                    ParamKind::Toggle => ControlKind::Toggle,
                    ParamKind::Trigger => ControlKind::Button,
                    ParamKind::Enum | ParamKind::Color => ControlKind::Selector,
                    ParamKind::Meter => ControlKind::Meter,
                    ParamKind::Text => ControlKind::Label,
                },
                d.name.clone(),
            ),
            None => match tree.group(&path) {
                Some(g) => (ControlKind::Strip, g.name.clone()),
                None => return Err(fail(format!("There is no parameter or strip called {path}."))),
            },
        };
        let panels = self.panels_model();
        let p = panels
            .iter()
            .find(|p| p.id == panel)
            .ok_or_else(|| fail("That panel is no longer there."))?;
        let id = p.fresh_id(&base);
        self.send_ops(vec![Op::AddControl {
            panel,
            section,
            control: sb_panel::Control::new(id, kind, format!("{device}:{path}")),
            index: None,
        }])
    }

    /// Adds a section at the end of a page.
    pub fn add_section(&self, panel: String, page: String, title: String) -> Result<(), SwitchboardError> {
        let panels = self.panels_model();
        let p = panels
            .iter()
            .find(|p| p.id == panel)
            .ok_or_else(|| fail("That panel is no longer there."))?;
        let id = p.fresh_id(&title);
        self.send_ops(vec![Op::AddSection {
            panel,
            page,
            section: sb_panel::Section {
                id,
                title,
                controls: vec![],
            },
            index: None,
        }])
    }

    /// Removes a panel.
    pub fn remove_panel(&self, panel: String) -> Result<(), SwitchboardError> {
        self.send_ops(vec![Op::RemovePanel { panel }])
    }

    /// Undoes the last edit.
    pub fn undo_edit(&self) -> Result<(), SwitchboardError> {
        self.send_msg(Message::Undo)
    }

    /// Redoes the last undone edit.
    pub fn redo_edit(&self) -> Result<(), SwitchboardError> {
        self.send_msg(Message::Redo)
    }

    /// The built-in templates.
    pub fn templates(&self) -> Vec<TemplateInfo> {
        sb_panel::builtin()
            .into_iter()
            .map(|t| TemplateInfo {
                needs: t.args.first().map(|a| a.category.clone()),
                prompt: t.args.first().map(|a| a.prompt.clone()),
                id: t.id,
                name: t.name,
                description: t.description,
            })
            .collect()
    }

    /// Groups in a category, for example every bus, to answer a template's question.
    pub fn groups(&self, device: String, category: String) -> Vec<GroupChoice> {
        self.inner
            .tree(&device)
            .map(|t| {
                t.children(Some(&category))
                    .map(|g| GroupChoice {
                        path: g.path.clone(),
                        name: g.name.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Makes a panel from a template. `choice` answers the template's question, if it has one.
    pub fn add_from_template(
        &self,
        device: String,
        template: String,
        choice: Option<String>,
    ) -> Result<(), SwitchboardError> {
        let t = sb_panel::builtin()
            .into_iter()
            .find(|t| t.id == template)
            .ok_or_else(|| fail(format!("There is no template called {template}.")))?;
        let tree = self
            .inner
            .tree(&device)
            .ok_or_else(|| fail("That device is not available."))?;
        let mut args = HashMap::new();
        if let (Some(a), Some(c)) = (t.args.first(), choice) {
            args.insert(a.name.clone(), c);
        }
        let mut p = sb_panel::instantiate(&t, &tree, &device, &args).map_err(fail)?;
        let existing = self.panels_model();
        let base = p.id.clone();
        let mut n = 2;
        while existing.iter().any(|x| x.id == p.id) {
            p.id = format!("{base}-{n}");
            n += 1;
        }
        self.send_ops(vec![Op::AddPanel { panel: p, index: None }])
    }

    /// Copies the device's automatic pages into a new custom panel.
    pub fn copy_auto_panel(&self, device: String, name: String) -> Result<(), SwitchboardError> {
        let tree = self
            .inner
            .tree(&device)
            .ok_or_else(|| fail("That device is not available."))?;
        let mut p = sb_panel::auto_panel(&tree, &device, &name);
        let existing = self.panels_model();
        let base = p.id.clone();
        let mut n = 2;
        while existing.iter().any(|x| x.id == p.id) {
            p.id = format!("{base}-{n}");
            n += 1;
        }
        self.send_ops(vec![Op::AddPanel { panel: p, index: None }])
    }

    /// Learn mode: the next control moved on the device arrives as `on_learned`.
    pub fn learn(&self, on: bool) -> Result<(), SwitchboardError> {
        self.send_msg(Message::Learn { on })
    }

    /// Performance lock: only `allow` (IDs, or panel:ID) keeps working until unlocked.
    pub fn lock(&self, pin: String, allow: Vec<String>) -> Result<(), SwitchboardError> {
        self.send_msg(Message::Lock { pin, allow })
    }

    /// Unlocks with the PIN. An admin may leave it empty.
    pub fn unlock(&self, pin: String) -> Result<(), SwitchboardError> {
        self.send_msg(Message::Unlock { pin })
    }

    /// Test mode (spec 9.2): actions say what they would do instead of doing it.
    pub fn set_test_mode(&self, on: bool) {
        self.test_mode.store(on, Ordering::Relaxed);
    }

    /// Asks the server for the latest panels.
    pub fn refresh_panels(&self) -> Result<(), SwitchboardError> {
        self.send_msg(Message::ConfigGet)
    }
}

impl SwitchboardClient {
    fn custom_control(&self, c: sb_panel::Control) -> CustomControl {
        let title = c.label.clone().unwrap_or_else(|| {
            c.binding
                .targets
                .first()
                .and_then(|t| Self::split(t))
                .and_then(|(d, p)| {
                    let tree = self.inner.tree(&d)?;
                    tree.param(&p)
                        .map(|x| x.name.clone())
                        .or_else(|| tree.group(&p).map(|g| g.name.clone()))
                })
                .unwrap_or_else(|| c.id.clone())
        });
        let strip = if c.kind == ControlKind::Strip {
            c.binding
                .targets
                .first()
                .and_then(|t| Self::split(t))
                .and_then(|(d, p)| panel::strip_for(&*self.inner.tree(&d)?, &p))
        } else {
            None
        };
        CustomControl {
            id: c.id,
            title,
            kind: kind_text(c.kind).into(),
            targets: c.binding.targets,
            min: c.binding.min,
            max: c.binding.max,
            strip,
        }
    }
}
