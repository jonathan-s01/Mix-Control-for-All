// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! X32 address map (spec section 7.3): model paths, OSC addresses and value conversion.
//!
//! VERIFY every address and range here against Maillot's document and a real console.
//! Items with extra doubt are marked VERIFY inline.

use std::collections::{BTreeMap, HashMap};

use rosc::OscType;
use sb_model::{
    Danger, DynCaps, EnumOption, EqCaps, EqKind, GateCaps, Group, GroupKind, NumSpec, ParamDef, ParamKind, ParamTree,
    PreampCaps, Range, Role, Steps, StripCaps, ToggleLabels, Unit, Value,
};

use crate::fader_law::{MAX_DB, MIN_DB, db_to_wire, float_to_db};

/// Maximum channel name length on the console. VERIFY.
pub const NAME_MAX_LEN: usize = 12;
/// Number of scenes. VERIFY.
pub const SCENE_COUNT: usize = 100;
/// Number of mix buses that inputs can send to.
pub const BUS_COUNT: usize = 16;

/// Meter bank requested with `/meters` (spec 7.4).
pub const METER_BANK: &str = "/meters/1";

/// What each float in a `/meters/1` frame belongs to, by strip group path. Main stereo has
/// two entries (left and right); the louder one is used. VERIFY: bank contents and order
/// against a real console.
pub fn meter_layout() -> Vec<String> {
    let mut out = Vec::new();
    for (model, count) in [("ch", 32), ("auxin", 8), ("fxrtn", 8), ("bus", 16), ("mtx", 6)] {
        for i in 1..=count {
            out.push(format!("{model}/{i:02}"));
        }
    }
    out.push("main/st".into());
    out.push("main/st".into());
    out.push("main/m".into());
    out
}

/// Decodes a meter blob: a little-endian int32 count, then that many little-endian floats,
/// linear with 1.0 = 0 dBFS. Returns levels in dBFS, None for silence. VERIFY on hardware.
pub fn decode_meter_blob(blob: &[u8]) -> Vec<Option<f64>> {
    if blob.len() < 4 {
        return Vec::new();
    }
    let n = i32::from_le_bytes([blob[0], blob[1], blob[2], blob[3]]).max(0) as usize;
    blob[4..]
        .as_chunks::<4>()
        .0
        .iter()
        .take(n)
        .map(|c| {
            let lin = f64::from(f32::from_le_bytes(*c));
            (lin > 1e-6).then(|| 20.0 * lin.log10())
        })
        .collect()
}

/// How a model value maps to OSC arguments.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Conv {
    /// Fader float, model in dB.
    Fader,
    /// Console `on` int (1 = passing audio), model mute bool (true = muted).
    MuteInverted,
    /// Int 0/1, model bool as is (send on, mute group engaged, solo).
    Bool,
    /// Pan float 0..1, model -100..100.
    Pan,
    /// String.
    Text,
    /// Colour int 0..15, model enum key.
    Color,
    /// Float 0..1 on a linear or log scale to a number in display units (channel strip).
    Num(Scale),
    /// Int index into a fixed list of options (compressor ratio, EQ band type).
    Choice(&'static [(&'static str, &'static str)]),
    /// Scene recall: sends `/-action/goscene` with this index. Not readable.
    SceneRecall(u16),
}

/// How a wire float 0..1 maps to a display number. For `Log`, `a` is the value at 0 and `b`
/// the value at 1; either may be the larger (Q runs from 10 down to 0.3).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scale {
    /// True for a logarithmic scale.
    pub log: bool,
    /// Value at wire 0.
    pub a: f64,
    /// Value at wire 1.
    pub b: f64,
    /// Display unit.
    pub unit: Unit,
    /// Fine step (octave fraction for log scales).
    pub fine: f64,
    /// Coarse step (octave fraction for log scales).
    pub coarse: f64,
}

impl Scale {
    const fn lin(a: f64, b: f64, unit: Unit, fine: f64, coarse: f64) -> Self {
        Self {
            log: false,
            a,
            b,
            unit,
            fine,
            coarse,
        }
    }
    const fn log(a: f64, b: f64, unit: Unit) -> Self {
        Self {
            log: true,
            a,
            b,
            unit,
            fine: 1.0 / 12.0,
            coarse: 1.0 / 3.0,
        }
    }

