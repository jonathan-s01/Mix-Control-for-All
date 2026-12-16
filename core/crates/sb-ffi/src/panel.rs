// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Auto-panels (spec 9.4), built once in the core from a device's tree so every platform
//! shows the same pages in the same reading order.

use sb_model::{Danger, FormatOptions, GroupKind, ParamDef, ParamKind, ParamTree, Role, Value, speak_value};

/// What a strip's switch means, so the compact value says the right thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SwitchKind {
    /// A mute: "muted" needs attention.
    Mute,
    /// A send on switch: "send off" needs attention.
    SendOn,
}

/// One strip on a page.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Strip {
    /// Group path, for example ch/01, or ch/01/send/03 on a sends page.
    pub id: String,
    /// Name, for example "Vocal 1".
    pub name: String,
    /// Position, for example "channel 1".
    pub number_label: String,
    /// Level parameter path.
    pub fader: Option<String>,
    /// Switch parameter path (mute, or send on).
    pub toggle: Option<String>,
    /// What the switch means.
    pub switch_kind: SwitchKind,
    /// Solo parameter path.
    pub solo: Option<String>,
    /// Pan parameter path.
    pub pan: Option<String>,
    /// Name parameter path.
    pub name_param: Option<String>,
    /// For channel strips: the sends group, opened with "open sends".
    pub sends: Option<String>,
    /// Meter ID (the strip group path, for example ch/01) if the strip has a meter.
    pub meter: Option<String>,
}

/// The meter for a group path, if that kind of strip has one. VERIFY per driver: this
/// matches the X32 meter bank (spec 7.4).
pub fn meter_for(group: &str) -> Option<String> {
    let mut parts = group.split('/');
    let (cat, n) = (parts.next()?, parts.next()?);
    matches!(cat, "ch" | "auxin" | "fxrtn" | "bus" | "mtx" | "main").then(|| format!("{cat}/{n}"))
}

/// One page of strips.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Page {
    /// Stable ID, for example inputs or sends-bus-03.
    pub id: String,
    /// Heading, for example "Inputs" or "Sends to Drum wedge".
    pub title: String,
    /// Strips in reading order.
    pub strips: Vec<Strip>,
}

/// The live state of a strip, ready to show and speak.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct StripState {
    /// Accessibility label: name and number, for example "Vocal 1, channel 1".
    pub label: String,
    /// Accessibility value: level, then muted or send off, then soloed, for example
    /// "minus 6 dB, muted".
    pub value: String,
    /// Level in dB; None if unknown; negative infinity is off.
    pub level_db: Option<f64>,
    /// Fader position from 0 to 1 for drawing, if known.
    pub level_position: Option<f64>,
    /// True if muted, or the send is off.
    pub attention: bool,
    /// True if soloed.
    pub soloed: bool,
    /// Pan spoken, for example "left 30".
    pub pan: Option<String>,
}

fn singular(category: &str) -> &str {
    match category {
        "ch" => "channel",
        "auxin" => "aux in",
        "fxrtn" => "FX return",
        "bus" => "bus",
        "mtx" => "matrix",
        "dca" => "DCA",
        "mutegroup" => "mute group",
        _ => category,
    }
}

/// "channel 1" for ch/01, "main stereo" for main/st.
pub fn number_label(group: &str) -> String {
    match group {
        "main/st" => "main stereo".into(),
        "main/m" => "main mono".into(),
        g => match g.split_once('/') {
            Some((cat, n)) => match n.parse::<u32>() {
                Ok(n) => format!("{} {n}", singular(cat)),
                Err(_) => g.to_string(),
            },
            None => g.to_string(),
        },
    }
}

pub(crate) fn strip_for(tree: &ParamTree, group: &str) -> Option<Strip> {
    let g = tree.group(group)?;
    let role = |r: Role| g.roles.get(&r).cloned();
    Some(Strip {
        id: group.to_string(),
        name: g.name.clone(),
        number_label: number_label(group),
        fader: role(Role::Fader),
        toggle: role(Role::Mute),
        switch_kind: SwitchKind::Mute,
        solo: role(Role::Solo),
        pan: role(Role::Pan),
        name_param: role(Role::Name),
        sends: role(Role::Sends),
        meter: meter_for(group),
    })
}

