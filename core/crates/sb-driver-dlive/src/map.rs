// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! dLive parameter map: model paths, MIDI channel and channel numbers, value conversion and the
//! tree. Numbers come from the "Channel Selection" and reference tables of the dLive MIDI Over
//! TCP Protocol V1.9. Mono channels only. VERIFY on a real dLive: see spec/verify.md.

use std::collections::{BTreeMap, HashMap};

use sb_model::{
    Danger, Group, GroupKind, ParamDef, ParamKind, ParamTree, Range, Role, Steps, ToggleLabels, Unit, Value,
};

/// Lowest fader value the model uses; "minus infinity" maps to this.
pub const MIN_DB: f64 = -90.0;
/// Highest fader value.
pub const MAX_DB: f64 = 10.0;
/// Scenes the console holds (4 banks of 128, up to 500).
pub const SCENE_COUNT: u16 = 500;
/// Longest name sent. VERIFY: the document does not give a limit.
pub const NAME_MAX_LEN: usize = 8;

/// How many of each strip to expose. The console's counts depend on its configuration and
/// cannot be read over MIDI, so they are chosen here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    /// Mono inputs, up to 128.
    pub inputs: u8,
    /// Mono groups, up to 62.
    pub groups: u8,
    /// Mono auxes, up to 62.
    pub auxes: u8,
    /// Mono matrices, up to 62.
    pub matrices: u8,
    /// Main masters, up to 6.
    pub mains: u8,
    /// DCAs, up to 24.
    pub dcas: u8,
    /// Mute groups, up to 8.
    pub mute_groups: u8,
    /// Scenes with a recall action, up to 500.
    pub scenes: u16,
    /// Inputs that get send controls to the auxes (the sends grow as inputs times auxes).
    pub send_inputs: u8,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            inputs: 48,
            groups: 8,
            auxes: 12,
            matrices: 6,
            mains: 3,
            dcas: 24,
            mute_groups: 8,
            scenes: SCENE_COUNT,
            send_inputs: 48,
        }
    }
}

/// Fader values from the table in the document: dB and the 7-bit value, 2 steps per dB.
/// +10 dB is 127, 0 dB is 107, -45 dB is 17, and minus infinity is 0. The document lists +5 dB
/// as hex 74 and decimal 117 (which are different); 117 fits the 2 steps per dB pattern.
pub fn db_to_wire(db: f64) -> u8 {
    if db <= MIN_DB {
        return 0;
    }
    let v = if db >= -45.0 {
        107.0 + db * 2.0
    } else {
        // Between -45 dB (17) and minus infinity (0): VERIFY the real shape.
        17.0 - (-45.0 - db) * 17.0 / 45.0
    };
    v.round().clamp(0.0, 127.0) as u8
}

/// The model value for a fader value from the console.
pub fn db_from_wire(v: u8) -> f64 {
    let v = f64::from(v.min(127));
    if v == 0.0 {
        MIN_DB
    } else if v >= 17.0 {
        (v - 107.0) / 2.0
    } else {
        -45.0 - (17.0 - v) * 45.0 / 17.0
    }
}

/// What a binding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Fader level.
    Fader,
    /// Mute.
    Mute,
    /// Name.
    Name,
    /// Send level to an aux.
    SendLevel,
    /// Send on to an aux.
    SendOn,
    /// Scene recall.
    Scene(u16),
}

/// One parameter's place on the console.
#[derive(Debug, Clone)]
pub struct Binding {
    /// What it is.
    pub kind: Kind,
    /// MIDI channel as an offset from the base channel.
    pub midi: u8,
    /// Channel number.
    pub ch: u8,
    /// For sends, the destination as (MIDI offset, channel number).
    pub to: Option<(u8, u8)>,
}

type AddrKey = (u8, u8, Option<(u8, u8)>, u8);

/// The map from model paths to console addresses.
#[derive(Debug, Clone)]
pub struct DliveMap {
    by_path: BTreeMap<String, Binding>,
    by_addr: HashMap<AddrKey, String>,
}

fn tag(k: Kind) -> u8 {
    match k {
        Kind::Fader => 0,
        Kind::Mute => 1,
        Kind::Name => 2,
        Kind::SendLevel => 3,
        Kind::SendOn => 4,
        Kind::Scene(_) => 5,
    }
}

fn pad(n: usize) -> String {
    format!("{n:02}")
}

