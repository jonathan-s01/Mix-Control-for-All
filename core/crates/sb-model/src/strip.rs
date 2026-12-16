// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Device-neutral channel strip: preamp, high-pass, gate, dynamics and EQ.
//!
//! Every mixer has some subset of these. A driver describes what its strips have with a
//! [`StripCaps`] and maps the canonical parameter paths below onto its own addresses. The
//! parameter definitions, spoken names, groups, steps and ranges are built here once, so
//! every mixer reads and sounds the same and the apps need only one channel strip screen
//! and one EQ screen.
//!
//! Canonical paths below a strip group (for example `ch/01`):
//! `gain`, `phantom`, `trim`, `invert`; `hpf/on`, `hpf/freq`; `gate/{on,thr,range,attack,hold,release}`;
//! `dyn/{on,thr,ratio,knee,mgain,attack,hold,release,mix,auto}`; `eq/on`, `eq/N/{type,f,g,q}`
//! with N from 1. These names are stable: panels and dashboards bind to them.

use std::collections::BTreeMap;

use crate::param::{Danger, EnumOption, ParamDef, ParamKind, Range, Steps, ToggleLabels, Unit};
use crate::tree::{Group, GroupKind, ParamTree};

/// A number's range, scale and step sizes, in display units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NumSpec {
    /// Lowest value.
    pub min: f64,
    /// Highest value.
    pub max: f64,
    /// True for a logarithmic scale; steps are then octave fractions.
    pub log: bool,
    /// Unit.
    pub unit: Unit,
    /// Fine step.
    pub fine: f64,
    /// Coarse step.
    pub coarse: f64,
}

/// A fixed list of choices: key and spoken label.
pub type Choices = Vec<(String, String)>;

/// Kinds of EQ band, with fixed keys so every device speaks them the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EqKind {
    /// High-pass filter.
    LowCut,
    /// Low shelf.
    LowShelf,
    /// Peaking bell.
    Peak,
    /// Vowel (X32 style narrow peak).
    Vowel,
    /// High shelf.
    HighShelf,
    /// Low-pass filter.
    HighCut,
    /// Notch.
    Notch,
}

impl EqKind {
    /// Stable key.
    pub fn key(self) -> &'static str {
        match self {
            Self::LowCut => "lcut",
            Self::LowShelf => "lshv",
            Self::Peak => "peq",
            Self::Vowel => "veq",
            Self::HighShelf => "hshv",
            Self::HighCut => "hcut",
            Self::Notch => "notch",
        }
    }

    /// Spoken label.
    pub fn label(self) -> &'static str {
        match self {
            Self::LowCut => "low cut",
            Self::LowShelf => "low shelf",
            Self::Peak => "parametric",
            Self::Vowel => "vowel",
            Self::HighShelf => "high shelf",
            Self::HighCut => "high cut",
            Self::Notch => "notch",
        }
    }

    /// From a stable key.
    pub fn from_key(k: &str) -> Option<Self> {
        [
            Self::LowCut,
            Self::LowShelf,
            Self::Peak,
            Self::Vowel,
            Self::HighShelf,
            Self::HighCut,
            Self::Notch,
        ]
        .into_iter()
        .find(|x| x.key() == k)
    }
}

/// Preamp and input stage.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PreampCaps {
    /// Analogue preamp gain.
    pub gain: Option<NumSpec>,
    /// 48 volt phantom power switch.
    pub phantom: bool,
    /// Digital trim.
    pub trim: Option<NumSpec>,
    /// Polarity invert switch.
    pub invert: bool,
}

/// Gate or expander.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GateCaps {
    /// Threshold.
    pub thr: Option<NumSpec>,
    /// Range (depth).
    pub range: Option<NumSpec>,
    /// Attack time.
    pub attack: Option<NumSpec>,
    /// Hold time.
    pub hold: Option<NumSpec>,
    /// Release time.
    pub release: Option<NumSpec>,
}

/// Compressor.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DynCaps {
    /// Threshold.
    pub thr: Option<NumSpec>,
    /// Ratio choices.
    pub ratio: Option<Choices>,
    /// Knee.
    pub knee: Option<NumSpec>,
    /// Make-up gain.
    pub makeup: Option<NumSpec>,
    /// Attack time.
    pub attack: Option<NumSpec>,
    /// Hold time.
    pub hold: Option<NumSpec>,
    /// Release time.
    pub release: Option<NumSpec>,
    /// Dry/wet mix.
    pub mix: Option<NumSpec>,
    /// Auto time switch.
    pub auto: bool,
}

