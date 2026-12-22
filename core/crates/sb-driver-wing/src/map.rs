// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! WING address map: model paths, OSC addresses, value conversion and the parameter tree.
//!
//! Model paths use two digits (`ch/03`) to look like the other mixers; the console's own
//! addresses are `/ch/3/fdr`. VERIFY every item below on a real console; the node names and
//! ranges come from the published property list for firmware 3.0.x.

use std::collections::{BTreeMap, HashMap};

use rosc::OscType;
use sb_model::{
    Danger, EnumOption, Group, GroupKind, ParamDef, ParamKind, ParamTree, Range, Role, Steps, ToggleLabels, Unit, Value,
};

/// Lowest fader value the model uses; the console's -144 means "off" and maps to this.
pub const MIN_DB: f64 = -90.0;
/// Highest fader value.
pub const MAX_DB: f64 = 10.0;
/// What the console sends for a fader that is all the way off.
pub const WIRE_OFF_DB: f32 = -144.0;
/// Longest channel name.
pub const NAME_MAX_LEN: usize = 16;
/// Number of colours.
pub const COLOR_COUNT: usize = 12;
/// Number of mix buses a channel can send to.
pub const BUS_COUNT: usize = 16;

/// Address that starts the scene action. VERIFY.
pub const SCENE_ACTION: &str = "/$ctl/lib/$action";
/// Address that picks the scene index; 0 means "step from the current one". VERIFY.
pub const SCENE_INDEX: &str = "/$ctl/lib/$actionidx";

/// How a model value maps to OSC arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conv {
    /// Fader in dB, -144 for off.
    Fader,
    /// Int 0/1, model bool as is (mute: 1 is muted; send on; mute group).
    Bool,
    /// Pan, float -100 to 100.
    Pan,
    /// Text.
    Text,
    /// Colour, int 1 to 12.
    Color,
    /// Scene step: sends a string to the scene action address. Not readable.
    SceneStep(&'static str),
}

/// One mapped parameter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    /// Model path.
    pub path: String,
    /// OSC address read and written.
    pub osc: String,
    /// Conversion.
    pub conv: Conv,
}

struct StripType {
    model: &'static str,
    osc: &'static str,
    count: usize,
    label: &'static str,
    category: &'static str,
    kind: GroupKind,
    pan: bool,
    sends: bool,
}

const STRIPS: &[StripType] = &[
    StripType {
        model: "ch",
        osc: "/ch",
        count: 40,
        label: "Channel",
        category: "Input channels",
        kind: GroupKind::Channel,
        pan: true,
        sends: true,
    },
    StripType {
        model: "aux",
        osc: "/aux",
        count: 8,
        label: "Aux",
        category: "Auxes",
        kind: GroupKind::Channel,
        pan: true,
        sends: true,
    },
    StripType {
        model: "bus",
        osc: "/bus",
        count: 16,
        label: "Bus",
        category: "Mix buses",
        kind: GroupKind::Bus,
        pan: true,
        sends: false,
    },
    StripType {
        model: "main",
        osc: "/main",
        count: 4,
        label: "Main",
        category: "Mains",
        kind: GroupKind::Main,
        pan: true,
        sends: false,
    },
    StripType {
        model: "mtx",
        osc: "/mtx",
        count: 8,
        label: "Matrix",
        category: "Matrices",
        kind: GroupKind::Bus,
        pan: true,
        sends: false,
    },
];
const DCA_COUNT: usize = 16;
const MUTE_GROUP_COUNT: usize = 8;

/// The map plus what it needs to build the tree.
#[derive(Debug, Clone)]
pub struct WingMap {
    by_path: HashMap<String, Binding>,
    by_osc: HashMap<String, String>,
    order: Vec<String>,
    default_names: BTreeMap<String, String>,
}

