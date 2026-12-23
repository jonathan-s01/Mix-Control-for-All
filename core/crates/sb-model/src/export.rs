// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A compact, plain-text list of a device's parameters, to paste into an AI that is writing a
//! layout. Parameters that differ only by a number in the path (channel 1 to 32, band 1 to 4)
//! are written once, with the numbers as ranges, so a large mixer fits in a few dozen lines.

use std::collections::BTreeSet;
use std::fmt::Write;

use crate::{ParamDef, ParamKind, ParamTree, Unit};

/// A path with its numeric segments replaced by `{}`, and those numbers.
fn split(path: &str) -> (String, Vec<(u64, usize)>) {
    let mut pattern = Vec::new();
    let mut nums = Vec::new();
    for seg in path.split('/') {
        if !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()) && seg.len() < 10 {
            nums.push((seg.parse().unwrap_or(0), seg.len()));
            pattern.push("{}".to_string());
        } else {
            pattern.push(seg.to_string());
        }
    }
    (pattern.join("/"), nums)
}

fn kind_word(p: &ParamDef) -> &'static str {
    match p.kind {
        ParamKind::Level => "level",
        ParamKind::Number => "number",
        ParamKind::Toggle => "toggle",
        ParamKind::Enum => "choice",
        ParamKind::Text => "text",
        ParamKind::Trigger => "action",
        ParamKind::Color => "colour",
        ParamKind::Meter => "meter (read only)",
    }
}

fn unit_word(u: Unit) -> &'static str {
    match u {
        Unit::Db => "dB",
        Unit::Percent => "percent",
        Unit::Hz => "Hz",
        Unit::Ms => "ms",
        Unit::Pan => "pan, -100 left to 100 right",
        Unit::None => "",
    }
}

/// What two parameters must share to be written as one line.
fn signature(p: &ParamDef) -> String {
    let mut s = format!("{}|{}|{}", kind_word(p), unit_word(p.unit), p.readonly);
    if let Some(r) = p.range {
        let _ = write!(s, "|{} to {}", r.min, r.max);
    }
    if p.has_off {
        s.push_str("|off");
    }
    if p.log {
        s.push_str("|log");
    }
    for o in &p.options {
        let _ = write!(s, "|{}={}", o.key, o.label);
    }
    if let Some(t) = &p.toggle_labels {
        let _ = write!(s, "|{}/{}", t.on, t.off);
    }
    s
}

fn describe(p: &ParamDef) -> String {
    let mut out = kind_word(p).to_string();
    let u = unit_word(p.unit);
    if !u.is_empty() {
        let _ = write!(out, ", {u}");
    }
    if let Some(r) = p.range {
        let _ = write!(out, ", {} to {}", r.min, r.max);
    }
    if p.has_off {
        out.push_str(", has an off position");
    }
    if p.log {
        out.push_str(", logarithmic");
    }
    if let Some(t) = &p.toggle_labels {
        let _ = write!(out, ", true means {}, false means {}", t.on, t.off);
    }
    if !p.options.is_empty() {
        let shown: Vec<String> = p
            .options
            .iter()
            .take(12)
            .map(|o| {
                if o.key == o.label {
                    o.key.clone()
                } else {
                    format!("{} ({})", o.key, o.label)
                }
            })
            .collect();
        let more = if p.options.len() > 12 { ", and more" } else { "" };
        let _ = write!(out, ", options: {}{more}", shown.join(", "));
    }
    if p.dangerous != crate::Danger::None {
        out.push_str(", needs confirmation");
    }
    out
}

fn ranges(set: &BTreeSet<(u64, usize)>) -> String {
    let width = set.iter().map(|(_, w)| *w).max().unwrap_or(1);
    let padded = set.iter().any(|(_, w)| *w > 1 && *w == width);
    let fmt = |n: u64| if padded { format!("{n:0width$}") } else { n.to_string() };
    let vals: Vec<u64> = set.iter().map(|(n, _)| *n).collect();
    let mut parts = Vec::new();
    let mut i = 0;
    while i < vals.len() {
        let mut j = i;
        while j + 1 < vals.len() && vals[j + 1] == vals[j] + 1 {
            j += 1;
        }
        parts.push(if j > i {
            format!("{}-{}", fmt(vals[i]), fmt(vals[j]))
        } else {
            fmt(vals[i])
        });
        i = j + 1;
    }
    parts.join(",")
}

