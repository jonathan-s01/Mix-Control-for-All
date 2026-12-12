// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! List-based edit operations (spec 9.2). Every operation has an inverse, so every edit can
//! be undone, and a spoken description, so every edit can be confirmed by ear.

use serde::{Deserialize, Serialize};

use crate::model::{Binding, Control, Page, Panel, Section, StepOverride};

/// One edit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum Op {
    AddPanel {
        panel: Panel,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    RemovePanel {
        panel: String,
    },
    RenamePanel {
        panel: String,
        name: String,
    },
    AddPage {
        panel: String,
        page: Page,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    RemovePage {
        panel: String,
        page: String,
    },
    RenamePage {
        panel: String,
        page: String,
        title: String,
    },
    MovePage {
        panel: String,
        page: String,
        to: usize,
    },
    AddSection {
        panel: String,
        page: String,
        section: Section,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    RemoveSection {
        panel: String,
        section: String,
    },
    RenameSection {
        panel: String,
        section: String,
        title: String,
    },
    /// Moves a section within its page, or to another page.
    MoveSection {
        panel: String,
        section: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to_page: Option<String>,
        to: usize,
    },
    AddControl {
        panel: String,
        section: String,
        control: Control,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    RemoveControl {
        panel: String,
        control: String,
    },
    /// Sets or clears (None) a control's label.
    RenameControl {
        panel: String,
        control: String,
        #[serde(default)]
        label: Option<String>,
    },
    /// Moves a control within its section, or to another section.
    MoveControl {
        panel: String,
        control: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to_section: Option<String>,
        to: usize,
    },
    SetBinding {
        panel: String,
        control: String,
        binding: Binding,
    },
    SetStep {
        panel: String,
        control: String,
        #[serde(default)]
        step: Option<StepOverride>,
    },
}

/// The result of applying one operation.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    /// The operation that undoes it.
    pub inverse: Op,
    /// What happened, to speak.
    pub spoken: String,
}

fn panel_mut<'a>(panels: &'a mut [Panel], id: &str) -> Result<&'a mut Panel, String> {
    panels
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or_else(|| format!("There is no panel called {id}."))
}

fn page_index(p: &Panel, id: &str) -> Result<usize, String> {
    p.pages
        .iter()
        .position(|x| x.id == id)
        .ok_or_else(|| format!("There is no page called {id} on {}.", p.name))
}

/// (page index, section index)
fn section_pos(p: &Panel, id: &str) -> Result<(usize, usize), String> {
    for (pi, page) in p.pages.iter().enumerate() {
        if let Some(si) = page.sections.iter().position(|s| s.id == id) {
            return Ok((pi, si));
        }
    }
    Err(format!("There is no section called {id} on {}.", p.name))
}

/// (page index, section index, control index)
fn control_pos(p: &Panel, id: &str) -> Result<(usize, usize, usize), String> {
    for (pi, page) in p.pages.iter().enumerate() {
        for (si, s) in page.sections.iter().enumerate() {
            if let Some(ci) = s.controls.iter().position(|c| c.id == id) {
                return Ok((pi, si, ci));
            }
        }
    }
    Err(format!("There is no control called {id} on {}.", p.name))
}

fn check_new_id(p: &Panel, id: &str) -> Result<(), String> {
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err(format!(
            "{id} is not a valid ID. Use lower-case letters, digits and hyphens."
        ));
    }
    if p.id_in_use(id) {
        return Err(format!("The ID {id} is already used on {}.", p.name));
    }
    Ok(())
}

fn insert_at<T>(v: &mut Vec<T>, index: Option<usize>, item: T) -> usize {
    let i = index.unwrap_or(v.len()).min(v.len());
    v.insert(i, item);
    i
}

/// "first", "2nd" style positions are hard to follow by ear: say "position 3 of 5".
fn position(i: usize, len: usize) -> String {
    format!("position {} of {len}", i + 1)
}