fn strips_in(tree: &ParamTree, category: &str) -> Vec<Strip> {
    tree.children(Some(category))
        .filter_map(|g| strip_for(tree, &g.path))
        .collect()
}

/// Builds the auto-panel pages for a device (spec 9.4).
pub fn pages(tree: &ParamTree) -> Vec<Page> {
    let mut out = Vec::new();
    let mut page = |id: &str, title: &str, strips: Vec<Strip>| {
        if !strips.is_empty() {
            out.push(Page {
                id: id.into(),
                title: title.into(),
                strips,
            });
        }
    };
    page("inputs", "Inputs", strips_in(tree, "ch"));
    let mut aux = strips_in(tree, "auxin");
    aux.extend(strips_in(tree, "fxrtn"));
    page("aux-fx", "Aux and FX", aux);
    page("buses", "Buses", strips_in(tree, "bus"));
    page("matrix", "Matrix", strips_in(tree, "mtx"));
    page("main", "Main", strips_in(tree, "main"));
    page("dca", "DCAs", strips_in(tree, "dca"));
    // Mute groups: a switch only.
    let groups: Vec<Strip> = tree
        .children(Some("mutegroup"))
        .map(|g| Strip {
            id: g.path.clone(),
            name: g.name.clone(),
            number_label: number_label(&g.path),
            fader: None,
            toggle: tree
                .params_under(&g.path)
                .find(|p| p.kind == ParamKind::Toggle)
                .map(|p| p.path.clone()),
            switch_kind: SwitchKind::Mute,
            solo: None,
            pan: None,
            name_param: None,
            sends: None,
            meter: None,
        })
        .collect();
    page("mute-groups", "Mute groups", groups);
    // Sends on fader: one page per bus, every input's send to it.
    for bus in tree.children(Some("bus")) {
        let n = bus.path.rsplit('/').next().unwrap_or("");
        let mut strips = Vec::new();
        for src in ["ch", "auxin", "fxrtn"] {
            for g in tree.children(Some(src)) {
                let send = format!("{}/send/{n}", g.path);
                let level = format!("{send}/level");
                if tree.param(&level).is_none() {
                    continue;
                }
                strips.push(Strip {
                    id: send.clone(),
                    name: g.name.clone(),
                    number_label: number_label(&g.path),
                    fader: Some(level),
                    toggle: Some(format!("{send}/on")).filter(|p| tree.param(p).is_some()),
                    switch_kind: SwitchKind::SendOn,
                    solo: None,
                    pan: None,
                    name_param: None,
                    sends: None,
                    meter: meter_for(&g.path),
                });
            }
        }
        page(
            &format!("sends-{}", bus.path.replace('/', "-")),
            &format!("Sends to {}", bus.name),
            strips,
        );
    }
    out
}

/// How to show a control that is not part of a strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ControlStyle {
    /// A level or number, moved in steps.
    Slider,
    /// On or off.
    Toggle,
    /// An action.
    Button,
    /// One of a list of options.
    Choice,
    /// Text that can be changed.
    Text,
    /// Something to read only.
    Reading,
}

/// One control of a device that is not a mixer, such as a light or a Companion button.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DeviceControl {
    /// Parameter path.
    pub path: String,
    /// Spoken name.
    pub name: String,
    /// How to show it.
    pub style: ControlStyle,
    /// Names of the options, for a choice.
    pub options: Vec<String>,
    /// It asks before it acts.
    pub confirm: bool,
}

/// Controls under one heading.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ControlSection {
    /// Stable ID: the group path.
    pub id: String,
    /// Heading.
    pub title: String,
    /// Controls in reading order.
    pub controls: Vec<DeviceControl>,
}

/// A page for one top-level group of a device that is not a mixer, such as "Lights".
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ControlPage {
    /// Stable ID, for example group-light.
    pub id: String,
    /// Title.
    pub title: String,
    /// Sections in reading order.
    pub sections: Vec<ControlSection>,
}