impl WingMap {
    /// Builds the map for any WING (the WING, Compact and Rack share the same tree).
    pub fn new() -> Self {
        let mut m = Self {
            by_path: HashMap::new(),
            by_osc: HashMap::new(),
            order: Vec::new(),
            default_names: BTreeMap::new(),
        };
        for st in STRIPS {
            for i in 1..=st.count {
                let g = format!("{}/{i:02}", st.model);
                let o = format!("{}/{i}", st.osc);
                m.default_names.insert(g.clone(), format!("{} {i}", st.label));
                m.add(format!("{g}/fader"), format!("{o}/fdr"), Conv::Fader);
                m.add(format!("{g}/mute"), format!("{o}/mute"), Conv::Bool);
                if st.pan {
                    m.add(format!("{g}/pan"), format!("{o}/pan"), Conv::Pan);
                }
                m.add(format!("{g}/name"), format!("{o}/name"), Conv::Text);
                m.add(format!("{g}/color"), format!("{o}/col"), Conv::Color);
                if st.sends {
                    for b in 1..=BUS_COUNT {
                        m.add(
                            format!("{g}/send/{b:02}/level"),
                            format!("{o}/send/{b}/lvl"),
                            Conv::Fader,
                        );
                        m.add(format!("{g}/send/{b:02}/on"), format!("{o}/send/{b}/on"), Conv::Bool);
                    }
                }
            }
        }
        for n in 1..=DCA_COUNT {
            let g = format!("dca/{n:02}");
            let o = format!("/dca/{n}");
            m.default_names.insert(g.clone(), format!("DCA {n}"));
            m.add(format!("{g}/fader"), format!("{o}/fdr"), Conv::Fader);
            m.add(format!("{g}/mute"), format!("{o}/mute"), Conv::Bool);
            m.add(format!("{g}/name"), format!("{o}/name"), Conv::Text);
            m.add(format!("{g}/color"), format!("{o}/col"), Conv::Color);
        }
        for n in 1..=MUTE_GROUP_COUNT {
            m.add(format!("mutegroup/{n}/mute"), format!("/mgrp/{n}/mute"), Conv::Bool);
        }
        m.add("scene/next/step".into(), SCENE_ACTION.into(), Conv::SceneStep("GONEXT"));
        m.add(
            "scene/previous/step".into(),
            SCENE_ACTION.into(),
            Conv::SceneStep("GOPREV"),
        );
        m
    }

    fn add(&mut self, path: String, osc: String, conv: Conv) {
        if !matches!(conv, Conv::SceneStep(_)) {
            self.by_osc.insert(osc.clone(), path.clone());
        }
        self.order.push(path.clone());
        self.by_path.insert(path.clone(), Binding { path, osc, conv });
    }

    /// Binding for a model path.
    pub fn by_path(&self, path: &str) -> Option<&Binding> {
        self.by_path.get(path)
    }

    /// Model path for an OSC address.
    pub fn path_for_osc(&self, osc: &str) -> Option<&str> {
        self.by_osc.get(osc).map(String::as_str)
    }

    /// Bindings in reading order.
    pub fn bindings(&self) -> impl Iterator<Item = &Binding> {
        self.order.iter().map(|p| &self.by_path[p])
    }