/// Applies one operation to the panel list.
pub fn apply(panels: &mut Vec<Panel>, op: &Op) -> Result<Applied, String> {
    Ok(match op.clone() {
        Op::AddPanel { panel, index } => {
            if panel.id.is_empty() || panels.iter().any(|p| p.id == panel.id) {
                return Err(format!("A panel called {} already exists.", panel.id));
            }
            let spoken = format!("Added panel {}.", panel.name);
            let id = panel.id.clone();
            insert_at(panels, index, panel);
            Applied {
                inverse: Op::RemovePanel { panel: id },
                spoken,
            }
        }
        Op::RemovePanel { panel } => {
            let i = panels
                .iter()
                .position(|p| p.id == panel)
                .ok_or_else(|| format!("There is no panel called {panel}."))?;
            let removed = panels.remove(i);
            Applied {
                spoken: format!("Removed panel {}.", removed.name),
                inverse: Op::AddPanel {
                    panel: removed,
                    index: Some(i),
                },
            }
        }
        Op::RenamePanel { panel, name } => {
            let p = panel_mut(panels, &panel)?;
            let old = std::mem::replace(&mut p.name, name.clone());
            Applied {
                spoken: format!("Renamed panel {old} to {name}."),
                inverse: Op::RenamePanel { panel, name: old },
            }
        }
        Op::AddPage { panel, page, index } => {
            let p = panel_mut(panels, &panel)?;
            check_new_id(p, &page.id)?;
            for s in &page.sections {
                check_new_id(p, &s.id)?;
            }
            let (id, title) = (page.id.clone(), page.title.clone());
            let i = insert_at(&mut p.pages, index, page);
            Applied {
                spoken: format!("Added page {title}, {}.", position(i, p.pages.len())),
                inverse: Op::RemovePage { panel, page: id },
            }
        }
        Op::RemovePage { panel, page } => {
            let p = panel_mut(panels, &panel)?;
            let i = page_index(p, &page)?;
            let removed = p.pages.remove(i);
            Applied {
                spoken: format!("Removed page {}.", removed.title),
                inverse: Op::AddPage {
                    panel,
                    page: removed,
                    index: Some(i),
                },
            }
        }
        Op::RenamePage { panel, page, title } => {
            let p = panel_mut(panels, &panel)?;
            let i = page_index(p, &page)?;
            let old = std::mem::replace(&mut p.pages[i].title, title.clone());
            Applied {
                spoken: format!("Renamed page {old} to {title}."),
                inverse: Op::RenamePage {
                    panel,
                    page,
                    title: old,
                },
            }
        }
        Op::MovePage { panel, page, to } => {
            let p = panel_mut(panels, &panel)?;
            let i = page_index(p, &page)?;
            let item = p.pages.remove(i);
            let title = item.title.clone();
            let j = insert_at(&mut p.pages, Some(to), item);
            Applied {
                spoken: format!("Moved page {title} to {}.", position(j, p.pages.len())),
                inverse: Op::MovePage { panel, page, to: i },
            }
        }
        Op::AddSection {
            panel,
            page,
            section,
            index,
        } => {
            let p = panel_mut(panels, &panel)?;
            check_new_id(p, &section.id)?;
            for c in &section.controls {
                check_new_id(p, &c.id)?;
            }
            let pi = page_index(p, &page)?;
            let (id, title) = (section.id.clone(), section.title.clone());
            let page_title = p.pages[pi].title.clone();
            let i = insert_at(&mut p.pages[pi].sections, index, section);
            Applied {
                spoken: format!(
                    "Added section {title} to {page_title}, {}.",
                    position(i, p.pages[pi].sections.len())
                ),
                inverse: Op::RemoveSection { panel, section: id },
            }
        }
        Op::RemoveSection { panel, section } => {
            let p = panel_mut(panels, &panel)?;
            let (pi, si) = section_pos(p, &section)?;
            let page = p.pages[pi].id.clone();
            let removed = p.pages[pi].sections.remove(si);
            Applied {
                spoken: format!("Removed section {}.", removed.title),
                inverse: Op::AddSection {
                    panel,
                    page,
                    section: removed,
                    index: Some(si),
                },
            }
        }
        Op::RenameSection { panel, section, title } => {
            let p = panel_mut(panels, &panel)?;
            let (pi, si) = section_pos(p, &section)?;
            let old = std::mem::replace(&mut p.pages[pi].sections[si].title, title.clone());
            Applied {
                spoken: format!("Renamed section {old} to {title}."),
                inverse: Op::RenameSection {
                    panel,
                    section,
                    title: old,
                },
            }
        }
        Op::MoveSection {
            panel,
            section,
            to_page,
            to,
        } => {
            let p = panel_mut(panels, &panel)?;
            let (pi, si) = section_pos(p, &section)?;
            let dest = match &to_page {
                Some(id) => page_index(p, id)?,
                None => pi,
            };
            let item = p.pages[pi].sections.remove(si);
            let title = item.title.clone();
            let j = insert_at(&mut p.pages[dest].sections, Some(to), item);
            let spoken = if dest == pi {
                format!(
                    "Moved section {title} to {}.",
                    position(j, p.pages[dest].sections.len())
                )
            } else {
                format!(
                    "Moved section {title} to page {}, {}.",
                    p.pages[dest].title,
                    position(j, p.pages[dest].sections.len())
                )
            };
            Applied {
                spoken,
                inverse: Op::MoveSection {
                    to_page: (dest != pi).then(|| p.pages[pi].id.clone()),
                    panel,
                    section,
                    to: si,
                },
            }
        }
        Op::AddControl {
            panel,
            section,
            control,
            index,
        } => {
            let p = panel_mut(panels, &panel)?;
            check_new_id(p, &control.id)?;
            let (pi, si) = section_pos(p, &section)?;
            let (id, title) = (control.id.clone(), control.title());
            let s = &mut p.pages[pi].sections[si];
            let i = insert_at(&mut s.controls, index, control);
            Applied {
                spoken: format!("Added {title} to {}, {}.", s.title, position(i, s.controls.len())),
                inverse: Op::RemoveControl { panel, control: id },
            }
        }
        Op::RemoveControl { panel, control } => {
            let p = panel_mut(panels, &panel)?;
            let (pi, si, ci) = control_pos(p, &control)?;
            let s = &mut p.pages[pi].sections[si];
            let removed = s.controls.remove(ci);
            Applied {
                spoken: format!("Removed {} from {}.", removed.title(), s.title),
                inverse: Op::AddControl {
                    panel,
                    section: s.id.clone(),
                    control: removed,
                    index: Some(ci),
                },
            }
        }
        Op::RenameControl { panel, control, label } => {
            let p = panel_mut(panels, &panel)?;
            let (pi, si, ci) = control_pos(p, &control)?;
            let c = &mut p.pages[pi].sections[si].controls[ci];
            let old = std::mem::replace(&mut c.label, label.clone());
            let spoken = match &label {
                Some(l) => format!("Renamed to {l}."),
                None => format!("Label cleared. It is called {}.", c.title()),
            };
            Applied {
                spoken,
                inverse: Op::RenameControl {
                    panel,
                    control,
                    label: old,
                },
            }
        }
        Op::MoveControl {
            panel,
            control,
            to_section,
            to,
        } => {
            let p = panel_mut(panels, &panel)?;
            let (pi, si, ci) = control_pos(p, &control)?;
            let (dpi, dsi) = match &to_section {
                Some(id) => section_pos(p, id)?,
                None => (pi, si),
            };
            let from_section = p.pages[pi].sections[si].id.clone();
            let item = p.pages[pi].sections[si].controls.remove(ci);
            let title = item.title();
            let d = &mut p.pages[dpi].sections[dsi];
            let j = insert_at(&mut d.controls, Some(to), item);
            let moved_section = (dpi, dsi) != (pi, si);
            let spoken = if moved_section {
                format!("Moved {title} to {}, {}.", d.title, position(j, d.controls.len()))
            } else {
                format!("Moved {title} to {}.", position(j, d.controls.len()))
            };
            Applied {
                spoken,
                inverse: Op::MoveControl {
                    panel,
                    control,
                    to_section: moved_section.then_some(from_section),
                    to: ci,
                },
            }
        }
        Op::SetBinding {
            panel,
            control,
            binding,
        } => {
            let p = panel_mut(panels, &panel)?;
            let (pi, si, ci) = control_pos(p, &control)?;
            let c = &mut p.pages[pi].sections[si].controls[ci];
            let old = std::mem::replace(&mut c.binding, binding);
            Applied {
                spoken: format!("Changed what {} controls.", c.title()),
                inverse: Op::SetBinding {
                    panel,
                    control,
                    binding: old,
                },
            }
        }
        Op::SetStep { panel, control, step } => {
            let p = panel_mut(panels, &panel)?;
            let (pi, si, ci) = control_pos(p, &control)?;
            let c = &mut p.pages[pi].sections[si].controls[ci];
            let old = std::mem::replace(&mut c.step, step);
            Applied {
                spoken: format!("Changed the step size of {}.", c.title()),
                inverse: Op::SetStep {
                    panel,
                    control,
                    step: old,
                },
            }
        }
    })
}

/// Applies a batch all or nothing. Returns the inverse batch (in undo order) and the spoken
/// descriptions.
pub fn apply_all(panels: &mut Vec<Panel>, ops: &[Op]) -> Result<(Vec<Op>, Vec<String>), String> {
    let mut work = panels.clone();
    let mut inverse = Vec::new();
    let mut spoken = Vec::new();
    for op in ops {
        let a = apply(&mut work, op)?;
        inverse.push(a.inverse);
        spoken.push(a.spoken);
    }
    inverse.reverse();
    *panels = work;
    Ok((inverse, spoken))
}