fn control_for(p: &ParamDef) -> DeviceControl {
    DeviceControl {
        path: p.path.clone(),
        name: p.name.clone(),
        style: match p.kind {
            ParamKind::Trigger => ControlStyle::Button,
            _ if p.readonly => ControlStyle::Reading,
            ParamKind::Level | ParamKind::Number => ControlStyle::Slider,
            ParamKind::Toggle => ControlStyle::Toggle,
            ParamKind::Enum | ParamKind::Color => ControlStyle::Choice,
            ParamKind::Text => ControlStyle::Text,
            ParamKind::Meter => ControlStyle::Reading,
        },
        options: p.options.iter().map(|o| o.label.clone()).collect(),
        confirm: p.dangerous != Danger::None,
    }
}

/// Pages for whatever the strip pages and the scene list do not cover: one for each top-level
/// group. Controls that are alone in their group come first, under the page's own title, so
/// that a list of plugs is not a list of headings. Groups with several controls follow, each
/// under its own heading.
pub fn control_pages(tree: &ParamTree) -> Vec<ControlPage> {
    const STRIPS: [&str; 8] = ["ch", "auxin", "fxrtn", "bus", "mtx", "main", "dca", "mutegroup"];
    let mut out = Vec::new();
    for top in tree.children(None) {
        if STRIPS.contains(&top.path.as_str()) || top.kind == GroupKind::SceneList {
            continue;
        }
        let mut first = ControlSection {
            id: top.path.clone(),
            title: top.name.clone(),
            controls: Vec::new(),
        };
        let mut rest = Vec::new();
        for g in std::iter::once(top).chain(tree.groups_under(&top.path).filter(|g| g.path != top.path)) {
            let controls: Vec<DeviceControl> = tree
                .params()
                .iter()
                .filter(|p| p.group == g.path)
                .map(control_for)
                .collect();
            if g.path == top.path || controls.len() == 1 {
                first.controls.extend(controls);
            } else if !controls.is_empty() {
                rest.push(ControlSection {
                    id: g.path.clone(),
                    title: g.name.clone(),
                    controls,
                });
            }
        }
        if !first.controls.is_empty() {
            rest.insert(0, first);
        }
        if !rest.is_empty() {
            out.push(ControlPage {
                id: format!("group-{}", top.path),
                title: top.name.clone(),
                sections: rest,
            });
        }
    }
    out
}

/// One channel's sends to every bus, for "open sends".
pub fn channel_sends(tree: &ParamTree, channel: &str) -> Option<Page> {
    let g = tree.group(channel)?;
    let strips: Vec<Strip> = tree
        .children(Some(&format!("{channel}/send")))
        .filter_map(|s| {
            let bus = s.path.rsplit('/').next()?;
            let bus_name = tree
                .group(&format!("bus/{bus}"))
                .map(|b| b.name.clone())
                .unwrap_or_else(|| format!("Bus {bus}"));
            Some(Strip {
                id: s.path.clone(),
                name: bus_name,
                number_label: number_label(&format!("bus/{bus}")),
                fader: Some(format!("{}/level", s.path)).filter(|p| tree.param(p).is_some()),
                toggle: Some(format!("{}/on", s.path)).filter(|p| tree.param(p).is_some()),
                switch_kind: SwitchKind::SendOn,
                solo: None,
                pan: None,
                name_param: None,
                sends: None,
                meter: meter_for(channel),
            })
        })
        .collect();
    Some(Page {
        id: format!("sends-of-{}", channel.replace('/', "-")),
        title: format!("{} sends", g.name),
        strips,
    })
}

/// What kind of control a channel strip parameter needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StripControlKind {
    /// A number stepped up and down: gain, threshold, frequency.
    Number,
    /// An on or off switch.
    Switch,
    /// One of a list of options, stepped through.
    Choice,
}

/// One channel strip control.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct StripControl {
    /// Parameter path.
    pub path: String,
    /// Short label inside its section, for example "Threshold".
    pub label: String,
    /// Kind.
    pub kind: StripControlKind,
    /// Spoken when the switch is on, for example "inverted". Empty for other kinds.
    pub on_text: String,
}

/// A section of a channel strip: preamp, gate, compressor, EQ and each EQ band.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct StripSection {
    /// ID.
    pub id: String,
    /// Heading, for example "Compressor".
    pub title: String,
    /// Controls in reading order.
    pub controls: Vec<StripControl>,
}