    /// Builds the parameter tree. `names` holds console names by strip group path.
    pub fn build_tree(&self, names: &HashMap<String, String>) -> ParamTree {
        let strip_name = |g: &str| -> String {
            match names.get(g) {
                Some(n) if !n.trim().is_empty() => n.trim().to_string(),
                _ => self.default_names.get(g).cloned().unwrap_or_else(|| g.to_string()),
            }
        };
        let mut t = ParamTree::new();
        let group = |t: &mut ParamTree, path: &str, name: &str, kind: GroupKind, parent: Option<&str>| {
            if t.group(path).is_none() {
                t.add_group(Group {
                    path: path.into(),
                    name: name.into(),
                    kind,
                    parent: parent.map(Into::into),
                    roles: BTreeMap::new(),
                });
            }
        };
        for st in STRIPS {
            group(&mut t, st.model, st.category, GroupKind::Device, None);
        }
        group(&mut t, "dca", "DCAs", GroupKind::Device, None);
        group(&mut t, "mutegroup", "Mute groups", GroupKind::Device, None);
        group(&mut t, "scene", "Scenes", GroupKind::SceneList, None);

        for b in self.bindings() {
            let (g, leaf) = b.path.rsplit_once('/').expect("paths have a group");
            let def = if let Some((strip, bus)) = g.split_once("/send/") {
                let bus_name = strip_name(&format!("bus/{bus}"));
                let base = format!("{} send to {}", strip_name(strip), bus_name);
                let strip_kind = STRIPS.iter().find(|s| strip.starts_with(s.model)).map(|s| s.kind);
                group(
                    &mut t,
                    strip,
                    &strip_name(strip),
                    strip_kind.unwrap_or(GroupKind::Channel),
                    Some(strip.split('/').next().unwrap()),
                );
                group(
                    &mut t,
                    &format!("{strip}/send"),
                    "Sends",
                    GroupKind::Device,
                    Some(strip),
                );
                group(
                    &mut t,
                    g,
                    &format!("Send to {bus_name}"),
                    GroupKind::Device,
                    Some(&format!("{strip}/send")),
                );
                if let Some(gr) = t.group_mut(strip) {
                    gr.roles.insert(Role::Sends, format!("{strip}/send"));
                }
                let mut d;
                if leaf == "level" {
                    d = level_def(&b.path, &format!("{base} level"));
                    d.tags = vec!["send".into(), "level".into()];
                } else {
                    d = toggle_def(&b.path, &base, "send on", "send off");
                    d.tags = vec!["send".into()];
                }
                d
            } else if let Some(n) = g.strip_prefix("mutegroup/") {
                group(
                    &mut t,
                    g,
                    &format!("Mute group {n}"),
                    GroupKind::Device,
                    Some("mutegroup"),
                );
                let mut d = toggle_def(&b.path, &format!("Mute group {n}"), "muted", "unmuted");
                d.tags = vec!["mute".into(), "mutegroup".into()];
                d
            } else if let Some(which) = g.strip_prefix("scene/") {
                group(&mut t, g, &format!("Scene {which}"), GroupKind::Device, Some("scene"));
                let mut d = ParamDef::new(&b.path, ParamKind::Trigger, format!("Recall the {which} scene"));
                d.dangerous = Danger::Confirm;
                d.tags = vec!["scene".into()];
                d
            } else {
                let parent = g.split('/').next().unwrap();
                let kind = if parent == "dca" {
                    GroupKind::Dca
                } else {
                    STRIPS
                        .iter()
                        .find(|s| s.model == parent)
                        .map_or(GroupKind::Device, |s| s.kind)
                };
                let sname = strip_name(g);
                group(&mut t, g, &sname, kind, Some(parent));
                let mut d = match leaf {
                    "fader" => {
                        let mut d = level_def(&b.path, &format!("{sname} fader"));
                        d.tags = vec!["fader".into()];
                        d
                    }
                    "mute" => {
                        let mut d = toggle_def(&b.path, &format!("{sname} mute"), "muted", "unmuted");
                        d.tags = vec!["mute".into()];
                        if parent == "main" {
                            d.dangerous = Danger::Confirm;
                        }
                        d
                    }
                    "pan" => {
                        let mut d = ParamDef::new(&b.path, ParamKind::Number, format!("{sname} pan"));
                        d.unit = Unit::Pan;
                        d.range = Some(Range {
                            min: -100.0,
                            max: 100.0,
                        });
                        d.steps = Some(Steps {
                            fine: 2.0,
                            coarse: 10.0,
                        });
                        d.tags = vec!["pan".into()];
                        d
                    }
                    "name" => {
                        let mut d = ParamDef::new(&b.path, ParamKind::Text, format!("{sname} name"));
                        d.max_len = Some(NAME_MAX_LEN);
                        d
                    }
                    _ => {
                        let mut d = ParamDef::new(&b.path, ParamKind::Color, format!("{sname} colour"));
                        d.options = (1..=COLOR_COUNT)
                            .map(|i| EnumOption {
                                key: format!("c{i}"),
                                label: format!("colour {i}"),
                            })
                            .collect();
                        d
                    }
                };
                let role = match leaf {
                    "fader" => Some(Role::Fader),
                    "mute" => Some(Role::Mute),
                    "pan" => Some(Role::Pan),
                    "name" => Some(Role::Name),
                    "color" => Some(Role::Color),
                    _ => None,
                };
                if let (Some(role), Some(gr)) = (role, t.group_mut(g)) {
                    gr.roles.insert(role, b.path.clone());
                }
                if parent == "main" {
                    d.tags.push("main".into());
                }
                d
            };
            t.add_param(def);
        }
        t
    }
}

impl Default for WingMap {
    fn default() -> Self {
        Self::new()
    }
}