    /// Display value for a wire float. Linear values are rounded to a tenth, log values to
    /// three significant figures, so a set and the console's echo agree exactly.
    pub fn value(&self, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0);
        if self.log {
            let v = self.a * (self.b / self.a).powf(x);
            let mag = 10f64.powi(2 - v.abs().log10().floor() as i32);
            (v * mag).round() / mag
        } else {
            ((self.a + (self.b - self.a) * x) * 10.0).round() / 10.0
        }
    }

    /// Wire float for a display value, clamped to the range.
    pub fn wire(&self, v: f64) -> f32 {
        let x = if self.log {
            (v.max(f64::MIN_POSITIVE) / self.a).ln() / (self.b / self.a).ln()
        } else {
            (v - self.a) / (self.b - self.a)
        };
        x.clamp(0.0, 1.0) as f32
    }

    /// The device-neutral description of this scale.
    pub(crate) fn spec(&self) -> NumSpec {
        NumSpec {
            min: self.a.min(self.b),
            max: self.a.max(self.b),
            log: self.log,
            unit: self.unit,
            fine: self.fine,
            coarse: self.coarse,
        }
    }
}

const DB_TRIM: Scale = Scale::lin(-18.0, 18.0, Unit::Db, 0.5, 3.0);
pub(crate) const DB_GAIN: Scale = Scale::lin(-12.0, 60.0, Unit::Db, 0.5, 3.0);
const HPF: Scale = Scale::log(20.0, 400.0, Unit::Hz);
const GATE_THR: Scale = Scale::lin(-80.0, 0.0, Unit::Db, 0.5, 3.0);
const GATE_RANGE: Scale = Scale::lin(3.0, 60.0, Unit::Db, 1.0, 6.0);
const ATTACK: Scale = Scale::lin(0.0, 120.0, Unit::Ms, 1.0, 10.0);
const HOLD: Scale = Scale::log(0.02, 2000.0, Unit::Ms);
const GATE_RELEASE: Scale = Scale::log(5.0, 4000.0, Unit::Ms);
const DYN_THR: Scale = Scale::lin(-60.0, 0.0, Unit::Db, 0.5, 3.0);
const KNEE: Scale = Scale::lin(0.0, 5.0, Unit::None, 0.5, 1.0);
const MGAIN: Scale = Scale::lin(0.0, 24.0, Unit::Db, 0.5, 3.0);
const MIX: Scale = Scale::lin(0.0, 100.0, Unit::Percent, 1.0, 10.0);
const EQ_F: Scale = Scale::log(20.0, 20000.0, Unit::Hz);
const EQ_G: Scale = Scale::lin(-15.0, 15.0, Unit::Db, 0.5, 3.0);
const EQ_Q: Scale = Scale::log(10.0, 0.3, Unit::None);

/// Compressor ratios (console index to value). VERIFY.
pub const RATIOS: &[(&str, &str)] = &[
    ("1.1", "1.1 to 1"),
    ("1.3", "1.3 to 1"),
    ("1.5", "1.5 to 1"),
    ("2", "2 to 1"),
    ("2.5", "2.5 to 1"),
    ("3", "3 to 1"),
    ("4", "4 to 1"),
    ("5", "5 to 1"),
    ("7", "7 to 1"),
    ("10", "10 to 1"),
    ("20", "20 to 1"),
    ("100", "100 to 1, limiting"),
];

/// EQ band types (console index to type). VERIFY.
pub const EQ_TYPES: &[(&str, &str)] = &[
    ("lcut", "low cut"),
    ("lshv", "low shelf"),
    ("peq", "parametric"),
    ("veq", "vowel"),
    ("hshv", "high shelf"),
    ("hcut", "high cut"),
];

/// One mapped parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    /// Model path.
    pub path: String,
    /// OSC address read and written.
    pub osc: String,
    /// Conversion.
    pub conv: Conv,
}

/// X32 colour palette, index = console value. VERIFY labels.
pub const COLORS: [(&str, &str); 16] = [
    ("OFF", "no colour"),
    ("RD", "red"),
    ("GN", "green"),
    ("YE", "yellow"),
    ("BL", "blue"),
    ("MG", "magenta"),
    ("CY", "cyan"),
    ("WH", "white"),
    ("OFFi", "no colour inverted"),
    ("RDi", "red inverted"),
    ("GNi", "green inverted"),
    ("YEi", "yellow inverted"),
    ("BLi", "blue inverted"),
    ("MGi", "magenta inverted"),
    ("CYi", "cyan inverted"),
    ("WHi", "white inverted"),
];

/// The full v1 map plus the tree built from it.
#[derive(Debug, Clone)]
pub struct AddressMap {
    by_path: HashMap<String, Binding>,
    by_osc: HashMap<String, String>,
    order: Vec<String>,
    /// Strip group path to its default spoken name, for example `ch/01` to "Channel 1".
    default_names: BTreeMap<String, String>,
    /// Channel strip capabilities by strip group path.
    strip_caps: BTreeMap<String, StripCaps>,
    /// Top-level strip categories in order: model prefix and spoken category name.
    categories: Vec<(String, String)>,
}

/// A strip type: model prefix, OSC prefix, count, default name, group kind, solo index base.
struct StripType {
    model: &'static str,
    osc: &'static str,
    count: usize,
    label: &'static str,
    /// First combined solo index (1-based). VERIFY (spec 7.3).
    solo_base: usize,
    pan: bool,
    sends: bool,
    dsp: Dsp,
    category: &'static str,
}