/// The channel strip settings of one strip (preamp, high-pass, gate, compressor, EQ), as
/// sections in reading order. Empty when the device has none for this strip.
pub fn channel_strip(tree: &ParamTree, strip: &str) -> Vec<StripSection> {
    let Some(g) = tree.group(strip) else {
        return vec![];
    };
    let strip_name = g.name.clone();
    let mut out: Vec<StripSection> = Vec::new();
    for p in tree.params_under(strip) {
        if !p.tags.iter().any(|t| t == "dsp") {
            continue;
        }
        let sub = p
            .group
            .strip_prefix(strip)
            .unwrap_or("")
            .trim_start_matches('/')
            .to_string();
        // Spoken heading chain below the strip, for example ["EQ", "band 1"].
        let mut chain = Vec::new();
        let mut path = strip.to_string();
        for seg in sub.split('/').filter(|s| !s.is_empty()) {
            path = format!("{path}/{seg}");
            if let Some(gr) = tree.group(&path) {
                chain.push(gr.name.clone());
            }
        }
        let mut title = if sub.is_empty() {
            "Preamp".to_string()
        } else {
            chain.join(" ")
        };
        if let Some(c) = title.get_mut(0..1) {
            c.make_ascii_uppercase();
        }
        let prefix = format!("{strip_name} {}", chain.join(" "));
        let rest = p
            .name
            .strip_prefix(prefix.trim_end())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let rest = rest.unwrap_or(&p.name);
        let mut label = rest.to_string();
        if let Some(c) = label.get_mut(0..1) {
            c.make_ascii_uppercase();
        }
        let (kind, on_text) = match p.kind {
            ParamKind::Toggle => (
                StripControlKind::Switch,
                p.toggle_labels
                    .as_ref()
                    .map(|l| l.on.clone())
                    .unwrap_or_else(|| "on".into()),
            ),
            ParamKind::Enum => (StripControlKind::Choice, String::new()),
            _ => (StripControlKind::Number, String::new()),
        };
        let id = format!("{strip}-strip-{}", sub.replace('/', "-"));
        let ctl = StripControl {
            path: p.path.clone(),
            label,
            kind,
            on_text,
        };
        match out.iter_mut().find(|s| s.id == id) {
            Some(s) => s.controls.push(ctl),
            None => out.push(StripSection {
                id,
                title,
                controls: vec![ctl],
            }),
        }
    }
    out
}

/// One EQ band for the EQ screen.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EqBandView {
    /// Band number from 1.
    pub index: u32,
    /// Spoken summary, for example "Band 1, parametric, 1 kilohertz, plus 3 dB, Q 1.4".
    pub summary: String,
    /// Type parameter path, empty if bands have a fixed type.
    pub type_path: String,
    /// Frequency parameter path.
    pub freq_path: String,
    /// Gain parameter path.
    pub gain_path: String,
    /// Width parameter path, empty if none.
    pub q_path: String,
    /// Frequency position 0 to 1 on the log axis, for drawing.
    pub x: f64,
    /// Gain in dB, for drawing.
    pub gain_db: f64,
}

/// The whole EQ of one strip: the same screen for every mixer.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EqView {
    /// On or off switch path, empty if none.
    pub on_path: String,
    /// True if the EQ is on.
    pub on: bool,
    /// One spoken description of the whole EQ.
    pub summary: String,
    /// Bands.
    pub bands: Vec<EqBandView>,
    /// Combined response in dB from 20 Hz to 20 kHz, log spaced, for drawing.
    pub curve: Vec<f64>,
}

/// Number of points in an EQ curve.
pub const EQ_CURVE_POINTS: usize = 96;