fn level_def(path: &str, name: &str) -> ParamDef {
    let mut d = ParamDef::new(path, ParamKind::Level, name);
    d.unit = Unit::Db;
    d.range = Some(Range {
        min: MIN_DB,
        max: MAX_DB,
    });
    d.has_off = true;
    d
}

fn toggle_def(path: &str, name: &str, on: &str, off: &str) -> ParamDef {
    let mut d = ParamDef::new(path, ParamKind::Toggle, name);
    d.toggle_labels = Some(ToggleLabels {
        on: on.into(),
        off: off.into(),
    });
    d
}

/// The number in a reply or event. A query reply is text, raw 0 to 1, then the real value
/// (`,sff` or `,sfi`), so the last number wins; an event carries just the real value.
fn last_number(args: &[OscType]) -> Option<f64> {
    args.iter().rev().find_map(|a| match a {
        OscType::Float(f) => Some(f64::from(*f)),
        OscType::Double(d) => Some(*d),
        OscType::Int(i) => Some(f64::from(*i)),
        _ => None,
    })
}

/// Fader dB from the console to the model: anything at or below the model floor is "off".
pub fn db_from_wire(db: f64) -> f64 {
    if db.is_nan() || db <= MIN_DB {
        MIN_DB
    } else {
        // One decimal: the console sends floats that print as -2.0000001.
        ((db.min(MAX_DB)) * 10.0).round() / 10.0
    }
}

/// Converts OSC arguments from the console to a model value.
pub fn from_osc(conv: Conv, args: &[OscType]) -> Option<Value> {
    Some(match conv {
        Conv::Fader => Value::Number(db_from_wire(last_number(args)?)),
        Conv::Bool => Value::Bool(last_number(args)?.round() as i64 != 0),
        Conv::Pan => Value::Number(last_number(args)?.clamp(-100.0, 100.0).round()),
        Conv::Text => match args.first()? {
            OscType::String(s) => Value::Text(s.clone()),
            _ => return None,
        },
        Conv::Color => {
            let i = last_number(args)?.round() as i64;
            if !(1..=COLOR_COUNT as i64).contains(&i) {
                return None;
            }
            Value::Enum(format!("c{i}"))
        }
        Conv::SceneStep(_) => return None,
    })
}

