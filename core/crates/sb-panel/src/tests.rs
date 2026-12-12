// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

use std::collections::HashMap;

use sb_driver_x32::map::AddressMap;
use sb_model::ParamTree;

use super::*;

fn tree() -> ParamTree {
    AddressMap::v1().build_tree(&HashMap::from([("ch/01".to_string(), "Vocal 1".to_string())]))
}

fn empty_panel() -> Vec<Panel> {
    vec![Panel {
        id: "band".into(),
        name: "Band".into(),
        pages: vec![Page {
            id: "main".into(),
            title: "Main".into(),
            sections: vec![Section {
                id: "vocals".into(),
                title: "Vocals".into(),
                controls: vec![],
            }],
        }],
    }]
}

#[test]
fn edits_speak_and_undo() {
    let mut panels = empty_panel();
    let mut h = History::default();
    let c = h
        .edit(
            &mut panels,
            vec![Op::AddControl {
                panel: "band".into(),
                section: "vocals".into(),
                control: Control::new("vocal-1", ControlKind::Fader, "x32-main:ch/01/fader"),
                index: None,
            }],
        )
        .unwrap();
    assert_eq!(c.spoken, "Added x32-main:ch/01/fader to Vocals, position 1 of 1.");
    let c = h
        .edit(
            &mut panels,
            vec![
                Op::RenameControl {
                    panel: "band".into(),
                    control: "vocal-1".into(),
                    label: Some("Lead vocal".into()),
                },
                Op::AddSection {
                    panel: "band".into(),
                    page: "main".into(),
                    section: Section {
                        id: "vocal-1".into(),
                        title: "Band".into(),
                        controls: vec![],
                    },
                    index: None,
                },
            ],
        )
        .unwrap_err();
    assert_eq!(
        c, "The ID vocal-1 is already used on Band.",
        "IDs are unique; the batch is all or nothing"
    );
    assert_eq!(panels[0].control("vocal-1").unwrap().1.label, None);

    h.edit(
        &mut panels,
        vec![Op::RenameControl {
            panel: "band".into(),
            control: "vocal-1".into(),
            label: Some("Lead vocal".into()),
        }],
    )
    .unwrap();
    let before = panels.clone();
    let c = h
        .edit(
            &mut panels,
            vec![Op::AddSection {
                panel: "band".into(),
                page: "main".into(),
                section: Section {
                    id: "drums".into(),
                    title: "Drums".into(),
                    controls: vec![],
                },
                index: Some(0),
            }],
        )
        .unwrap();
    assert_eq!(c.spoken, "Added section Drums to Main, position 1 of 2.");
    let c = h
        .edit(
            &mut panels,
            vec![Op::MoveControl {
                panel: "band".into(),
                control: "vocal-1".into(),
                to_section: Some("drums".into()),
                to: 0,
            }],
        )
        .unwrap();
    assert_eq!(c.spoken, "Moved Lead vocal to Drums, position 1 of 1.");
    assert_eq!(
        h.undo(&mut panels).unwrap().spoken,
        "Undone. Moved Lead vocal to Vocals, position 1 of 1."
    );
    assert_eq!(h.undo(&mut panels).unwrap().spoken, "Undone. Removed section Drums.");
    assert_eq!(panels, before);
    assert_eq!(
        h.redo(&mut panels).unwrap().spoken,
        "Redone. Added section Drums to Main, position 1 of 2."
    );
    assert_eq!(
        h.redo(&mut panels).unwrap().spoken,
        "Redone. Moved Lead vocal to Drums, position 1 of 1."
    );
    assert_eq!(h.redo(&mut panels).unwrap_err(), "There is nothing to redo.");
    // Undo everything returns to the start.
    while h.undo(&mut panels).is_ok() {}
    assert_eq!(panels, empty_panel());
}