/// Builds the EQ view from the neutral parameter names. None if the strip has no EQ.
pub fn eq_view(
    tree: &ParamTree,
    strip: &str,
    value: &dyn Fn(&str) -> Option<Value>,
    fmt: FormatOptions,
) -> Option<EqView> {
    use sb_model::{EqBand, EqKind, eq_curve};
    let strip_name = tree.group(strip)?.name.clone();
    let say = |path: &str| -> Option<String> {
        let def = tree.param(path)?;
        Some(speak_value(def, &value(path)?, fmt))
    };
    let num = |path: &str| value(path).and_then(|v| v.as_number());
    let mut bands = Vec::new();
    let mut shapes = Vec::new();
    for i in 1..=64u32 {
        let base = format!("{strip}/eq/{i}");
        let f_path = format!("{base}/f");
        if tree.param(&f_path).is_none() {
            break;
        }
        let t_path = format!("{base}/type");
        let g_path = format!("{base}/g");
        let q_path = format!("{base}/q");
        let kind = match value(&t_path) {
            Some(Value::Enum(k)) => EqKind::from_key(&k).unwrap_or(EqKind::Peak),
            _ => EqKind::Peak,
        };
        let freq = num(&f_path).unwrap_or(1000.0);
        let gain = num(&g_path).unwrap_or(0.0);
        let q = num(&q_path).unwrap_or(1.0);
        let mut parts = vec![format!("Band {i}")];
        parts.extend(say(&t_path));
        parts.extend(say(&f_path));
        if !matches!(kind, EqKind::LowCut | EqKind::HighCut | EqKind::Notch) {
            parts.extend(say(&g_path));
        }
        if let Some(q) = say(&q_path) {
            parts.push(format!("Q {q}"));
        }
        let (min, max) = tree
            .param(&f_path)
            .and_then(|d| d.range)
            .map(|r| (r.min, r.max))
            .unwrap_or((20.0, 20000.0));
        bands.push(EqBandView {
            index: i,
            summary: parts.join(", "),
            type_path: Some(t_path).filter(|p| tree.param(p).is_some()).unwrap_or_default(),
            freq_path: f_path,
            gain_path: g_path,
            q_path: Some(q_path).filter(|p| tree.param(p).is_some()).unwrap_or_default(),
            x: ((freq / min).ln() / (max / min).ln()).clamp(0.0, 1.0),
            gain_db: gain,
        });
        shapes.push(EqBand { kind, freq, gain, q });
    }
    if bands.is_empty() {
        return None;
    }
    let on_path = format!("{strip}/eq/on");
    let on = value(&on_path).and_then(|v| v.as_bool()).unwrap_or(true);
    let on_path = Some(on_path).filter(|p| tree.param(p).is_some()).unwrap_or_default();
    let curve = if on {
        eq_curve(&shapes, 20.0, 20000.0, EQ_CURVE_POINTS)
    } else {
        vec![0.0; EQ_CURVE_POINTS]
    };
    let mut summary = format!("{strip_name} EQ {}", if on { "on" } else { "off" });
    summary.push_str(&format!(", {} bands.", bands.len()));
    for b in &bands {
        summary.push(' ');
        summary.push_str(&b.summary);
        summary.push('.');
    }
    Some(EqView {
        on_path,
        on,
        summary,
        bands,
        curve: curve.into_iter().map(|c| (c * 10.0).round() / 10.0).collect(),
    })
}

/// A compressor or gate of one strip, for drawing its transfer curve.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DynamicsView {
    /// "compressor" or "gate".
    pub kind: String,
    /// Heading, for example "Compressor".
    pub title: String,
    /// On or off switch path, empty if none.
    pub on_path: String,
    /// True if it is on.
    pub on: bool,
    /// One spoken description, for example "Compressor on, threshold minus 20 dB, ratio 4 to 1".
    pub summary: String,
    /// Threshold in dB, for the marker.
    pub threshold_db: f64,
    /// Input levels in dB, evenly spaced from -60 to 0, for drawing.
    pub curve_in: Vec<f64>,
    /// Output level in dB for each input level.
    pub curve_out: Vec<f64>,
    /// Gain reduction meter path, empty when the device has none.
    pub gr_path: String,
    /// Its settings in reading order, the same rows as the channel strip screen.
    pub controls: Vec<StripControl>,
}

/// Lowest input shown on a transfer curve, in dB.
pub const DYN_FLOOR_DB: f64 = -60.0;