impl DliveMap {
    /// Builds the map for a layout.
    pub fn new(layout: Layout) -> Self {
        let mut m = Self {
            by_path: BTreeMap::new(),
            by_addr: HashMap::new(),
        };
        let l = layout;
        // (group, MIDI offset, first channel number, count)
        let strips: [(&str, u8, u8, u8); 6] = [
            ("ch", 0, 0x00, l.inputs.min(128)),
            ("group", 1, 0x00, l.groups.min(62)),
            ("aux", 2, 0x00, l.auxes.min(62)),
            ("mtx", 3, 0x00, l.matrices.min(62)),
            ("main", 4, 0x30, l.mains.min(6)),
            ("dca", 4, 0x36, l.dcas.min(24)),
        ];
        for (g, midi, first, count) in strips {
            for i in 0..count {
                let ch = first + i;
                let p = format!("{g}/{}", pad(usize::from(i) + 1));
                m.add(format!("{p}/fader"), Kind::Fader, midi, ch, None);
                m.add(format!("{p}/mute"), Kind::Mute, midi, ch, None);
                m.add(format!("{p}/name"), Kind::Name, midi, ch, None);
            }
        }
        for i in 0..l.mute_groups.min(8) {
            m.add(format!("mutegroup/{}/mute", i + 1), Kind::Mute, 4, 0x4E + i, None);
        }
        for i in 0..l.send_inputs.min(l.inputs).min(128) {
            for a in 0..l.auxes.min(62) {
                let p = format!("ch/{}/send/{}", pad(usize::from(i) + 1), pad(usize::from(a) + 1));
                m.add(format!("{p}/level"), Kind::SendLevel, 0, i, Some((2, a)));
                m.add(format!("{p}/on"), Kind::SendOn, 0, i, Some((2, a)));
            }
        }
        for s in 1..=l.scenes.min(SCENE_COUNT) {
            m.add(format!("scene/{s:03}/recall"), Kind::Scene(s), 0, 0, None);
        }
        m
    }

    fn add(&mut self, path: String, kind: Kind, midi: u8, ch: u8, to: Option<(u8, u8)>) {
        self.by_addr.insert((midi, ch, to, tag(kind)), path.clone());
        self.by_path.insert(path, Binding { kind, midi, ch, to });
    }

    /// The binding for a path.
    pub fn by_path(&self, path: &str) -> Option<&Binding> {
        self.by_path.get(path)
    }

    /// Every binding.
    pub fn bindings(&self) -> impl Iterator<Item = (&str, &Binding)> {
        self.by_path.iter().map(|(p, b)| (p.as_str(), b))
    }

    /// The path for something the console reported.
    pub fn path_for(&self, midi_off: u8, ch: u8, to: Option<(u8, u8)>, kind: Kind) -> Option<&str> {
        self.by_addr.get(&(midi_off, ch, to, tag(kind))).map(String::as_str)
    }