#[test]
fn every_op_round_trips_through_json_and_inverts() {
    let mut panels = empty_panel();
    let ops = vec![
        Op::AddPage {
            panel: "band".into(),
            page: Page {
                id: "fx".into(),
                title: "Effects".into(),
                sections: vec![],
            },
            index: None,
        },
        Op::RenamePage {
            panel: "band".into(),
            page: "fx".into(),
            title: "FX".into(),
        },
        Op::MovePage {
            panel: "band".into(),
            page: "fx".into(),
            to: 0,
        },
        Op::MoveSection {
            panel: "band".into(),
            section: "vocals".into(),
            to_page: Some("fx".into()),
            to: 0,
        },
        Op::RenameSection {
            panel: "band".into(),
            section: "vocals".into(),
            title: "Singers".into(),
        },
        Op::AddControl {
            panel: "band".into(),
            section: "vocals".into(),
            control: Control::new("m", ControlKind::Toggle, "x32-main:ch/01/mute"),
            index: None,
        },
        Op::SetBinding {
            panel: "band".into(),
            control: "m".into(),
            binding: Binding {
                targets: vec!["x32-main:ch/01/mute".into(), "x32-main:ch/02/mute".into()],
                ..Default::default()
            },
        },
        Op::SetStep {
            panel: "band".into(),
            control: "m".into(),
            step: Some(StepOverride {
                fine: Some(1.0),
                coarse: None,
            }),
        },
        Op::RenamePanel {
            panel: "band".into(),
            name: "The band".into(),
        },
        Op::RemoveControl {
            panel: "band".into(),
            control: "m".into(),
        },
        Op::RemovePage {
            panel: "band".into(),
            page: "main".into(),
        },
        Op::RemovePanel { panel: "band".into() },
    ];
    let text = serde_json::to_string(&ops).unwrap();
    let back: Vec<Op> = serde_json::from_str(&text).unwrap();
    assert_eq!(back, ops);
    assert!(text.contains(r#""op":"move_section""#));
    let (inverse, spoken) = apply_all(&mut panels, &ops).unwrap();
    assert!(panels.is_empty());
    assert_eq!(spoken.last().unwrap(), "Removed panel The band.");
    apply_all(&mut panels, &inverse).unwrap();
    assert_eq!(panels, empty_panel());
}

#[test]
fn history_trims_to_200_operations() {
    let mut panels = empty_panel();
    let mut h = History::default();
    for i in 0..250 {
        h.edit(
            &mut panels,
            vec![Op::RenamePanel {
                panel: "band".into(),
                name: format!("Band {i}"),
            }],
        )
        .unwrap();
    }
    assert_eq!(h.trimmed().done.len(), HISTORY_KEPT);
    assert_eq!(h.done.len(), 250, "unlimited within a session");
}

#[test]
fn templates_adapt_to_the_device() {
    let t = tree();
    let all = builtin();
    assert_eq!(all.len(), 3);
    let mm = all.iter().find(|x| x.id == "monitor-mix").unwrap();
    assert_eq!(
        instantiate(mm, &t, "x32-main", &HashMap::new()).unwrap_err(),
        "Monitor mix for one musician Which bus is this musician's monitor?"
    );
    let p = instantiate(
        mm,
        &t,
        "x32-main",
        &HashMap::from([("bus".to_string(), "bus/03".to_string())]),
    )
    .unwrap();
    assert_eq!(p.name, "Bus 3 monitor mix");
    assert_eq!(p.id, "bus-3-monitor-mix");
    let sends = &p.pages[0].sections[1];
    assert_eq!(sends.controls.len(), 2 * (32 + 8 + 8));
    assert_eq!(sends.controls[0].label.as_deref(), Some("Vocal 1"));
    assert_eq!(sends.controls[0].binding.targets, vec!["x32-main:ch/01/send/03/level"]);
    assert_eq!(
        p.pages[0].sections[0].controls[0].binding.targets,
        vec!["x32-main:bus/03"]
    );
    let ids: Vec<_> = p.pages[0]
        .sections
        .iter()
        .flat_map(|s| &s.controls)
        .map(|c| c.id.clone())
        .collect();
    let mut dedup = ids.clone();
    dedup.sort();
    dedup.dedup();
    assert_eq!(ids.len(), dedup.len(), "control IDs are unique");

    let mr = all.iter().find(|x| x.id == "meeting-room").unwrap();
    let p = instantiate(mr, &t, "x32-main", &HashMap::new()).unwrap();
    let mics = &p.pages[0].sections[1];
    assert_eq!(mics.controls.len(), 16);
    assert_eq!(mics.controls[0].binding.max, Some(0.0));

    let foh = all.iter().find(|x| x.id == "front-of-house").unwrap();
    let p = instantiate(foh, &t, "x32-main", &HashMap::new()).unwrap();
    assert_eq!(p.pages.len(), 3);
    assert_eq!(p.pages[0].sections[1].controls.len(), 8, "DCAs");
    assert_eq!(p.pages[0].sections[2].controls.len(), 6, "mute groups");
    // Every template's panel survives the edit model: adding it is one undoable op.
    let mut panels = vec![];
    let mut h = History::default();
    h.edit(&mut panels, vec![Op::AddPanel { panel: p, index: None }])
        .unwrap();
    h.undo(&mut panels).unwrap();
    assert!(panels.is_empty());
}

#[test]
fn auto_panel_copy() {
    let p = auto_panel(&tree(), "x32-main", "My desk");
    assert_eq!(p.id, "my-desk");
    let titles: Vec<_> = p.pages.iter().map(|x| x.title.as_str()).collect();
    assert!(titles.contains(&"Input channels"), "{titles:?}");
    assert_eq!(titles.last(), Some(&"Scenes"));
    let inputs = p.pages.iter().find(|x| x.title == "Input channels").unwrap();
    assert_eq!(inputs.sections[0].controls.len(), 32);
    assert_eq!(inputs.sections[0].controls[0].id, "vocal-1");
    assert_eq!(inputs.sections[0].controls[0].kind, ControlKind::Strip);
}

#[test]
fn slugs() {
    assert_eq!(slug("Bus 3 monitor mix"), "bus-3-monitor-mix");
    assert_eq!(slug("  Ä!! "), "item");
}
