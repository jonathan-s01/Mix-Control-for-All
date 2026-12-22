// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! SQ parameter map: model paths, NRPN parameter numbers, value conversion and the tree.
//!
//! Numbers come from the reference tables in the SQ MIDI Protocol document (Issue 5). The
//! tables are regular, so they are computed here and a test checks the documented examples.
//! VERIFY on a real SQ: see spec/verify.md.

use std::collections::{BTreeMap, HashMap};

use sb_model::{
    Danger, Group, GroupKind, ParamDef, ParamKind, ParamTree, Range, Role, Steps, ToggleLabels, Unit, Value,
};

use crate::midi::Nrpn;

/// Lowest fader value the model uses; "minus infinity" on the console maps to this.
pub const MIN_DB: f64 = -90.0;
/// Highest fader value.
pub const MAX_DB: f64 = 10.0;
/// Number of scenes the console can hold.
pub const SCENE_COUNT: u16 = 300;
/// Mono and stereo inputs.
pub const INPUTS: usize = 48;
/// Groups.
pub const GROUPS: usize = 12;
/// FX returns.
pub const FX_RETURNS: usize = 8;
/// Aux (mix) masters.
pub const AUXES: usize = 12;
/// FX sends.
pub const FX_SENDS: usize = 4;
/// Matrices.
pub const MATRICES: usize = 3;
/// DCAs.
pub const DCAS: usize = 8;
/// Mute groups.
pub const MUTE_GROUPS: usize = 8;

/// The console's linear taper: dB and the 14-bit value (coarse times 128 plus fine), from
/// "Example Linear Taper Level Values" in the document. Between the points the value is
/// interpolated; VERIFY the shape between the published points.
const TAPER: &[(f64, u16)] = &[
    (-90.0, 0),
    (-89.0, 4630),
    (-85.0, 5105),
    (-80.0, 5698),
    (-75.0, 6292),
    (-70.0, 6885),
    (-65.0, 7479),
    (-60.0, 8073),
    (-55.0, 8666),
    (-50.0, 9260),
    (-45.0, 9853),
    (-40.0, 10447),
    (-38.0, 10684),
    (-36.0, 10922),
    (-35.0, 11041),
    (-34.0, 11159),
    (-33.0, 11278),
    (-32.0, 11397),
    (-31.0, 11516),
    (-30.0, 11634),
    (-29.0, 11753),
    (-28.0, 11872),
    (-27.0, 11990),
    (-26.0, 12109),
    (-25.0, 12228),
    (-24.0, 12347),
    (-23.0, 12465),
    (-22.0, 12584),
    (-21.0, 12703),
    (-20.0, 12822),
    (-19.0, 12940),
    (-18.0, 13059),
    (-17.0, 13178),
    (-16.0, 13296),
    (-15.0, 13415),
    (-14.0, 13534),
    (-13.0, 13653),
    (-12.0, 13771),
    (-11.0, 13890),
    (-10.0, 14009),
    (-9.0, 14127),
    (-8.0, 14246),
    (-7.0, 14365),
    (-6.0, 14484),
    (-5.0, 14602),
    (-4.0, 14721),
    (-3.0, 14840),
    (-2.0, 14959),
    (-1.0, 15077),
    (0.0, 15196),
    (1.0, 15315),
    (2.0, 15433),
    (3.0, 15552),
    (4.0, 15671),
    (5.0, 15790),
    (6.0, 15908),
    (7.0, 16027),
    (8.0, 16146),
    (9.0, 16264),
    (10.0, 16383),
];

/// Fader dB to the 14-bit value, interpolating between the published points.
pub fn level_to_wire(db: f64) -> u16 {
    if db.is_nan() || db <= MIN_DB {
        return 0;
    }
    if db >= MAX_DB {
        return 16383;
    }
    let i = TAPER.partition_point(|(d, _)| *d <= db).max(1);
    let (d0, v0) = TAPER[i - 1];
    let (d1, v1) = TAPER[i];
    let t = (db - d0) / (d1 - d0);
    (f64::from(v0) + t * (f64::from(v1) - f64::from(v0))).round() as u16
}

/// The 14-bit value to fader dB, rounded to a tenth; zero is "off" (the model floor).
pub fn level_from_wire(v: u16) -> f64 {
    if v == 0 {
        return MIN_DB;
    }
    let v = v.min(16383);
    let i = TAPER.partition_point(|(_, w)| *w <= v).max(1).min(TAPER.len() - 1);
    let (d0, v0) = TAPER[i - 1];
    let (d1, v1) = TAPER[i];
    let t = (f64::from(v) - f64::from(v0)) / (f64::from(v1) - f64::from(v0));
    (((d0 + t * (d1 - d0)) * 10.0).round() / 10.0).clamp(MIN_DB, MAX_DB)
}