/// Equaliser.
#[derive(Debug, Clone, PartialEq)]
pub struct EqCaps {
    /// Number of bands.
    pub bands: usize,
    /// Band types a band can take. Empty means every band is a plain bell.
    pub types: Vec<EqKind>,
    /// Frequency.
    pub freq: NumSpec,
    /// Gain.
    pub gain: NumSpec,
    /// Width (Q). None if bands have no adjustable width.
    pub q: Option<NumSpec>,
}

/// What one strip has. A driver fills this in per strip type.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StripCaps {
    /// Preamp.
    pub preamp: Option<PreampCaps>,
    /// High-pass filter frequency range, if the strip has a separate high-pass.
    pub hpf: Option<NumSpec>,
    /// Gate.
    pub gate: Option<GateCaps>,
    /// Compressor.
    pub dynamics: Option<DynCaps>,
    /// EQ.
    pub eq: Option<EqCaps>,
}

fn num(path: &str, name: &str, s: &NumSpec) -> ParamDef {
    let mut d = ParamDef::new(path, ParamKind::Number, name);
    d.unit = s.unit;
    d.range = Some(Range { min: s.min, max: s.max });
    d.log = s.log;
    d.steps = Some(Steps {
        fine: s.fine,
        coarse: s.coarse,
    });
    d
}

fn choice(path: &str, name: &str, opts: &[(String, String)]) -> ParamDef {
    let mut d = ParamDef::new(path, ParamKind::Enum, name);
    d.options = opts
        .iter()
        .map(|(k, l)| EnumOption {
            key: k.clone(),
            label: l.clone(),
        })
        .collect();
    d
}

fn switch(path: &str, name: &str, on: &str, off: &str) -> ParamDef {
    let mut d = ParamDef::new(path, ParamKind::Toggle, name);
    d.toggle_labels = Some(ToggleLabels {
        on: on.into(),
        off: off.into(),
    });
    d
}

/// Builder state while adding one strip.
struct Adder<'a> {
    tree: &'a mut ParamTree,
    strip: String,
    strip_name: String,
}

impl Adder<'_> {
    /// Ensures the group chain below the strip and returns its spoken prefix.
    fn group(&mut self, segs: &[(String, String)]) -> String {
        let mut parent = self.strip.clone();
        let mut spoken = self.strip_name.clone();
        for (seg, label) in segs {
            let path = format!("{parent}/{seg}");
            spoken = format!("{spoken} {label}");
            if self.tree.group(&path).is_none() {
                self.tree.add_group(Group {
                    path: path.clone(),
                    name: label.clone(),
                    kind: GroupKind::Device,
                    parent: Some(parent.clone()),
                    roles: BTreeMap::new(),
                });
            }
            parent = path;
        }
        spoken
    }

    fn add(&mut self, mut d: ParamDef, tag: &str) {
        d.tags = vec!["dsp".into(), tag.into()];
        self.tree.add_param(d);
    }

    fn numbers(&mut self, sub: &[(String, String)], spoken: &str, items: &[(&str, &str, &str, Option<&NumSpec>)]) {
        let base: String = sub.iter().fold(self.strip.clone(), |p, (s, _)| format!("{p}/{s}"));
        for (leaf, label, tag, spec) in items {
            if let Some(s) = spec {
                let d = num(&format!("{base}/{leaf}"), &format!("{spoken} {label}"), s);
                self.add(d, tag);
            }
        }
    }
}

impl StripCaps {
    /// True if the strip has no channel strip parameters at all.
    pub fn is_empty(&self) -> bool {
        self.preamp.is_none()
            && self.hpf.is_none()
            && self.gate.is_none()
            && self.dynamics.is_none()
            && self.eq.is_none()
    }

    /// Canonical paths this strip has, relative to the strip group, in reading order.
    pub fn paths(&self) -> Vec<String> {
        let mut t = ParamTree::new();
        self.add_to_tree(&mut t, "s/1", "s");
        t.params()
            .iter()
            .map(|p| p.path.strip_prefix("s/1/").unwrap_or(&p.path).to_string())
            .collect()
    }