/// Builds the compressor (`section` "dyn") or gate ("gate") view of a strip. None if the strip
/// has no such section.
pub fn dynamics_view(
    tree: &ParamTree,
    strip: &str,
    section: &str,
    value: &dyn Fn(&str) -> Option<Value>,
    fmt: FormatOptions,
) -> Option<DynamicsView> {
    use sb_model::{Compressor, Gate, compressor_out_db, gate_out_db, transfer_curve};
    let (kind, title) = match section {
        "dyn" => ("compressor", "Compressor"),
        "gate" => ("gate", "Gate"),
        _ => return None,
    };
    let base = format!("{strip}/{section}");
    let thr_path = format!("{base}/thr");
    tree.param(&thr_path)?;
    let num = |leaf: &str| value(&format!("{base}/{leaf}")).and_then(|v| v.as_number());
    let say = |leaf: &str| -> Option<String> {
        let path = format!("{base}/{leaf}");
        let def = tree.param(&path)?;
        Some(speak_value(def, &value(&path)?, fmt))
    };
    let on_path = format!("{base}/on");
    let on = value(&on_path).and_then(|v| v.as_bool()).unwrap_or(true);
    let on_path = Some(on_path).filter(|p| tree.param(p).is_some()).unwrap_or_default();
    let threshold = num("thr").unwrap_or(0.0);
    let pts = if section == "dyn" {
        let ratio = match value(&format!("{base}/ratio")) {
            Some(Value::Enum(k)) => k.parse::<f64>().unwrap_or(1.0),
            Some(v) => v.as_number().unwrap_or(1.0),
            None => 1.0,
        };
        let c = Compressor {
            threshold,
            ratio,
            knee: num("knee").unwrap_or(0.0),
            makeup: num("mgain").unwrap_or(0.0),
        };
        transfer_curve(|x| if on { compressor_out_db(&c, x) } else { x }, DYN_FLOOR_DB, 0.0, 61)
    } else {
        let g = Gate {
            threshold,
            range: num("range").unwrap_or(0.0),
        };
        transfer_curve(|x| if on { gate_out_db(&g, x) } else { x }, DYN_FLOOR_DB, 0.0, 61)
    };
    let mut parts = vec![format!("{title} {}", if on { "on" } else { "off" })];
    let leaves: &[(&str, &str)] = if section == "dyn" {
        &[
            ("thr", "threshold"),
            ("ratio", "ratio"),
            ("knee", "knee"),
            ("mgain", "make-up gain"),
        ]
    } else {
        &[("thr", "threshold"), ("range", "range")]
    };
    for (leaf, name) in leaves {
        if let Some(v) = say(leaf) {
            parts.push(format!("{name} {v}"));
        }
    }
    let gr_path = format!("{base}/gr");
    let gr_path = Some(gr_path).filter(|p| tree.param(p).is_some()).unwrap_or_default();
    let id = format!("{strip}-strip-{section}");
    let controls = channel_strip(tree, strip)
        .into_iter()
        .find(|s| s.id == id)
        .map(|s| s.controls)
        .unwrap_or_default();
    Some(DynamicsView {
        kind: kind.into(),
        title: title.into(),
        on_path,
        on,
        summary: parts.join(", ") + ".",
        threshold_db: threshold,
        curve_in: pts.iter().map(|p| p.0).collect(),
        curve_out: pts.iter().map(|p| (p.1 * 10.0).round() / 10.0).collect(),
        gr_path,
        controls,
    })
}