/// Pan, -100 to 100, to the 14-bit value (centre is 8191).
pub fn pan_to_wire(p: f64) -> u16 {
    (((p.clamp(-100.0, 100.0) + 100.0) / 200.0) * 16383.0).floor() as u16
}

/// The 14-bit value to pan, rounded to a whole percent.
pub fn pan_from_wire(v: u16) -> f64 {
    ((f64::from(v.min(16383)) / 16383.0) * 200.0 - 100.0).round()
}

/// What a parameter number holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conv {
    /// Level on the linear taper.
    Level,
    /// Mute: 1 is muted.
    Mute,
    /// Pan or balance.
    Pan,
    /// Scene recall (not readable).
    Scene(u16),
}

/// One mapped parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    /// Parameter number; a scene has none and uses 0.
    pub nrpn: Nrpn,
    /// Conversion.
    pub conv: Conv,
}

/// The map and what it needs to build the tree.
#[derive(Debug, Clone)]
pub struct SqMap {
    by_path: HashMap<String, Binding>,
    by_nrpn: HashMap<(u8, u8, bool), String>,
    order: Vec<String>,
    names: BTreeMap<String, String>,
}

/// A 14-bit index counted from MSB 0x40, 0x50 and so on: MSB gets the top bits.
fn at(base_msb: u8, index: usize) -> Nrpn {
    Nrpn {
        msb: base_msb + (index >> 7) as u8,
        lsb: (index & 0x7F) as u8,
    }
}

impl SqMap {
    /// Builds the map.
    pub fn new() -> Self {
        let mut m = Self {
            by_path: HashMap::new(),
            by_nrpn: HashMap::new(),
            order: Vec::new(),
            names: BTreeMap::new(),
        };
        let nrpn = |msb: u8, lsb: usize| Nrpn { msb, lsb: lsb as u8 };
        // Inputs, groups and FX returns have level, mute and pan to LR, and send levels to the auxes.
        for (model, label, count, lr, mute_base) in [
            ("ch", "Input", INPUTS, 0usize, 0usize),
            ("group", "Group", GROUPS, 0x30, 0x30),
            ("fxrtn", "FX return", FX_RETURNS, 0x3C, 0x3C),
        ] {
            for i in 1..=count {
                let g = format!("{model}/{i:02}");
                m.names.insert(g.clone(), format!("{label} {i}"));
                m.add(format!("{g}/fader"), nrpn(0x40, lr + i - 1), Conv::Level);
                m.add(format!("{g}/mute"), nrpn(0x00, mute_base + i - 1), Conv::Mute);
                m.add(format!("{g}/pan"), nrpn(0x50, lr + i - 1), Conv::Pan);
                // Sends to Aux 1 to 12. Inputs and FX returns have a regular table; groups do not.
                let base = match model {
                    "ch" => Some(0x44 + (i - 1) * AUXES),
                    "fxrtn" => Some(0x314 + (i - 1) * AUXES),
                    _ => None,
                };
                if let Some(base) = base {
                    for k in 1..=AUXES {
                        m.add(format!("{g}/send/{k:02}/level"), at(0x40, base + k - 1), Conv::Level);
                    }
                }
            }
        }
        m.names.insert("main/lr".into(), "Main".into());
        m.add("main/lr/fader".into(), nrpn(0x4F, 0), Conv::Level);
        m.add("main/lr/mute".into(), nrpn(0x00, 0x44), Conv::Mute);
        for (model, label, count, mute_base, master_base) in [
            ("aux", "Aux", AUXES, 0x45usize, 0x01usize),
            ("fxsend", "FX send", FX_SENDS, 0x51, 0x0D),
            ("mtx", "Matrix", MATRICES, 0x55, 0x11),
        ] {
            for i in 1..=count {
                let g = format!("{model}/{i:02}");
                m.names.insert(g.clone(), format!("{label} {i}"));
                m.add(format!("{g}/fader"), nrpn(0x4F, master_base + i - 1), Conv::Level);
                m.add(format!("{g}/mute"), nrpn(0x00, mute_base + i - 1), Conv::Mute);
            }
        }
        for i in 1..=DCAS {
            let g = format!("dca/{i:02}");
            m.names.insert(g.clone(), format!("DCA {i}"));
            m.add(format!("{g}/fader"), nrpn(0x4F, 0x20 + i - 1), Conv::Level);
            m.add(format!("{g}/mute"), nrpn(0x02, i - 1), Conv::Mute);
        }
        for i in 1..=MUTE_GROUPS {
            m.add(format!("mutegroup/{i}/mute"), nrpn(0x04, i - 1), Conv::Mute);
        }
        for s in 1..=SCENE_COUNT {
            m.add(format!("scene/{s:03}/recall"), Nrpn { msb: 0, lsb: 0 }, Conv::Scene(s));
        }
        m
    }

