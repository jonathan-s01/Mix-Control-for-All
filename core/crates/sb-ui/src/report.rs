// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A plain-text report of a layout check, written so it can be pasted back to an AI that wrote
//! the layout and be understood without any other context.

use crate::{Dashboard, Issue, Severity, ThemeSet, check};

/// What a check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// True when the file can be imported (no errors; warnings are allowed).
    pub ok: bool,
    /// The paste-back text. Plain sentences, one finding per line, no layout tricks.
    pub text: String,
}

/// Checks layout JSON and writes the findings as text to paste back to an AI.
pub fn layout_report(json: &str) -> Report {
    layout_report_for(json, "", &[])
}

/// As `layout_report`, and also warns about targets of `device` that are not among `known`
/// (every parameter and group path the device has), naming the closest real path. Warnings
/// never stop an import, so a layout for a device that is not connected still opens. With no
/// device or an empty `known`, paths are not checked.
pub fn layout_report_for(json: &str, device: &str, known: &[String]) -> Report {
    let d: Dashboard = match serde_json::from_str(json) {
        Ok(d) => d,
        Err(e) => {
            return Report {
                ok: false,
                text: format!(
                    "Switchboard could not read this layout file. {e}. Please fix the file and send the whole \
                     corrected JSON again, with nothing else around it."
                ),
            };
        }
    };
    let mut issues = check(&d, &ThemeSet::builtin());
    issues.extend(check_paths(&d, device, known));
    let errors = issues.iter().filter(|i| i.severity == Severity::Error).count();
    let warnings = issues.len() - errors;
    if issues.is_empty() {
        return Report {
            ok: true,
            text: "Switchboard checked this layout and found no problems.".into(),
        };
    }
    let mut text = format!(
        "Switchboard checked this layout and found {errors} {} and {warnings} {}.",
        if errors == 1 { "error" } else { "errors" },
        if warnings == 1 { "warning" } else { "warnings" },
    );
    if errors > 0 {
        text.push_str(" Errors stop the import. Please fix every error and send the whole corrected JSON again.");
    } else {
        text.push_str(" The layout can be imported. Warnings are suggestions for readability.");
    }
    for (n, i) in issues.iter().enumerate() {
        text.push_str(&format!("\n{}. {}", n + 1, i.speak()));
    }
    Report { ok: errors == 0, text }
}

/// Whether a path pattern with `{...}` parts matches a real path. A part inside braces stands
/// for one segment, or for several when it is `{item.path}` (a whole group path).
fn matches(pattern: &[&str], real: &[&str]) -> bool {
    match pattern.split_first() {
        None => real.is_empty(),
        Some((p, rest)) if p.starts_with("{item.path") => (1..=real.len()).any(|n| matches(rest, &real[n..])),
        Some((p, rest)) => match real.split_first() {
            Some((r, real_rest)) => (p.contains('{') || p == r) && matches(rest, real_rest),
            None => false,
        },
    }
}

fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur.push((prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Whether a target path (with `{...}` placeholders) names a parameter or a group of `known`.
pub fn path_known(rest: &str, known: &[String]) -> bool {
    let pattern: Vec<&str> = rest.split('/').collect();
    known.iter().any(|k| {
        let r: Vec<&str> = k.split('/').collect();
        matches(&pattern, &r) || (r.len() > pattern.len() && matches(&pattern, &r[..pattern.len()]))
    })
}

/// The entry of `list` that is most like `word`.
pub fn closest<'a>(word: &str, list: &'a [String]) -> Option<&'a str> {
    list.iter().min_by_key(|k| distance(word, k)).map(String::as_str)
}

/// A report for any kind of file: counts, then numbered errors and warnings, in plain
/// sentences. Errors stop an import; warnings do not.
pub fn findings_report(what: &str, errors: &[String], warnings: &[String]) -> Report {
    if errors.is_empty() && warnings.is_empty() {
        return Report {
            ok: true,
            text: format!("Switchboard checked this {what} and found no problems."),
        };
    }
    let plural = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    let mut text = format!(
        "Switchboard checked this {what} and found {} and {}.",
        plural(errors.len(), "error"),
        plural(warnings.len(), "warning")
    );
    if errors.is_empty() {
        text.push_str(" It can be imported. Warnings are things worth fixing.");
    } else {
        text.push_str(&format!(
            " Errors stop the import. Please fix every error and send the whole corrected {what} again."
        ));
    }
    for (n, m) in errors
        .iter()
        .map(|m| ("Error", m))
        .chain(warnings.iter().map(|m| ("Warning", m)))
        .enumerate()
        .map(|(i, (k, m))| (format!("{}. {k}", i + 1), m))
    {
        text.push_str(&format!("\n{n}: {m}"));
    }
    Report {
        ok: errors.is_empty(),
        text,
    }
}