    /// Builds the tree. `names` maps a strip group path to its current console name.
    pub fn build_tree(&self, names: &HashMap<String, String>) -> ParamTree {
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
        for (path, name, kind) in [
            ("ch", "Inputs", GroupKind::Device),
            ("group", "Groups", GroupKind::Device),
            ("aux", "Auxes", GroupKind::Device),
            ("mtx", "Matrices", GroupKind::Device),
            ("main", "Main", GroupKind::Main),
            ("dca", "DCAs", GroupKind::Device),
            ("mutegroup", "Mute groups", GroupKind::Device),
            ("scene", "Scenes", GroupKind::SceneList),
        ] {
            group(&mut t, path, name, kind, None);
        }
        let default_name = |g: &str| -> String {
            let (kind, n) = g.split_once('/').unwrap_or((g, ""));
            let n = n.trim_start_matches('0');
            let label = match kind {
                "ch" => "Input",
                "group" => "Group",
                "aux" => "Aux",
                "mtx" => "Matrix",
                "main" => "Main",
                "dca" => "DCA",
                other => other,
            };
            format!("{label} {n}")
        };
        let strip_name = |g: &str| {
            names
                .get(g)
                .map(|n| n.trim())
                .filter(|n| !n.is_empty())
                .map_or_else(|| default_name(g), |n| n.to_string())
        };
        for (path, b) in self.bindings() {
            let (g, leaf) = path.rsplit_once('/').expect("paths have a group");
            let def = if let Some((strip, aux)) = g.split_once("/send/") {
                let aux_group = format!("aux/{aux}");
                let aux_name = strip_name(&aux_group);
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
                let base = format!("{} send to {}", strip_name(strip), aux_name);
                if leaf == "level" {
                    let mut d = level_def(path, &format!("{base} level"));
                    d.tags = vec!["send".into(), "level".into()];
                    d
                } else {
                    let mut d = toggle_def(path, &format!("{base} on"), "on", "off");
                    d.tags = vec!["send".into()];
                    d
                }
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
                    "aux" | "mtx" | "group" => GroupKind::Bus,
                    _ => GroupKind::Channel,
                };
                let sname = strip_name(g);
                group(&mut t, g, &sname, kind, Some(parent));
                let (mut d, role) = match leaf {
                    "fader" => {
                        let mut d = level_def(path, &format!("{sname} fader"));
                        d.tags = vec!["fader".into()];
                        (d, Role::Fader)
                    }
                    "mute" => {
                        let mut d = toggle_def(path, &format!("{sname} mute"), "muted", "unmuted");
                        d.tags = vec!["mute".into()];
                        if parent == "main" {
                            d.dangerous = Danger::Confirm;
                        }
                        (d, Role::Mute)
                    }
                    _ => {
                        let mut d = ParamDef::new(path, ParamKind::Text, format!("{sname} name"));
                        d.max_len = Some(NAME_MAX_LEN);
                        (d, Role::Name)
                    }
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

fn level_def(path: &str, name: &str) -> ParamDef {
    let mut d = ParamDef::new(path, ParamKind::Level, name);
    d.unit = Unit::Db;
    d.range = Some(Range {
        min: MIN_DB,
        max: MAX_DB,
    });
    d.steps = Some(Steps { fine: 0.5, coarse: 5.0 });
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

/// Converts a model value to what goes on the wire, with the value to hold locally (rounded to
/// what the console can represent).
pub fn to_wire(kind: Kind, value: &Value) -> Result<(u8, Value), String> {
    match (kind, value) {
        (Kind::Fader | Kind::SendLevel, Value::Number(db)) => {
            let w = db_to_wire(*db);
            Ok((w, Value::Number(db_from_wire(w))))
        }
        (Kind::Mute | Kind::SendOn, Value::Bool(b)) => Ok((u8::from(*b), Value::Bool(*b))),
        _ => Err("That is not a value this control accepts.".into()),
    }
}

/// Cleans a name for the console: printable ASCII, at most `NAME_MAX_LEN` characters.
pub fn clean_name(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii() && !c.is_ascii_control())
        .take(NAME_MAX_LEN)
        .collect::<String>()
        .trim_end()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fader_values_match_the_table() {
        for (db, v) in [
            (10.0, 127),
            (0.0, 107),
            (-5.0, 97),
            (-10.0, 87),
            (-45.0, 17),
            (-90.0, 0),
        ] {
            assert_eq!(db_to_wire(db), v, "{db} dB");
        }
        assert_eq!(db_from_wire(107), 0.0);
        assert_eq!(db_from_wire(127), 10.0);
        assert_eq!(db_from_wire(0), MIN_DB);
        for v in 0..=127u8 {
            assert_eq!(db_to_wire(db_from_wire(v)), v, "round trip of {v}");
        }
    }

    #[test]
    fn channel_numbers_follow_the_selection_table() {
        let m = DliveMap::new(Layout::default());
        let b = m.by_path("ch/01/fader").unwrap();
        assert_eq!((b.midi, b.ch), (0, 0));
        let b = m.by_path("aux/12/mute").unwrap();
        assert_eq!((b.midi, b.ch), (2, 11));
        let b = m.by_path("main/01/fader").unwrap();
        assert_eq!((b.midi, b.ch), (4, 0x30));
        let b = m.by_path("dca/24/mute").unwrap();
        assert_eq!((b.midi, b.ch), (4, 0x4D));
        let b = m.by_path("mutegroup/1/mute").unwrap();
        assert_eq!((b.midi, b.ch), (4, 0x4E));
        let b = m.by_path("mutegroup/8/mute").unwrap();
        assert_eq!(b.ch, 0x55);
        let b = m.by_path("ch/03/send/02/level").unwrap();
        assert_eq!((b.midi, b.ch, b.to), (0, 2, Some((2, 1))));
        assert!(m.by_path("scene/500/recall").is_some());
        assert!(m.by_path("ch/49/fader").is_none());
    }

    #[test]
    fn the_tree_is_complete_and_named() {
        let m = DliveMap::new(Layout {
            inputs: 4,
            send_inputs: 4,
            auxes: 2,
            ..Layout::default()
        });
        let mut names = HashMap::new();
        names.insert("ch/01".to_string(), "Kick".to_string());
        let t = m.build_tree(&names);
        assert_eq!(t.params().len(), m.bindings().count());
        assert_eq!(t.param("ch/01/fader").unwrap().name, "Kick fader");
        assert_eq!(t.param("ch/02/fader").unwrap().name, "Input 2 fader");
        assert_eq!(t.param("ch/01/send/02/level").unwrap().name, "Kick send to Aux 2 level");
        assert_eq!(t.param("mutegroup/3/mute").unwrap().name, "Mute group 3");
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean_name("Lead vocal mic"), "Lead voc");
        assert_eq!(clean_name("Kick é"), "Kick");
    }
}
