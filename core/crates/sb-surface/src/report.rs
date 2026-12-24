// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A plain-text check of a text mapping file, for pasting back to an AI that wrote it.

use crate::config::SurfaceConfig;
use crate::profile::Profile;
use crate::text::parse;

/// Whether a mapping control pattern (`fader*` means fader1, fader2 and so on) names a control.
fn control_known(pattern: &str, ids: &[String]) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => ids.iter().any(|id| {
            id.strip_prefix(prefix)
                .is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()))
        }),
        None => ids.iter().any(|id| id == pattern),
    }
}

fn warnings(cfg: &SurfaceConfig, known_paths: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let ids: Vec<String> = Profile::new(cfg.profile.clone())
        .controls()
        .iter()
        .map(|c| c.id.clone())
        .collect();
    let mut control = |what: &str, c: &str| {
        if !ids.is_empty() && !control_known(c, &ids) {
            let mut m = format!("{what} uses the control \"{c}\", which this surface does not have.");
            let bare = c.trim_end_matches('*').to_string();
            if let Some(best) = sb_ui::closest(&bare, &ids) {
                m.push_str(&format!(" The closest is \"{best}\"."));
            }
            out.push(m);
        }
    };
    for l in &cfg.layers {
        if let Some(k) = &l.key {
            control(&format!("Layer {}", l.id), k);
        }
        for b in &l.bindings {
            control(&format!("Layer {}", l.id), &b.control);
        }
    }
    for f in &cfg.feedback {
        control("A feedback line", &f.control);
    }
    if !known_paths.is_empty() {
        for l in &cfg.layers {
            for b in &l.bindings {
                let target = match &b.action {
                    crate::config::Action::Param { target } | crate::config::Action::Speak { target } => target,
                    _ => continue,
                };
                if !sb_ui::path_known(target, known_paths) {
                    let mut m = format!(
                        "Layer {}, control {}: the path {target} does not exist on device {}.",
                        l.id, b.control, cfg.device
                    );
                    if !target.contains('{')
                        && let Some(best) = sb_ui::closest(target, known_paths)
                    {
                        m.push_str(&format!(" The closest real path is {best}."));
                    }
                    out.push(m);
                }
            }
        }
    }
    out
}

/// Checks a text mapping. Syntax mistakes are errors. A control the surface does not have, or
/// a path the device does not have (when `known_paths` is given), is a warning, because the
/// surface or device may not be connected yet.
pub fn mapping_report(text: &str, known_paths: &[String]) -> sb_ui::Report {
    match parse(text) {
        Err(errors) => sb_ui::findings_report("mapping", &errors, &[]),
        Ok(cfg) => sb_ui::findings_report("mapping", &[], &warnings(&cfg, known_paths)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "surface nano\ndevice x32-main\nprofile mackie strips=1\nlayer base\n  fader* -> param ch/${nn}/fader\n  select* -> setvar sel.channel ${n}\n";

    #[test]
    fn the_shipped_mapping_has_no_problems() {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../spec/mappings/nano-follow-mode.map"
        ))
        .unwrap();
        let r = mapping_report(&text, &[]);
        assert!(r.ok && r.text.contains("no problems"), "{}", r.text);
    }

    #[test]
    fn syntax_mistakes_are_errors_with_line_numbers() {
        let r = mapping_report("surface x\ndevice d\nlayer base\n  fader1 => param a/b\n", &[]);
        assert!(!r.ok, "{}", r.text);
        assert!(r.text.contains("1. Error: Line "), "{}", r.text);
    }

    #[test]
    fn an_unknown_control_is_a_warning_with_the_closest() {
        let r = mapping_report(&GOOD.replace("select*", "selct*"), &[]);
        assert!(r.ok, "{}", r.text);
        assert!(
            r.text.contains("selct*") && r.text.contains("The closest is"),
            "{}",
            r.text
        );
    }

    #[test]
    fn an_unknown_path_is_a_warning_only_when_the_device_paths_are_known() {
        let known: Vec<String> = (1..=32).map(|n| format!("ch/{n:02}/fader")).collect();
        assert!(mapping_report(GOOD, &known).text.contains("no problems"));
        let r = mapping_report(&GOOD.replace("/fader", "/level"), &known);
        assert!(r.ok && r.text.contains("ch/${nn}/level does not exist"), "{}", r.text);
        assert!(
            mapping_report(&GOOD.replace("/fader", "/level"), &[])
                .text
                .contains("no problems")
        );
    }
}

#[cfg(test)]
mod example_tests {
    use super::mapping_report;

    #[test]
    fn every_ai_guide_example_is_clean() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/ai-mappings/examples");
        let mut n = 0;
        for f in std::fs::read_dir(&dir).unwrap() {
            let p = f.unwrap().path();
            let r = mapping_report(&std::fs::read_to_string(&p).unwrap(), &[]);
            assert!(r.ok && r.text.contains("no problems"), "{}: {}", p.display(), r.text);
            n += 1;
        }
        assert!(n >= 2, "expected the examples, found {n}");
    }
}