/// Computes the strip's label and value from current values.
pub fn strip_state(
    tree: &ParamTree,
    strip: &Strip,
    value: &dyn Fn(&str) -> Option<Value>,
    fmt: FormatOptions,
) -> StripState {
    let label = if strip.name.eq_ignore_ascii_case(&strip.number_label) {
        strip.name.clone()
    } else {
        format!("{}, {}", strip.name, strip.number_label)
    };
    let mut parts = Vec::new();
    let mut level_db = None;
    if let Some(f) = &strip.fader
        && let (Some(def), Some(v)) = (tree.param(f), value(f))
    {
        parts.push(speak_value(def, &v, fmt));
        level_db = v.as_number();
    }
    let switch_on = strip.toggle.as_deref().and_then(value).and_then(|v| v.as_bool());
    let attention = match (strip.switch_kind, switch_on) {
        (SwitchKind::Mute, Some(true)) => {
            parts.push("muted".into());
            true
        }
        (SwitchKind::SendOn, Some(false)) => {
            parts.push("send off".into());
            true
        }
        (SwitchKind::Mute, Some(false)) if strip.fader.is_none() => {
            parts.push("unmuted".into());
            false
        }
        _ => false,
    };
    let soloed = strip
        .solo
        .as_deref()
        .and_then(value)
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if soloed {
        parts.push("soloed".into());
    }
    let pan = strip
        .pan
        .as_deref()
        .and_then(|p| Some(speak_value(tree.param(p)?, &value(p)?, fmt)));
    if parts.is_empty() {
        parts.push("value not known yet".into());
    }
    StripState {
        label,
        value: parts.join(", "),
        level_db,
        level_position: level_db.map(position_for_db),
        attention,
        soloed,
        pan,
    }
}

/// A drawing position from 0 to 1 for a dB level, using the X32-style fader law shape.
/// For drawing only; the device's own law is applied in its driver.
pub fn position_for_db(db: f64) -> f64 {
    if db == f64::NEG_INFINITY || db <= -90.0 {
        0.0
    } else if db >= 10.0 {
        1.0
    } else if db >= -10.0 {
        (db + 30.0) / 40.0
    } else if db >= -30.0 {
        (db + 50.0) / 80.0
    } else if db >= -60.0 {
        (db + 70.0) / 160.0
    } else {
        (db + 90.0) / 480.0
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use sb_model::Group;

    use super::*;

    fn group(t: &mut ParamTree, path: &str, name: &str, parent: Option<&str>, kind: GroupKind) {
        t.add_group(Group {
            path: path.into(),
            name: name.into(),
            kind,
            parent: parent.map(Into::into),
            roles: BTreeMap::new(),
        });
    }

    fn param(t: &mut ParamTree, path: &str, kind: ParamKind, name: &str) {
        t.add_param(ParamDef::new(path, kind, name));
    }

    #[test]
    fn other_devices_get_a_page_for_each_group() {
        let mut t = ParamTree::new();
        group(&mut t, "ch", "Channels", None, GroupKind::Device);
        param(&mut t, "ch/x", ParamKind::Number, "Not here");
        group(&mut t, "scene", "Scenes", None, GroupKind::SceneList);
        param(&mut t, "scene/1", ParamKind::Trigger, "Not here");
        group(&mut t, "empty", "Empty", None, GroupKind::Device);
        group(&mut t, "light", "Lights", None, GroupKind::Device);
        for (g, name) in [("light/a", "Hall"), ("light/b", "Stage")] {
            group(&mut t, g, name, Some("light"), GroupKind::Device);
            param(&mut t, &format!("{g}/on"), ParamKind::Toggle, name);
        }
        param(&mut t, "light/a/level", ParamKind::Number, "Hall brightness");
        group(&mut t, "button", "Buttons", None, GroupKind::Device);
        let mut go = ParamDef::new("button/go", ParamKind::Trigger, "Go live");
        go.dangerous = Danger::Confirm;
        t.add_param(go);
        let mut state = ParamDef::new("button/go-state", ParamKind::Text, "Go live state");
        state.readonly = true;
        t.add_param(state);

        let pages = control_pages(&t);
        let shape: Vec<String> = pages
            .iter()
            .flat_map(|p| p.sections.iter().map(move |s| (p, s)))
            .map(|(p, s)| {
                let names: Vec<&str> = s.controls.iter().map(|c| c.name.as_str()).collect();
                format!("{}, {}: {}", p.id, s.title, names.join(", "))
            })
            .collect();
        assert_eq!(
            shape,
            [
                "group-light, Lights: Stage",
                "group-light, Hall: Hall, Hall brightness",
                "group-button, Buttons: Go live, Go live state",
            ]
        );
        let c = &pages[1].sections[0].controls;
        assert_eq!((c[0].style, c[0].confirm), (ControlStyle::Button, true));
        assert_eq!((c[1].style, c[1].confirm), (ControlStyle::Reading, false));
    }
}
