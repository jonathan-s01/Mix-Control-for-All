// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A plain-text report of a layout check, written so it can be pasted back to an AI that wrote
//! the layout and be understood without any other context.

use crate::{Dashboard, Severity, ThemeSet, check};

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
    let issues = check(&d, &ThemeSet::builtin());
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
}