    fn add(&mut self, path: String, nrpn: Nrpn, conv: Conv) {
        if !matches!(conv, Conv::Scene(_)) {
            // A level, pan and mute can share a parameter number only if their kinds differ, so
            // the kind is part of the key: mute vs. the other two.
            self.by_nrpn
                .insert((nrpn.msb, nrpn.lsb, conv == Conv::Mute), path.clone());
        }
        self.order.push(path.clone());
        self.by_path.insert(path, Binding { nrpn, conv });
    }

    /// Binding for a model path.
    pub fn by_path(&self, path: &str) -> Option<&Binding> {
        self.by_path.get(path)
    }

    /// Model path for a parameter number reported by the console.
    pub fn path_for(&self, nrpn: Nrpn) -> Option<&str> {
        // Mute tables sit at MSB 00, 02 and 04; levels and pans are 40 and above.
        let mute = matches!(nrpn.msb, 0x00 | 0x02 | 0x04);
        self.by_nrpn.get(&(nrpn.msb, nrpn.lsb, mute)).map(String::as_str)
    }

    /// Bindings in reading order.
    pub fn bindings(&self) -> impl Iterator<Item = (&str, &Binding)> {
        self.order.iter().map(|p| (p.as_str(), &self.by_path[p]))
    }

    /// Builds the parameter tree. The SQ reports no names, so strips are spoken by position.
    pub fn build_tree(&self) -> ParamTree {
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
        for (path, name) in [
            ("ch", "Inputs"),
            ("group", "Groups"),
            ("fxrtn", "FX returns"),
            ("aux", "Auxes"),
            ("fxsend", "FX sends"),
            ("mtx", "Matrices"),
            ("main", "Main"),
            ("dca", "DCAs"),
            ("mutegroup", "Mute groups"),
            ("scene", "Scenes"),
        ] {
            let kind = if path == "scene" {
                GroupKind::SceneList
            } else if path == "main" {
                GroupKind::Main
            } else {
                GroupKind::Device
            };
            group(&mut t, path, name, kind, None);
        }
        let strip_name = |g: &str| self.names.get(g).cloned().unwrap_or_else(|| g.to_string());
        for (path, b) in self.bindings() {
            let (g, leaf) = path.rsplit_once('/').expect("paths have a group");
            let def = if let Some((strip, aux)) = g.split_once("/send/") {
                let aux_name = strip_name(&format!("aux/{aux}"));
                let base = format!("{} send to {}", strip_name(strip), aux_name);
                let parent = strip.split('/').next().unwrap();
                group(&mut t, strip, &strip_name(strip), GroupKind::Channel, Some(parent));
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
                    &format!("Send to {aux_name}"),
                    GroupKind::Device,
                    Some(&format!("{strip}/send")),
                );
                if let Some(gr) = t.group_mut(strip) {
                    gr.roles.insert(Role::Sends, format!("{strip}/send"));
                }
                let mut d = level_def(path, &format!("{base} level"));
                d.tags = vec!["send".into(), "level".into()];
                d
            } else if let Some(n) = g.strip_prefix("mutegroup/") {
                group(
                    &mut t,
                    g,
                    &format!("Mute group {n}"),
                    GroupKind::Device,
                    Some("mutegroup"),
                );
                let mut d = toggle_def(path, &format!("Mute group {n}"), "muted", "unmuted");
                d.tags = vec!["mute".into(), "mutegroup".into()];
                d
            } else if let Some(s) = g.strip_prefix("scene/") {
                let n: u16 = s.parse().unwrap_or(0);
                group(&mut t, g, &format!("Scene {n}"), GroupKind::Device, Some("scene"));
                let mut d = ParamDef::new(path, ParamKind::Trigger, format!("Recall scene {n}"));
                d.dangerous = Danger::Confirm;
                d.tags = vec!["scene".into()];
                d
            } else {
                let parent = g.split('/').next().unwrap();
                let kind = match parent {
                    "dca" => GroupKind::Dca,
                    "main" => GroupKind::Main,
                    "aux" | "fxsend" | "mtx" => GroupKind::Bus,
                    _ => GroupKind::Channel,
                };
                let sname = strip_name(g);
                group(&mut t, g, &sname, kind, Some(parent));
                let mut d = match leaf {
                    "fader" => {
                        let mut d = level_def(path, &format!("{sname} fader"));
                        d.tags = vec!["fader".into()];
                        d
                    }
                    "mute" => {
                        let mut d = toggle_def(path, &format!("{sname} mute"), "muted", "unmuted");
                        d.tags = vec!["mute".into()];
                        if parent == "main" {
                            d.dangerous = Danger::Confirm;
                        }
                        d
                    }
                    _ => {
                        let mut d = ParamDef::new(path, ParamKind::Number, format!("{sname} pan"));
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
                };
                let role = match leaf {
                    "fader" => Role::Fader,
                    "mute" => Role::Mute,
                    _ => Role::Pan,
                };
                if let Some(gr) = t.group_mut(g) {
                    gr.roles.insert(role, path.to_string());
                }
                if parent == "main" {
                    d.tags.push("main".into());
                }
                d
            };
            let _ = b;
            t.add_param(def);
        }
        t
    }
}