/// Converts a model value to OSC arguments, and returns the value the console will hold.
pub fn to_osc(conv: Conv, value: &Value) -> Result<(Vec<OscType>, Value), String> {
    let wrong = || "That value is the wrong type for this parameter.".to_string();
    Ok(match (conv, value) {
        (Conv::Fader, Value::Number(db)) => {
            let held = db_from_wire(*db);
            let wire = if held <= MIN_DB { WIRE_OFF_DB } else { held as f32 };
            (vec![OscType::Float(wire)], Value::Number(held))
        }
        (Conv::Bool, Value::Bool(b)) => (vec![OscType::Int(i32::from(*b))], Value::Bool(*b)),
        (Conv::Pan, Value::Number(p)) => {
            let p = p.clamp(-100.0, 100.0).round();
            (vec![OscType::Float(p as f32)], Value::Number(p))
        }
        (Conv::Text, Value::Text(s)) => {
            let s: String = s.chars().take(NAME_MAX_LEN).collect();
            (vec![OscType::String(s.clone())], Value::Text(s))
        }
        (Conv::Color, Value::Enum(k)) => {
            let i: i32 = k
                .strip_prefix('c')
                .and_then(|n| n.parse().ok())
                .filter(|n| (1..=COLOR_COUNT as i32).contains(n))
                .ok_or_else(wrong)?;
            (vec![OscType::Int(i)], value.clone())
        }
        _ => return Err(wrong()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_match_the_published_examples() {
        let m = WingMap::new();
        assert_eq!(m.by_path("ch/01/fader").unwrap().osc, "/ch/1/fdr");
        assert_eq!(m.by_path("ch/01/mute").unwrap().osc, "/ch/1/mute");
        assert_eq!(m.by_path("ch/40/fader").unwrap().osc, "/ch/40/fdr");
        assert!(m.by_path("ch/41/fader").is_none());
        assert_eq!(m.by_path("bus/16/mute").unwrap().osc, "/bus/16/mute");
        assert_eq!(m.by_path("main/04/pan").unwrap().osc, "/main/4/pan");
        assert_eq!(m.by_path("ch/02/send/03/level").unwrap().osc, "/ch/2/send/3/lvl");
        assert_eq!(m.by_path("dca/16/fader").unwrap().osc, "/dca/16/fdr");
        assert_eq!(m.by_path("mutegroup/8/mute").unwrap().osc, "/mgrp/8/mute");
        assert!(m.by_path("dca/01/pan").is_none());
    }

    #[test]
    fn every_osc_address_round_trips() {
        let m = WingMap::new();
        for b in m.bindings() {
            if matches!(b.conv, Conv::SceneStep(_)) {
                continue;
            }
            assert_eq!(m.path_for_osc(&b.osc), Some(b.path.as_str()));
        }
    }

    #[test]
    fn fader_off_and_range() {
        // Published example: /ch/1/fdr replies text, raw 0, and -144 for minus infinity.
        let reply = [
            OscType::String("-oo".into()),
            OscType::Float(0.0),
            OscType::Float(-144.0),
        ];
        assert_eq!(from_osc(Conv::Fader, &reply), Some(Value::Number(MIN_DB)));
        let reply = [
            OscType::String("-2.0".into()),
            OscType::Float(0.7),
            OscType::Float(-2.0),
        ];
        assert_eq!(from_osc(Conv::Fader, &reply), Some(Value::Number(-2.0)));
        // An event carries only the value.
        assert_eq!(from_osc(Conv::Fader, &[OscType::Float(3.0)]), Some(Value::Number(3.0)));
        let (args, held) = to_osc(Conv::Fader, &Value::Number(-120.0)).unwrap();
        assert_eq!(args, vec![OscType::Float(WIRE_OFF_DB)]);
        assert_eq!(held, Value::Number(MIN_DB));
        let (args, held) = to_osc(Conv::Fader, &Value::Number(15.0)).unwrap();
        assert_eq!(args, vec![OscType::Float(10.0)]);
        assert_eq!(held, Value::Number(10.0));
    }

    #[test]
    fn mute_pan_name_colour() {
        let reply = [OscType::String("1".into()), OscType::Float(1.0), OscType::Int(1)];
        assert_eq!(from_osc(Conv::Bool, &reply), Some(Value::Bool(true)));
        assert_eq!(
            from_osc(Conv::Pan, &[OscType::Float(-33.4)]),
            Some(Value::Number(-33.0))
        );
        assert_eq!(
            from_osc(Conv::Text, &[OscType::String("Vox".into())]),
            Some(Value::Text("Vox".into()))
        );
        assert_eq!(
            from_osc(Conv::Color, &[OscType::Int(3)]),
            Some(Value::Enum("c3".into()))
        );
        assert_eq!(from_osc(Conv::Color, &[OscType::Int(0)]), None);
        let (args, _) = to_osc(Conv::Color, &Value::Enum("c12".into())).unwrap();
        assert_eq!(args, vec![OscType::Int(12)]);
        assert!(to_osc(Conv::Color, &Value::Enum("c13".into())).is_err());
        let (args, held) = to_osc(Conv::Text, &Value::Text("A very long channel name".into())).unwrap();
        assert_eq!(held, Value::Text("A very long cha".to_string() + "n"));
        assert_eq!(args.len(), 1);
    }

    #[test]
    fn tree_is_complete_and_spoken() {
        let m = WingMap::new();
        let mut names = HashMap::new();
        names.insert("ch/03".to_string(), "Kick".to_string());
        let t = m.build_tree(&names);
        assert_eq!(t.param("ch/03/fader").unwrap().name, "Kick fader");
        assert_eq!(t.param("ch/04/mute").unwrap().name, "Channel 4 mute");
        assert_eq!(
            t.param("ch/01/send/02/level").unwrap().name,
            "Channel 1 send to Bus 2 level"
        );
        assert_eq!(t.param("dca/05/fader").unwrap().name, "DCA 5 fader");
        assert!(t.param("scene/next/step").is_some());
        for d in t.params() {
            assert!(m.by_path(&d.path).is_some(), "unmapped {}", d.path);
        }
        for b in m.bindings() {
            assert!(t.param(&b.path).is_some(), "not in tree {}", b.path);
        }
    }
}