    /// Adds the groups and parameters for one strip. `strip` is the strip group path (for
    /// example `ch/01`) and `strip_name` its spoken name (for example "Vocal 1").
    pub fn add_to_tree(&self, tree: &mut ParamTree, strip: &str, strip_name: &str) {
        let mut a = Adder {
            tree,
            strip: strip.into(),
            strip_name: strip_name.into(),
        };
        let sn = strip_name.to_string();
        if let Some(p) = &self.preamp {
            let g = |leaf: &str| format!("{strip}/{leaf}");
            if let Some(s) = &p.gain {
                let d = num(&g("gain"), &format!("{sn} preamp gain"), s);
                a.add(d, "gain");
            }
            if p.phantom {
                let mut d = switch(
                    &g("phantom"),
                    &format!("{sn} 48 volt phantom power"),
                    "phantom power on",
                    "phantom power off",
                );
                d.dangerous = Danger::Confirm;
                a.add(d, "phantom");
            }
            if let Some(s) = &p.trim {
                let d = num(&g("trim"), &format!("{sn} trim"), s);
                a.add(d, "trim");
            }
            if p.invert {
                let d = switch(&g("invert"), &format!("{sn} polarity invert"), "inverted", "normal");
                a.add(d, "invert");
            }
        }
        if let Some(f) = &self.hpf {
            let sub = [("hpf".to_string(), "high-pass".to_string())];
            let spoken = a.group(&sub);
            a.add(
                switch(&format!("{strip}/hpf/on"), &format!("{spoken} on"), "on", "off"),
                "on",
            );
            a.add(
                num(&format!("{strip}/hpf/freq"), &format!("{spoken} frequency"), f),
                "freq",
            );
        }
        if let Some(c) = &self.gate {
            let sub = [("gate".to_string(), "gate".to_string())];
            let spoken = a.group(&sub);
            a.add(
                switch(&format!("{strip}/gate/on"), &format!("{spoken} on"), "on", "off"),
                "on",
            );
            a.numbers(
                &sub,
                &spoken,
                &[
                    ("thr", "threshold", "thr", c.thr.as_ref()),
                    ("range", "range", "range", c.range.as_ref()),
                    ("attack", "attack", "attack", c.attack.as_ref()),
                    ("hold", "hold", "hold", c.hold.as_ref()),
                    ("release", "release", "release", c.release.as_ref()),
                ],
            );
        }
        if let Some(c) = &self.dynamics {
            let sub = [("dyn".to_string(), "compressor".to_string())];
            let spoken = a.group(&sub);
            a.add(
                switch(&format!("{strip}/dyn/on"), &format!("{spoken} on"), "on", "off"),
                "on",
            );
            a.numbers(&sub, &spoken, &[("thr", "threshold", "thr", c.thr.as_ref())]);
            if let Some(r) = &c.ratio {
                a.add(
                    choice(&format!("{strip}/dyn/ratio"), &format!("{spoken} ratio"), r),
                    "ratio",
                );
            }
            a.numbers(
                &sub,
                &spoken,
                &[
                    ("knee", "knee", "knee", c.knee.as_ref()),
                    ("mgain", "make-up gain", "mgain", c.makeup.as_ref()),
                    ("attack", "attack", "attack", c.attack.as_ref()),
                    ("hold", "hold", "hold", c.hold.as_ref()),
                    ("release", "release", "release", c.release.as_ref()),
                    ("mix", "mix", "mix", c.mix.as_ref()),
                ],
            );
            if c.auto {
                a.add(
                    switch(&format!("{strip}/dyn/auto"), &format!("{spoken} auto"), "on", "off"),
                    "auto",
                );
            }
        }
        if let Some(e) = &self.eq {
            let sub = [("eq".to_string(), "EQ".to_string())];
            let spoken = a.group(&sub);
            a.add(
                switch(&format!("{strip}/eq/on"), &format!("{spoken} on"), "on", "off"),
                "on",
            );
            let types: Choices = e.types.iter().map(|k| (k.key().into(), k.label().into())).collect();
            for b in 1..=e.bands {
                let bsub = [
                    ("eq".to_string(), "EQ".to_string()),
                    (b.to_string(), format!("band {b}")),
                ];
                let bs = a.group(&bsub);
                let base = format!("{strip}/eq/{b}");
                if !types.is_empty() {
                    a.add(choice(&format!("{base}/type"), &format!("{bs} type"), &types), "type");
                }
                a.add(num(&format!("{base}/f"), &format!("{bs} frequency"), &e.freq), "freq");
                a.add(num(&format!("{base}/g"), &format!("{bs} gain"), &e.gain), "gain");
                if let Some(q) = &e.q {
                    a.add(num(&format!("{base}/q"), &format!("{bs} width Q"), q), "q");
                }
            }
        }
    }
}