impl Default for SqMap {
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

/// The model value for a 14-bit value from the console.
pub fn from_wire(conv: Conv, v: u16) -> Option<Value> {
    Some(match conv {
        Conv::Level => Value::Number(level_from_wire(v)),
        Conv::Mute => Value::Bool(v & 0x7F == 1),
        Conv::Pan => Value::Number(pan_from_wire(v)),
        Conv::Scene(_) => return None,
    })
}

/// The 14-bit value to send for a model value, and the value the console will then hold.
pub fn to_wire(conv: Conv, value: &Value) -> Result<(u16, Value), String> {
    let wrong = || "That value is the wrong type for this parameter.".to_string();
    Ok(match (conv, value) {
        (Conv::Level, Value::Number(db)) => {
            let w = level_to_wire(*db);
            (w, Value::Number(level_from_wire(w)))
        }
        (Conv::Mute, Value::Bool(b)) => (u16::from(*b), Value::Bool(*b)),
        (Conv::Pan, Value::Number(p)) => {
            let p = p.clamp(-100.0, 100.0).round();
            (pan_to_wire(p), Value::Number(pan_from_wire(pan_to_wire(p))))
        }
        _ => return Err(wrong()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(m: &SqMap, path: &str) -> (u8, u8) {
        let b = m.by_path(path).unwrap_or_else(|| panic!("no {path}"));
        (b.nrpn.msb, b.nrpn.lsb)
    }

    #[test]
    fn parameter_numbers_match_the_tables() {
        let m = SqMap::new();
        // Documented examples and table corners.
        assert_eq!(n(&m, "ch/01/fader"), (0x40, 0x00));
        assert_eq!(n(&m, "ch/40/fader"), (0x40, 0x27));
        assert_eq!(n(&m, "ch/48/fader"), (0x40, 0x2F));
        assert_eq!(n(&m, "ch/01/mute"), (0x00, 0x00));
        assert_eq!(n(&m, "ch/48/mute"), (0x00, 0x2F));
        assert_eq!(n(&m, "ch/01/pan"), (0x50, 0x00));
        assert_eq!(n(&m, "group/01/fader"), (0x40, 0x30));
        assert_eq!(n(&m, "group/12/mute"), (0x00, 0x3B));
        assert_eq!(n(&m, "fxrtn/08/fader"), (0x40, 0x43));
        assert_eq!(n(&m, "main/lr/mute"), (0x00, 0x44));
        assert_eq!(n(&m, "main/lr/fader"), (0x4F, 0x00));
        assert_eq!(n(&m, "aux/01/mute"), (0x00, 0x45));
        assert_eq!(n(&m, "aux/12/mute"), (0x00, 0x50));
        assert_eq!(n(&m, "aux/12/fader"), (0x4F, 0x0C));
        assert_eq!(n(&m, "fxsend/04/mute"), (0x00, 0x54));
        assert_eq!(n(&m, "fxsend/01/fader"), (0x4F, 0x0D));
        assert_eq!(n(&m, "mtx/03/mute"), (0x00, 0x57));
        assert_eq!(n(&m, "mtx/03/fader"), (0x4F, 0x13));
        assert_eq!(n(&m, "dca/01/mute"), (0x02, 0x00));
        assert_eq!(n(&m, "dca/08/fader"), (0x4F, 0x27));
        assert_eq!(n(&m, "mutegroup/8/mute"), (0x04, 0x07));
        // Input to Aux sends: Ip40 to Aux5 is 44 1C, Ip1 to Aux1 is 40 44, Ip5 to Aux12 is 40 7F,
        // Ip6 to Aux1 is 41 00, Ip48 to Aux12 is 45 03.
        assert_eq!(n(&m, "ch/40/send/05/level"), (0x44, 0x1C));
        assert_eq!(n(&m, "ch/01/send/01/level"), (0x40, 0x44));
        assert_eq!(n(&m, "ch/05/send/12/level"), (0x40, 0x7F));
        assert_eq!(n(&m, "ch/06/send/01/level"), (0x41, 0x00));
        assert_eq!(n(&m, "ch/48/send/12/level"), (0x45, 0x03));
        // FX returns to Aux: FX1Rtn Aux1 is 46 14, FX8Rtn Aux12 is 46 73.
        assert_eq!(n(&m, "fxrtn/01/send/01/level"), (0x46, 0x14));
        assert_eq!(n(&m, "fxrtn/08/send/12/level"), (0x46, 0x73));
    }

    #[test]
    fn reported_numbers_find_their_parameters() {
        let m = SqMap::new();
        for (path, b) in m.bindings() {
            if matches!(b.conv, Conv::Scene(_)) {
                continue;
            }
            assert_eq!(m.path_for(b.nrpn), Some(path), "{path}");
        }
    }

    #[test]
    fn levels_match_the_published_values() {
        // (dB, coarse, fine) from the table and the document's examples.
        for (db, c, f) in [
            (0.0, 0x76u16, 0x5Cu16),
            (-20.0, 0x64, 0x16),
            (-6.0, 0x71, 0x14),
            (10.0, 0x7F, 0x7F),
            (-60.0, 0x3F, 0x09),
        ] {
            assert_eq!(level_to_wire(db), (c << 7) | f, "{db}");
            assert_eq!(level_from_wire((c << 7) | f), db, "{db}");
        }
        assert_eq!(level_to_wire(-90.0), 0);
        assert_eq!(level_to_wire(-200.0), 0);
        assert_eq!(level_from_wire(0), MIN_DB);
        // Between the published points the value rises steadily and round trips to a tenth.
        let mut last = 0;
        for tenth in -899..=100 {
            let db = f64::from(tenth) / 10.0;
            let w = level_to_wire(db);
            assert!(w >= last, "not monotonic at {db}");
            last = w;
            let back = level_from_wire(w);
            assert!((back - db).abs() <= 0.5, "{db} came back as {back}");
        }
    }

    #[test]
    fn pan_matches_the_published_values() {
        for (p, c, f) in [
            (-100.0, 0x00u16, 0x00u16),
            (0.0, 0x3F, 0x7F),
            (100.0, 0x7F, 0x7F),
            (-50.0, 0x1F, 0x7F),
            (50.0, 0x5F, 0x7F),
        ] {
            assert_eq!(pan_to_wire(p), (c << 7) | f, "{p}");
            assert_eq!(pan_from_wire((c << 7) | f), p, "{p}");
        }
        assert_eq!(pan_from_wire(0x39 << 7 | 0x4B), -10.0);
    }

    #[test]
    fn mute_and_types() {
        assert_eq!(from_wire(Conv::Mute, 1), Some(Value::Bool(true)));
        assert_eq!(from_wire(Conv::Mute, 0), Some(Value::Bool(false)));
        assert_eq!(to_wire(Conv::Mute, &Value::Bool(true)).unwrap().0, 1);
        assert!(to_wire(Conv::Level, &Value::Bool(true)).is_err());
        let (w, held) = to_wire(Conv::Level, &Value::Number(-6.0)).unwrap();
        assert_eq!(held, Value::Number(-6.0));
        assert_eq!(w, (0x71 << 7) | 0x14);
    }

    #[test]
    fn tree_is_complete_and_spoken() {
        let m = SqMap::new();
        let t = m.build_tree();
        assert_eq!(t.param("ch/07/fader").unwrap().name, "Input 7 fader");
        assert_eq!(t.param("main/lr/mute").unwrap().name, "Main mute");
        assert_eq!(
            t.param("ch/01/send/02/level").unwrap().name,
            "Input 1 send to Aux 2 level"
        );
        assert_eq!(t.param("dca/03/fader").unwrap().name, "DCA 3 fader");
        assert!(t.param("scene/300/recall").is_some());
        for d in t.params() {
            assert!(m.by_path(&d.path).is_some(), "unmapped {}", d.path);
        }
        for (p, _) in m.bindings() {
            assert!(t.param(p).is_some(), "not in tree {p}");
        }
    }
}