/// Warnings for bind targets of `device` that match nothing in `known`.
pub fn check_paths(d: &Dashboard, device: &str, known: &[String]) -> Vec<Issue> {
    let mut out = Vec::new();
    if device.is_empty() || known.is_empty() {
        return out;
    }
    let split: Vec<Vec<&str>> = known.iter().map(|k| k.split('/').collect()).collect();
    let prefix = format!("{device}:");
    for s in &d.screens {
        for v in &s.views {
            v.root.walk("", &mut |path, n| {
                let Some(b) = &n.bind else { return };
                // Meters are read through the meter feed, not the parameter tree.
                if n.kind == crate::NodeKind::Meter {
                    return;
                }
                for t in &b.targets {
                    let Some(rest) = t.strip_prefix(&prefix) else { continue };
                    // The page groups of the auto panels, such as group/inputs, are not parameters.
                    if rest.starts_with("group/") {
                        continue;
                    }
                    let pattern: Vec<&str> = rest.split('/').collect();
                    // A parent of a real path (a group such as ch/01) is also a valid target.
                    let found = split.iter().any(|r| {
                        matches(&pattern, r) || (r.len() > pattern.len() && matches(&pattern, &r[..pattern.len()]))
                    });
                    if found {
                        continue;
                    }
                    let mut message = format!(
                        "The target {t} does not exist on device {device}. Use only paths from the device's parameter list."
                    );
                    if !rest.contains('{')
                        && let Some(best) = known.iter().min_by_key(|k| distance(rest, k))
                    {
                        message.push_str(&format!(" The closest real path is {device}:{best}."));
                    }
                    out.push(Issue { severity: Severity::Warning, path: path.to_string(), message });
                }
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_json_is_reported_in_words() {
        let r = layout_report("{");
        assert!(!r.ok);
        assert!(r.text.starts_with("Switchboard could not read this layout file."));
    }

    #[test]
    fn builtin_has_no_errors() {
        let d = crate::traditional_faders("x32-main");
        let r = layout_report(&serde_json::to_string(&d).unwrap());
        assert!(r.ok, "{}", r.text);
    }

    #[test]
    fn errors_are_numbered_and_counted() {
        let mut d = crate::traditional_faders("x32-main");
        d.screens.clear();
        let r = layout_report(&serde_json::to_string(&d).unwrap());
        if !r.ok {
            assert!(r.text.contains("\n1. Error"));
        }
    }

    #[test]
    fn made_up_paths_get_a_warning_with_the_closest_real_one() {
        let json = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../docs/ai-layouts/examples/vocal-monitor.json"
        ))
        .unwrap();
        let known: Vec<String> = (1..=32)
            .flat_map(|n| [format!("ch/{n:02}/fader"), format!("ch/{n:02}/mute")])
            .chain(["main/st/fader".to_string()])
            .collect();
        let ok = layout_report_for(&json, "x32-main", &known);
        assert!(ok.ok && ok.text.contains("no problems"), "{}", ok.text);
        let bad = json.replace("ch/01/fader", "ch/01/level");
        let r = layout_report_for(&bad, "x32-main", &known);
        assert!(r.ok, "a warning must not reject the layout");
        assert!(
            r.text.contains("Warning")
                && r.text.contains("x32-main:ch/01/level")
                && r.text.contains("closest real path is x32-main:ch/"),
            "{}",
            r.text
        );
    }

    #[test]
    fn templated_targets_are_not_flagged() {
        let known: Vec<String> = ["ch/01/mix/fader".to_string(), "ch/02/mix/fader".to_string()].into();
        let mut d = crate::traditional_faders("x32-main");
        d.screens.truncate(1);
        let w = check_paths(&d, "x32-main", &["ch/01/gain".into()]);
        assert!(w.iter().all(|i| i.severity == Severity::Warning));
        assert!(matches(
            &["ch", "{sel.channel:02}", "mix", "fader"],
            &["ch", "01", "mix", "fader"]
        ));
        assert!(matches(&["{item.path}", "fader"], &["ch", "01", "fader"]));
        assert!(!matches(&["ch", "01", "fader"], &["ch", "02", "fader"]));
        let _ = known;
    }
}