/// Which channel strip sections a strip type has. VERIFY each against a real console: only
/// input channels are documented in detail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dsp {
    /// Preamp, high-pass, gate, compressor and four EQ bands.
    Input,
    /// Trim, polarity and four EQ bands.
    Aux,
    /// Four EQ bands.
    Eq4,
    /// Compressor and six EQ bands.
    Out,
}

const STRIPS: &[StripType] = &[
    StripType {
        model: "ch",
        osc: "/ch",
        count: 32,
        label: "Channel",
        solo_base: 1,
        pan: true,
        sends: true,
        dsp: Dsp::Input,
        category: "Input channels",
    },
    StripType {
        model: "auxin",
        osc: "/auxin",
        count: 8,
        label: "Aux in",
        solo_base: 33,
        pan: true,
        sends: true,
        dsp: Dsp::Aux,
        category: "Aux ins",
    },
    StripType {
        model: "fxrtn",
        osc: "/fxrtn",
        count: 8,
        label: "FX return",
        solo_base: 41,
        pan: true,
        sends: true,
        dsp: Dsp::Eq4,
        category: "FX returns",
    },
    StripType {
        model: "bus",
        osc: "/bus",
        count: 16,
        label: "Bus",
        solo_base: 49,
        pan: true,
        sends: false,
        dsp: Dsp::Out,
        category: "Mix buses",
    },
    // VERIFY: matrix pan address.
    StripType {
        model: "mtx",
        osc: "/mtx",
        count: 6,
        label: "Matrix",
        solo_base: 65,
        pan: true,
        sends: false,
        dsp: Dsp::Out,
        category: "Matrices",
    },
];

/// What each X32 strip type has, in the device-neutral form the apps use. The mapping to
/// OSC addresses is in `AddressMap::dsp`; a test keeps the two in step.
fn x32_caps(dsp: Dsp, head_amp: bool) -> StripCaps {
    let mut c = StripCaps::default();
    if matches!(dsp, Dsp::Input | Dsp::Aux) {
        c.preamp = Some(PreampCaps {
            gain: head_amp.then(|| DB_GAIN.spec()),
            phantom: head_amp,
            trim: Some(DB_TRIM.spec()),
            invert: true,
        });
    }
    if dsp == Dsp::Input {
        c.hpf = Some(HPF.spec());
        c.gate = Some(GateCaps {
            thr: Some(GATE_THR.spec()),
            range: Some(GATE_RANGE.spec()),
            attack: Some(ATTACK.spec()),
            hold: Some(HOLD.spec()),
            release: Some(GATE_RELEASE.spec()),
        });
    }
    if matches!(dsp, Dsp::Input | Dsp::Out) {
        c.dynamics = Some(DynCaps {
            thr: Some(DYN_THR.spec()),
            ratio: Some(RATIOS.iter().map(|(k, l)| ((*k).into(), (*l).into())).collect()),
            knee: Some(KNEE.spec()),
            makeup: Some(MGAIN.spec()),
            attack: Some(ATTACK.spec()),
            hold: Some(HOLD.spec()),
            release: Some(GATE_RELEASE.spec()),
            mix: Some(MIX.spec()),
            auto: true,
        });
    }
    c.eq = Some(EqCaps {
        bands: if dsp == Dsp::Out { 6 } else { 4 },
        types: vec![
            EqKind::LowCut,
            EqKind::LowShelf,
            EqKind::Peak,
            EqKind::Vowel,
            EqKind::HighShelf,
            EqKind::HighCut,
        ],
        freq: EQ_F.spec(),
        gain: EQ_G.spec(),
        q: Some(EQ_Q.spec()),
    });
    c
}