/// The parameter list for a device, as text. `device` is the ID used before the colon in
/// parameter IDs, such as `x32-main`.
pub fn param_list(device: &str, tree: &ParamTree) -> String {
    struct Line {
        pattern: String,
        sig: String,
        first: ParamDef,
        members: Vec<Vec<(u64, usize)>>,
    }
    let mut lines: Vec<Line> = Vec::new();
    let mut index = std::collections::HashMap::new();
    for p in tree.params() {
        let (pattern, nums) = split(&p.path);
        let sig = signature(p);
        let key = (pattern.clone(), sig.clone());
        if let Some(&i) = index.get(&key) {
            let l: &mut Line = &mut lines[i];
            l.members.push(nums);
        } else {
            index.insert(key, lines.len());
            lines.push(Line {
                pattern,
                sig,
                first: p.clone(),
                members: vec![nums],
            });
        }
    }
    let mut out = format!(
        "Parameters of device {device}. Use each as \"{device}:PATH\". Where a path has braces such as {{01-32}}, replace them with one \
         number from that range. Keep the same number of digits.\n"
    );
    for l in &lines {
        let n = l.members[0].len();
        let sets: Vec<BTreeSet<(u64, usize)>> = (0..n).map(|k| l.members.iter().map(|m| m[k]).collect()).collect();
        let product: usize = sets.iter().map(BTreeSet::len).product();
        // Only collapse a full grid of numbers; otherwise write each path out.
        let full = product == l.members.len() && l.members.iter().collect::<BTreeSet<_>>().len() == l.members.len();
        if full {
            let mut path = String::new();
            let mut k = 0;
            for (i, part) in l.pattern.split("{}").enumerate() {
                if i > 0 {
                    let _ = write!(path, "{{{}}}", ranges(&sets[k]));
                    k += 1;
                }
                path.push_str(part);
            }
            let _ = writeln!(out, "{path}: {}. Name example: {}.", describe(&l.first), l.first.name);
        } else {
            for p in tree.params().iter().filter(|p| {
                let (pat, _) = split(&p.path);
                pat == l.pattern && signature(p) == l.sig
            }) {
                let _ = writeln!(out, "{}: {}. Name: {}.", p.path, describe(p), p.name);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Range, Unit};

    fn level(path: &str, name: &str) -> ParamDef {
        let mut p = ParamDef::new(path, ParamKind::Level, name);
        p.unit = Unit::Db;
        p.range = Some(Range { min: -90.0, max: 10.0 });
        p.has_off = true;
        p
    }

    #[test]
    fn repeated_paths_collapse_to_ranges() {
        let mut t = ParamTree::new();
        for n in 1..=32 {
            t.add_param(level(&format!("ch/{n:02}/fader"), &format!("Channel {n} fader")));
        }
        t.add_param(level("main/st/fader", "Main fader"));
        let text = param_list("x32-main", &t);
        assert!(
            text.contains("ch/{01-32}/fader: level, dB, -90 to 10, has an off position."),
            "{text}"
        );
        assert!(text.contains("main/st/fader: level"), "{text}");
        assert_eq!(text.lines().count(), 3, "{text}");
    }

    #[test]
    fn a_gap_is_shown_not_hidden() {
        let mut t = ParamTree::new();
        for n in [1, 2, 3, 5] {
            t.add_param(level(&format!("bus/{n:02}/fader"), "Bus"));
        }
        let text = param_list("d", &t);
        assert!(text.contains("bus/{01-03,05}/fader"), "{text}");
    }

    #[test]
    fn an_uneven_grid_is_written_out() {
        let mut t = ParamTree::new();
        t.add_param(level("a/1/x/1", "A"));
        t.add_param(level("a/2/x/2", "B"));
        let text = param_list("d", &t);
        assert!(text.contains("a/1/x/1:") && text.contains("a/2/x/2:"), "{text}");
    }
}
