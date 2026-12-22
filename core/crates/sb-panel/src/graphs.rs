// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! The channel strip, EQ and dynamics views (spec 9.4): the settings of one strip in reading
//! order, the EQ response with a spoken summary of every band, and the transfer curve of a
//! compressor or gate. Built from neutral parameter names, so every mixer gets the same
//! screens, and shared by the apps (through sb-ffi) and the server's web clients.

use sb_model::{FormatOptions, ParamKind, ParamTree, Value, speak_value};
use serde::Serialize;

/// What kind of control a channel strip parameter needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum StripControlKind {
    /// A number stepped up and down: gain, threshold, frequency.
    Number,
    /// An on or off switch.
    Switch,
    /// One of a list of options, stepped through.
    Choice,
}

/// One channel strip control.
#[derive(Debug, Clone, PartialEq, Serialize)]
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
#[derive(Debug, Clone, PartialEq, Serialize)]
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
#[derive(Debug, Clone, PartialEq, Serialize)]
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
#[derive(Debug, Clone, PartialEq, Serialize)]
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
#[derive(Debug, Clone, PartialEq, Serialize)]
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