/// One EQ band's settings, for drawing and speaking a response.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EqBand {
    /// Band type.
    pub kind: EqKind,
    /// Frequency in Hz.
    pub freq: f64,
    /// Gain in dB (ignored by cut filters).
    pub gain: f64,
    /// Width Q.
    pub q: f64,
}

/// Magnitude in dB of one band at `f` Hz, from the standard biquad formulas, with a 48 kHz
/// sample rate. An approximation of what any console does: close enough to draw and to
/// describe, not to match a console's own curve exactly.
pub fn band_response_db(b: &EqBand, f: f64) -> f64 {
    use std::f64::consts::PI;
    let fs = 48_000.0;
    let w0 = 2.0 * PI * (b.freq.clamp(1.0, fs / 2.1)) / fs;
    let q = b.q.max(0.1);
    let a_lin = 10f64.powf(b.gain / 40.0);
    let (sin, cos) = w0.sin_cos();
    let alpha = sin / (2.0 * q);
    let (b0, b1, b2, a0, a1, a2) = match b.kind {
        EqKind::Peak | EqKind::Vowel => (
            1.0 + alpha * a_lin,
            -2.0 * cos,
            1.0 - alpha * a_lin,
            1.0 + alpha / a_lin,
            -2.0 * cos,
            1.0 - alpha / a_lin,
        ),
        EqKind::LowShelf => {
            let s = 2.0 * a_lin.sqrt() * alpha;
            (
                a_lin * ((a_lin + 1.0) - (a_lin - 1.0) * cos + s),
                2.0 * a_lin * ((a_lin - 1.0) - (a_lin + 1.0) * cos),
                a_lin * ((a_lin + 1.0) - (a_lin - 1.0) * cos - s),
                (a_lin + 1.0) + (a_lin - 1.0) * cos + s,
                -2.0 * ((a_lin - 1.0) + (a_lin + 1.0) * cos),
                (a_lin + 1.0) + (a_lin - 1.0) * cos - s,
            )
        }
        EqKind::HighShelf => {
            let s = 2.0 * a_lin.sqrt() * alpha;
            (
                a_lin * ((a_lin + 1.0) + (a_lin - 1.0) * cos + s),
                -2.0 * a_lin * ((a_lin - 1.0) + (a_lin + 1.0) * cos),
                a_lin * ((a_lin + 1.0) + (a_lin - 1.0) * cos - s),
                (a_lin + 1.0) - (a_lin - 1.0) * cos + s,
                2.0 * ((a_lin - 1.0) - (a_lin + 1.0) * cos),
                (a_lin + 1.0) - (a_lin - 1.0) * cos - s,
            )
        }
        EqKind::LowCut => (
            (1.0 + cos) / 2.0,
            -(1.0 + cos),
            (1.0 + cos) / 2.0,
            1.0 + alpha,
            -2.0 * cos,
            1.0 - alpha,
        ),
        EqKind::HighCut => (
            (1.0 - cos) / 2.0,
            1.0 - cos,
            (1.0 - cos) / 2.0,
            1.0 + alpha,
            -2.0 * cos,
            1.0 - alpha,
        ),
        EqKind::Notch => (1.0, -2.0 * cos, 1.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
    };
    let w = 2.0 * PI * f / fs;
    let (c1, s1) = (w.cos(), w.sin());
    let (c2, s2) = ((2.0 * w).cos(), (2.0 * w).sin());
    let num_re = b0 + b1 * c1 + b2 * c2;
    let num_im = -(b1 * s1 + b2 * s2);
    let den_re = a0 + a1 * c1 + a2 * c2;
    let den_im = -(a1 * s1 + a2 * s2);
    let mag = ((num_re * num_re + num_im * num_im) / (den_re * den_re + den_im * den_im)).sqrt();
    20.0 * mag.max(1e-9).log10()
}

/// Combined response in dB at `points` log-spaced frequencies from `lo` to `hi` Hz.
pub fn eq_curve(bands: &[EqBand], lo: f64, hi: f64, points: usize) -> Vec<f64> {
    let n = points.max(2);
    (0..n)
        .map(|i| {
            let f = lo * (hi / lo).powf(i as f64 / (n - 1) as f64);
            bands.iter().map(|b| band_response_db(b, f)).sum()
        })
        .collect()
}

/// A compressor's static settings. All values in dB except `ratio`, which is N in "N to 1".
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Compressor {
    /// Level in dBFS where compression starts.
    pub threshold: f64,
    /// Compression ratio, N in "N to 1".
    pub ratio: f64,
    /// Soft knee width in dB. Zero or less means a hard knee.
    pub knee: f64,
    /// Make-up gain in dB, added to the output.
    pub makeup: f64,
}

/// A gate's static settings. All values in dB.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gate {
    /// Level in dBFS below which the gate attenuates.
    pub threshold: f64,
    /// Attenuation in dB below the threshold. Its sign is ignored.
    pub range: f64,
}