impl AddressMap {
    /// Builds the v1 map.
    pub fn v1() -> Self {
        let mut m = Self {
            by_path: HashMap::new(),
            by_osc: HashMap::new(),
            order: Vec::new(),
            default_names: BTreeMap::new(),
            strip_caps: BTreeMap::new(),
            categories: STRIPS
                .iter()
                .map(|st| (st.model.to_string(), st.category.to_string()))
                .collect(),
        };
        for st in STRIPS {
            for i in 1..=st.count {
                let g = format!("{}/{i:02}", st.model);
                let o = format!("{}/{i:02}", st.osc);
                m.default_names.insert(g.clone(), format!("{} {i}", st.label));
                m.strip(&g, &o, st.pan, st.solo_base + i - 1);
                if st.model == "ch" {
                    // Analogue head amp. Assumes the default patch, where input channel N
                    // reads local XLR input N. VERIFY: with other routing the head amp index differs.
                    let h = format!("/headamp/{:03}", i - 1);
                    m.add(format!("{g}/gain"), format!("{h}/gain"), Conv::Num(DB_GAIN));
                    m.add(format!("{g}/phantom"), format!("{h}/phantom"), Conv::Bool);
                }
                m.dsp(&g, &o, st.dsp);
                if st.sends {
                    for b in 1..=BUS_COUNT {
                        m.add(
                            format!("{g}/send/{b:02}/level"),
                            format!("{o}/mix/{b:02}/level"),
                            Conv::Fader,
                        );
                        m.add(format!("{g}/send/{b:02}/on"), format!("{o}/mix/{b:02}/on"), Conv::Bool);
                    }
                }
            }
        }
        // VERIFY: main mono pan does not exist; solo indexes 71 and 72.
        m.default_names.insert("main/st".into(), "Main stereo".into());
        m.strip("main/st", "/main/st", true, 71);
        m.dsp("main/st", "/main/st", Dsp::Out);
        m.default_names.insert("main/m".into(), "Main mono".into());
        m.strip("main/m", "/main/m", false, 72);
        m.dsp("main/m", "/main/m", Dsp::Out);
        for n in 1..=8 {
            let g = format!("dca/{n}");
            let o = format!("/dca/{n}");
            m.default_names.insert(g.clone(), format!("DCA {n}"));
            m.add(format!("{g}/fader"), format!("{o}/fader"), Conv::Fader);
            m.add(format!("{g}/mute"), format!("{o}/on"), Conv::MuteInverted);
            m.add(format!("{g}/name"), format!("{o}/config/name"), Conv::Text);
            m.add(format!("{g}/color"), format!("{o}/config/color"), Conv::Color);
            m.add(format!("{g}/solo"), format!("/-stat/solosw/{:02}", 72 + n), Conv::Bool);
        }
        for n in 1..=6 {
            m.add(format!("mutegroup/{n}/mute"), format!("/config/mute/{n}"), Conv::Bool);
        }
        // VERIFY: scene name address and goscene index.
        for s in 0..SCENE_COUNT {
            m.add(
                format!("scene/{s:03}/name"),
                format!("/-show/showfile/scene/{s:03}/name"),
                Conv::Text,
            );
            m.add(
                format!("scene/{s:03}/recall"),
                "/-action/goscene".into(),
                Conv::SceneRecall(s as u16),
            );
        }
        m
    }

    /// Fader, mute, pan (when the strip has one), name and colour: the part every strip shares.
    pub(crate) fn basic_strip(&mut self, g: &str, o: &str, pan: bool) {
        self.add(format!("{g}/fader"), format!("{o}/mix/fader"), Conv::Fader);
        self.add(format!("{g}/mute"), format!("{o}/mix/on"), Conv::MuteInverted);
        if pan {
            self.add(format!("{g}/pan"), format!("{o}/mix/pan"), Conv::Pan);
        }
        self.add(format!("{g}/name"), format!("{o}/config/name"), Conv::Text);
        self.add(format!("{g}/color"), format!("{o}/config/color"), Conv::Color);
    }

    fn strip(&mut self, g: &str, o: &str, pan: bool, solo: usize) {
        self.add(format!("{g}/fader"), format!("{o}/mix/fader"), Conv::Fader);
        self.add(format!("{g}/mute"), format!("{o}/mix/on"), Conv::MuteInverted);
        if pan {
            self.add(format!("{g}/pan"), format!("{o}/mix/pan"), Conv::Pan);
        }
        self.add(format!("{g}/name"), format!("{o}/config/name"), Conv::Text);
        self.add(format!("{g}/color"), format!("{o}/config/color"), Conv::Color);
        self.add(format!("{g}/solo"), format!("/-stat/solosw/{solo:02}"), Conv::Bool);
    }