/// Output in dB for a compressor at `input` dB, with make-up added.
pub fn compressor_out_db(c: &Compressor, input: f64) -> f64 {
    if c.ratio <= 1.0 {
        return input + c.makeup;
    }
    let out = if c.knee <= 0.0 {
        if input <= c.threshold {
            input
        } else {
            c.threshold + (input - c.threshold) / c.ratio
        }
    } else if 2.0 * (input - c.threshold) < -c.knee {
        input
    } else if 2.0 * (input - c.threshold) > c.knee {
        c.threshold + (input - c.threshold) / c.ratio
    } else {
        input + (1.0 / c.ratio - 1.0) * (input - c.threshold + c.knee / 2.0).powi(2) / (2.0 * c.knee)
    };
    out + c.makeup
}

/// Output in dB for a gate at `input` dB: unchanged at or above the threshold, otherwise
/// attenuated by the range.
pub fn gate_out_db(g: &Gate, input: f64) -> f64 {
    if input >= g.threshold {
        input
    } else {
        input - g.range.abs()
    }
}

/// `points.max(2)` evenly spaced inputs from `lo` to `hi` inclusive, each paired with
/// `f(input)`.
pub fn transfer_curve(f: impl Fn(f64) -> f64, lo: f64, hi: f64, points: usize) -> Vec<(f64, f64)> {
    let n = points.max(2);
    (0..n)
        .map(|i| {
            let x = lo + (hi - lo) * i as f64 / (n - 1) as f64;
            (x, f(x))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(min: f64, max: f64, unit: Unit) -> NumSpec {
        NumSpec {
            min,
            max,
            log: false,
            unit,
            fine: 1.0,
            coarse: 5.0,
        }
    }

    #[test]
    fn caps_build_params_with_stable_paths_and_names() {
        let caps = StripCaps {
            preamp: Some(PreampCaps {
                gain: Some(n(0.0, 60.0, Unit::Db)),
                phantom: true,
                ..Default::default()
            }),
            eq: Some(EqCaps {
                bands: 2,
                types: vec![EqKind::LowShelf, EqKind::Peak],
                freq: NumSpec {
                    log: true,
                    ..n(20.0, 20000.0, Unit::Hz)
                },
                gain: n(-12.0, 12.0, Unit::Db),
                q: None,
            }),
            ..Default::default()
        };
        let mut t = ParamTree::new();
        caps.add_to_tree(&mut t, "ch/01", "Vocal");
        assert_eq!(
            caps.paths(),
            [
                "gain",
                "phantom",
                "eq/on",
                "eq/1/type",
                "eq/1/f",
                "eq/1/g",
                "eq/2/type",
                "eq/2/f",
                "eq/2/g"
            ]
        );
        assert_eq!(t.param("ch/01/eq/2/f").unwrap().name, "Vocal EQ band 2 frequency");
        assert_eq!(t.param("ch/01/phantom").unwrap().dangerous, Danger::Confirm);
        assert!(t.param("ch/01/gate/on").is_none());
        assert!(StripCaps::default().is_empty());
    }

    #[test]
    fn peak_band_boosts_at_its_frequency_and_is_flat_far_away() {
        let b = EqBand {
            kind: EqKind::Peak,
            freq: 1000.0,
            gain: 6.0,
            q: 1.0,
        };
        assert!((band_response_db(&b, 1000.0) - 6.0).abs() < 0.1);
        assert!(band_response_db(&b, 30.0).abs() < 0.2);
        let c = eq_curve(&[b], 20.0, 20000.0, 64);
        assert_eq!(c.len(), 64);
    }

    #[test]
    fn cuts_and_shelves_behave() {
        let lc = EqBand {
            kind: EqKind::LowCut,
            freq: 100.0,
            gain: 0.0,
            q: 0.7,
        };
        assert!(band_response_db(&lc, 20.0) < -20.0);
        assert!(band_response_db(&lc, 5000.0).abs() < 0.5);
        let hs = EqBand {
            kind: EqKind::HighShelf,
            freq: 5000.0,
            gain: 8.0,
            q: 0.7,
        };
        assert!((band_response_db(&hs, 18000.0) - 8.0).abs() < 1.0);
    }
}