    /// Channel strip sections: preamp, high-pass, gate, compressor, EQ.
    fn dsp(&mut self, g: &str, o: &str, dsp: Dsp) {
        self.strip_caps
            .insert(g.to_string(), x32_caps(dsp, g.starts_with("ch/")));
        let n = |m: &mut Self, p: &str, osc: &str, conv: Conv| m.add(format!("{g}/{p}"), format!("{o}/{osc}"), conv);
        if matches!(dsp, Dsp::Input | Dsp::Aux) {
            n(self, "trim", "preamp/trim", Conv::Num(DB_TRIM));
            n(self, "invert", "preamp/invert", Conv::Bool);
        }
        if dsp == Dsp::Input {
            n(self, "hpf/on", "preamp/hpon", Conv::Bool);
            n(self, "hpf/freq", "preamp/hpf", Conv::Num(HPF));
            n(self, "gate/on", "gate/on", Conv::Bool);
            n(self, "gate/thr", "gate/thr", Conv::Num(GATE_THR));
            n(self, "gate/range", "gate/range", Conv::Num(GATE_RANGE));
            n(self, "gate/attack", "gate/attack", Conv::Num(ATTACK));
            n(self, "gate/hold", "gate/hold", Conv::Num(HOLD));
            n(self, "gate/release", "gate/release", Conv::Num(GATE_RELEASE));
        }
        if matches!(dsp, Dsp::Input | Dsp::Out) {
            n(self, "dyn/on", "dyn/on", Conv::Bool);
            n(self, "dyn/thr", "dyn/thr", Conv::Num(DYN_THR));
            n(self, "dyn/ratio", "dyn/ratio", Conv::Choice(RATIOS));
            n(self, "dyn/knee", "dyn/knee", Conv::Num(KNEE));
            n(self, "dyn/mgain", "dyn/mgain", Conv::Num(MGAIN));
            n(self, "dyn/attack", "dyn/attack", Conv::Num(ATTACK));
            n(self, "dyn/hold", "dyn/hold", Conv::Num(HOLD));
            n(self, "dyn/release", "dyn/release", Conv::Num(GATE_RELEASE));
            n(self, "dyn/mix", "dyn/mix", Conv::Num(MIX));
            n(self, "dyn/auto", "dyn/auto", Conv::Bool);
        }
        let bands = if dsp == Dsp::Out { 6 } else { 4 };
        n(self, "eq/on", "eq/on", Conv::Bool);
        for b in 1..=bands {
            n(
                self,
                &format!("eq/{b}/type"),
                &format!("eq/{b}/type"),
                Conv::Choice(EQ_TYPES),
            );
            n(self, &format!("eq/{b}/f"), &format!("eq/{b}/f"), Conv::Num(EQ_F));
            n(self, &format!("eq/{b}/g"), &format!("eq/{b}/g"), Conv::Num(EQ_G));
            n(self, &format!("eq/{b}/q"), &format!("eq/{b}/q"), Conv::Num(EQ_Q));
        }
    }

    /// A map with nothing in it, for another OSC console in the same family.
    pub(crate) fn blank(categories: Vec<(String, String)>) -> Self {
        Self {
            by_path: HashMap::new(),
            by_osc: HashMap::new(),
            order: Vec::new(),
            default_names: BTreeMap::new(),
            strip_caps: BTreeMap::new(),
            categories,
        }
    }

    pub(crate) fn set_default_name(&mut self, group: &str, name: String) {
        self.default_names.insert(group.to_string(), name);
    }

    pub(crate) fn set_strip_caps(&mut self, group: &str, caps: StripCaps) {
        self.strip_caps.insert(group.to_string(), caps);
    }

    pub(crate) fn add(&mut self, path: String, osc: String, conv: Conv) {
        if !matches!(conv, Conv::SceneRecall(_)) {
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

    /// Builds the parameter tree. `names` holds console names by strip group path
    /// (for example `ch/01` to "Vocal"); empty or missing names use the default.
    pub fn build_tree(&self, names: &HashMap<String, String>) -> ParamTree {
        let strip_name = |g: &str| -> String {
            match names.get(g) {
                Some(n) if !n.trim().is_empty() => n.trim().to_string(),
                _ => self.default_names.get(g).cloned().unwrap_or_else(|| g.to_string()),
            }
        };
        let mut t = ParamTree::new();
        let cat = |t: &mut ParamTree, path: &str, name: &str, kind: GroupKind| {
            t.add_group(Group {
                path: path.into(),
                name: name.into(),
                kind,
                parent: None,
                roles: BTreeMap::new(),
            });
        };
        for (model, category) in &self.categories {
            cat(&mut t, model, category, GroupKind::Device);
        }
        cat(&mut t, "main", "Main", GroupKind::Main);
        cat(&mut t, "dca", "DCAs", GroupKind::Device);
        cat(&mut t, "mutegroup", "Mute groups", GroupKind::Device);
        cat(&mut t, "scene", "Scenes", GroupKind::SceneList);

        for b in self.bindings() {
            let (group, leaf) = b.path.rsplit_once('/').expect("paths have a group");
            let mut def;
            match b.conv {
                Conv::Fader | Conv::MuteInverted | Conv::Pan | Conv::Text | Conv::Color | Conv::Bool
                    if group.contains("/send/") =>
                {
                    // Send: group is like ch/01/send/03.
                    let (strip, bus) = group.split_once("/send/").unwrap();
                    let bus_name = strip_name(&format!("bus/{bus}"));
                    let base = format!("{} send to {}", strip_name(strip), bus_name);
                    ensure_group(
                        &mut t,
                        &format!("{strip}/send"),
                        "Sends",
                        GroupKind::Device,
                        Some(strip),
                    );
                    ensure_group(
                        &mut t,
                        group,
                        &format!("Send to {bus_name}"),
                        GroupKind::Device,
                        Some(&format!("{strip}/send")),
                    );
                    if b.conv == Conv::Fader {
                        def = level_def(&b.path, &format!("{base} level"));
                        def.tags = vec!["send".into(), "level".into()];
                    } else {
                        def = toggle_def(&b.path, &base, "send on", "send off");
                        def.tags = vec!["send".into()];
                    }
                }
                _ if group.starts_with("mutegroup/") => {
                    let n = &group["mutegroup/".len()..];
                    ensure_group(
                        &mut t,
                        group,
                        &format!("Mute group {n}"),
                        GroupKind::Device,
                        Some("mutegroup"),
                    );
                    def = toggle_def(&b.path, &format!("Mute group {n}"), "muted", "unmuted");
                    def.tags = vec!["mute".into(), "mutegroup".into()];
                }
                _ if group.starts_with("scene/") => {
                    let n: usize = group["scene/".len()..].parse().unwrap_or(0);
                    ensure_group(&mut t, group, &format!("Scene {n}"), GroupKind::Device, Some("scene"));
                    if leaf == "recall" {
                        def = ParamDef::new(&b.path, ParamKind::Trigger, format!("Recall scene {n}"));
                        def.dangerous = Danger::Confirm;
                        def.tags = vec!["scene".into()];
                    } else {
                        def = ParamDef::new(&b.path, ParamKind::Text, format!("Scene {n} name"));
                        def.readonly = true;
                    }
                }
                _ if is_dsp_path(&b.path) => continue,
                _ => {
                    let parent = group.split('/').next().unwrap();
                    let kind = strip_kind(parent);
                    let sname = strip_name(group);
                    ensure_group(&mut t, group, &sname, kind, Some(parent));
                    def = match leaf {
                        "fader" => {
                            let mut d = level_def(&b.path, &format!("{sname} fader"));
                            d.tags = vec!["fader".into()];
                            d
                        }
                        "mute" => {
                            let mut d = toggle_def(&b.path, &format!("{sname} mute"), "muted", "unmuted");
                            d.tags = vec!["mute".into()];
                            if group == "main/st" {
                                d.dangerous = Danger::Confirm;
                                d.tags.push("main".into());
                            }
                            d
                        }
                        "solo" => toggle_def(&b.path, &format!("{sname} solo"), "soloed", "not soloed"),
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
                        "color" => {
                            let mut d = ParamDef::new(&b.path, ParamKind::Color, format!("{sname} colour"));
                            d.options = COLORS
                                .iter()
                                .map(|(k, l)| EnumOption {
                                    key: (*k).into(),
                                    label: (*l).into(),
                                })
                                .collect();
                            d
                        }
                        other => ParamDef::new(&b.path, ParamKind::Text, other),
                    };
                    if let Some(role) = role_for(leaf)
                        && let Some(g) = t.group_mut(group)
                    {
                        g.roles.insert(role, b.path.clone());
                    }
                    if group.starts_with("main/") {
                        def.tags.push("main".into());
                    }
                }
            }
            if let Some(sends) = group.split_once("/send/").map(|(s, _)| s.to_string())
                && let Some(g) = t.group_mut(&sends)
            {
                g.roles.insert(Role::Sends, format!("{sends}/send"));
            }
            t.add_param(def);
        }
        for (strip, caps) in &self.strip_caps {
            caps.add_to_tree(&mut t, strip, &strip_name(strip));
        }
        t
    }
}

/// True for channel strip parameters (preamp, gate, compressor, EQ, head amp), which sit
/// below the strip group instead of directly in it.
fn is_dsp_path(path: &str) -> bool {
    let segs: Vec<&str> = path.split('/').collect();
    segs.len() > 3 || (segs.len() == 3 && matches!(segs[2], "trim" | "invert" | "gain" | "phantom"))
}

fn strip_kind(category: &str) -> GroupKind {
    match category {
        "ch" | "auxin" | "fxrtn" => GroupKind::Channel,
        "bus" | "mtx" | "fxsend" => GroupKind::Bus,
        "main" => GroupKind::Main,
        "dca" => GroupKind::Dca,
        _ => GroupKind::Device,
    }
}

fn role_for(leaf: &str) -> Option<Role> {
    Some(match leaf {
        "fader" => Role::Fader,
        "mute" => Role::Mute,
        "solo" => Role::Solo,
        "pan" => Role::Pan,
        "name" => Role::Name,
        "color" => Role::Color,
        _ => return None,
    })
}

fn ensure_group(t: &mut ParamTree, path: &str, name: &str, kind: GroupKind, parent: Option<&str>) {
    if t.group(path).is_none() {
        t.add_group(Group {
            path: path.into(),
            name: name.into(),
            kind,
            parent: parent.map(Into::into),
            roles: BTreeMap::new(),
        });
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

fn arg_f(args: &[OscType]) -> Option<f64> {
    match args.first()? {
        OscType::Float(f) => Some(f64::from(*f)),
        OscType::Double(d) => Some(*d),
        OscType::Int(i) => Some(f64::from(*i)),
        _ => None,
    }
}

fn arg_i(args: &[OscType]) -> Option<i32> {
    match args.first()? {
        OscType::Int(i) => Some(*i),
        OscType::Float(f) => Some(f.round() as i32),
        _ => None,
    }
}

/// Converts OSC arguments from the console to a model value.
pub fn from_osc(conv: Conv, args: &[OscType]) -> Option<Value> {
    Some(match conv {
        Conv::Fader => Value::Number(float_to_db(arg_f(args)?)),
        Conv::MuteInverted => Value::Bool(arg_i(args)? == 0),
        Conv::Bool => Value::Bool(arg_i(args)? != 0),
        Conv::Pan => Value::Number(((arg_f(args)?.clamp(0.0, 1.0) * 200.0) - 100.0).round()),
        Conv::Text => match args.first()? {
            OscType::String(s) => Value::Text(s.clone()),
            _ => return None,
        },
        Conv::Color => {
            let i = usize::try_from(arg_i(args)?).ok()?;
            Value::Enum(COLORS.get(i)?.0.to_string())
        }
        Conv::Num(sc) => Value::Number(sc.value(arg_f(args)?)),
        Conv::Choice(opts) => {
            let i = usize::try_from(arg_i(args)?).ok()?;
            Value::Enum(opts.get(i)?.0.to_string())
        }
        Conv::SceneRecall(_) => return None,
    })
}

/// Converts a model value to OSC arguments, and returns the value the console will hold.
pub fn to_osc(conv: Conv, value: &Value) -> Result<(Vec<OscType>, Value), String> {
    let wrong = || "That value is the wrong type for this parameter.".to_string();
    Ok(match (conv, value) {
        (Conv::Fader, Value::Number(db)) => {
            let f = db_to_wire(*db);
            (vec![OscType::Float(f)], Value::Number(float_to_db(f64::from(f))))
        }
        (Conv::MuteInverted, Value::Bool(m)) => (vec![OscType::Int(i32::from(!*m))], Value::Bool(*m)),
        (Conv::Bool, Value::Bool(b)) => (vec![OscType::Int(i32::from(*b))], Value::Bool(*b)),
        (Conv::Pan, Value::Number(p)) => {
            let p = p.clamp(-100.0, 100.0).round();
            (vec![OscType::Float(((p + 100.0) / 200.0) as f32)], Value::Number(p))
        }
        (Conv::Text, Value::Text(s)) => {
            let s: String = s.chars().take(NAME_MAX_LEN).collect();
            (vec![OscType::String(s.clone())], Value::Text(s))
        }
        (Conv::Color, Value::Enum(k)) => {
            let i = COLORS.iter().position(|(key, _)| key == k).ok_or_else(wrong)?;
            (vec![OscType::Int(i as i32)], value.clone())
        }
        (Conv::Num(sc), Value::Number(v)) => {
            let w = sc.wire(*v);
            (vec![OscType::Float(w)], Value::Number(sc.value(f64::from(w))))
        }
        (Conv::Choice(opts), Value::Enum(k)) => {
            let i = opts.iter().position(|(key, _)| key == k).ok_or_else(wrong)?;
            (vec![OscType::Int(i as i32)], value.clone())
        }
        _ => return Err(wrong()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_caps_and_osc_bindings_agree() {
        let m = AddressMap::v1();
        assert!(!m.strip_caps.is_empty());
        for (strip, caps) in &m.strip_caps {
            let mut want: Vec<String> = caps.paths().iter().map(|p| format!("{strip}/{p}")).collect();
            let mut have: Vec<String> = m
                .bindings()
                .filter(|b| {
                    b.path.starts_with(&format!("{strip}/")) && is_dsp_path(&b.path) && !b.path.contains("/send/")
                })
                .map(|b| b.path.clone())
                .collect();
            want.sort();
            have.sort();
            assert_eq!(want, have, "{strip}");
        }
    }

    #[test]
    fn eq_types_use_the_shared_keys() {
        for (k, l) in EQ_TYPES {
            let kind = EqKind::from_key(k).expect(k);
            assert_eq!(kind.label(), *l);
        }
    }

    #[test]
    fn meter_blob_decodes_to_dbfs() {
        let mut blob = 3i32.to_le_bytes().to_vec();
        for f in [1.0f32, 0.125, 0.0] {
            blob.extend(f.to_le_bytes());
        }
        let v = decode_meter_blob(&blob);
        assert_eq!(v.len(), 3);
        assert!((v[0].unwrap()).abs() < 1e-9);
        assert!((v[1].unwrap() + 18.06).abs() < 0.01);
        assert_eq!(v[2], None);
        assert_eq!(meter_layout().len(), 73);
    }

    #[test]
    fn map_has_expected_counts() {
        let m = AddressMap::v1();
        let t = m.build_tree(&HashMap::new());
        let faders = t
            .params()
            .iter()
            .filter(|p| p.tags.contains(&"fader".to_string()))
            .count();
        // 32 + 8 + 8 + 16 + 6 + 2 + 8
        assert_eq!(faders, 80);
        let sends = t
            .params_under("ch/05/send")
            .filter(|p| p.kind == ParamKind::Level)
            .count();
        assert_eq!(sends, 16);
        assert_eq!(t.params_under("mutegroup").count(), 6);
        assert_eq!(
            t.params_under("scene").filter(|p| p.kind == ParamKind::Trigger).count(),
            100
        );
    }

    #[test]
    fn addresses_follow_spec() {
        let m = AddressMap::v1();
        assert_eq!(m.by_path("ch/01/fader").unwrap().osc, "/ch/01/mix/fader");
        assert_eq!(m.by_path("ch/01/mute").unwrap().osc, "/ch/01/mix/on");
        assert_eq!(m.by_path("auxin/08/name").unwrap().osc, "/auxin/08/config/name");
        assert_eq!(m.by_path("main/st/mute").unwrap().osc, "/main/st/mix/on");
        assert_eq!(m.by_path("dca/3/fader").unwrap().osc, "/dca/3/fader");
        assert_eq!(m.by_path("mutegroup/2/mute").unwrap().osc, "/config/mute/2");
        assert_eq!(m.by_path("ch/01/send/16/level").unwrap().osc, "/ch/01/mix/16/level");
        assert_eq!(m.by_path("dca/8/solo").unwrap().osc, "/-stat/solosw/80");
        assert_eq!(m.path_for_osc("/bus/02/mix/fader"), Some("bus/02/fader"));
        assert!(m.by_path("main/m/pan").is_none());
    }

    #[test]
    fn names_flow_into_spoken_names() {
        let m = AddressMap::v1();
        let mut names = HashMap::new();
        names.insert("ch/01".to_string(), "Vocal 1".to_string());
        names.insert("bus/03".to_string(), "Drum wedge".to_string());
        let t = m.build_tree(&names);
        assert_eq!(t.param("ch/01/fader").unwrap().name, "Vocal 1 fader");
        assert_eq!(t.param("ch/02/mute").unwrap().name, "Channel 2 mute");
        assert_eq!(
            t.param("ch/01/send/03/level").unwrap().name,
            "Vocal 1 send to Drum wedge level"
        );
        assert_eq!(t.group("ch/01").unwrap().roles[&Role::Fader], "ch/01/fader");
        assert_eq!(t.group("ch/01").unwrap().roles[&Role::Sends], "ch/01/send");
        assert_eq!(t.param("main/st/mute").unwrap().dangerous, Danger::Confirm);
        assert_eq!(t.param("dca/1/mute").unwrap().dangerous, Danger::None);
        assert_eq!(t.param("scene/004/recall").unwrap().dangerous, Danger::Confirm);
    }

    #[test]
    fn mute_polarity_is_inverted() {
        assert_eq!(
            from_osc(Conv::MuteInverted, &[OscType::Int(1)]),
            Some(Value::Bool(false))
        );
        assert_eq!(
            from_osc(Conv::MuteInverted, &[OscType::Int(0)]),
            Some(Value::Bool(true))
        );
        assert_eq!(
            to_osc(Conv::MuteInverted, &Value::Bool(true)).unwrap().0,
            vec![OscType::Int(0)]
        );
    }

    #[test]
    fn pan_and_colour_convert() {
        assert_eq!(from_osc(Conv::Pan, &[OscType::Float(0.5)]), Some(Value::Number(0.0)));
        assert_eq!(from_osc(Conv::Pan, &[OscType::Float(0.0)]), Some(Value::Number(-100.0)));
        assert_eq!(from_osc(Conv::Pan, &[OscType::Float(0.65)]), Some(Value::Number(30.0)));
        assert_eq!(
            to_osc(Conv::Pan, &Value::Number(-30.0)).unwrap().0,
            vec![OscType::Float(0.35)]
        );
        assert_eq!(
            from_osc(Conv::Color, &[OscType::Int(1)]),
            Some(Value::Enum("RD".into()))
        );
        assert_eq!(
            to_osc(Conv::Color, &Value::Enum("WHi".into())).unwrap().0,
            vec![OscType::Int(15)]
        );
    }

    #[test]
    fn fader_set_reports_snapped_value() {
        let (args, held) = to_osc(Conv::Fader, &Value::Number(-6.0)).unwrap();
        assert!(matches!(args[0], OscType::Float(_)));
        let db = held.as_number().unwrap();
        assert!((db + 6.0).abs() < 0.05 && db != -6.0);
        let (_, off) = to_osc(Conv::Fader, &Value::Number(f64::NEG_INFINITY)).unwrap();
        assert_eq!(off, Value::Number(f64::NEG_INFINITY));
    }
}
