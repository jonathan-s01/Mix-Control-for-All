// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Spoken formatting (spec section 5.4).
//!
//! All user-facing strings will move to a localization table keyed by ID (5.4). Until that
//! table exists, English is produced here and kept in one place so it is easy to extract.

use crate::param::{ParamDef, ParamKind, Unit};
use crate::value::Value;

/// User formatting preferences.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FormatOptions {
    /// Short form: whole numbers, for example "minus 12" instead of "minus 12.5 dB".
    pub short_form: bool,
}

/// Formats a number with one decimal place, dropping a trailing ".0".
fn one_decimal(x: f64) -> String {
    let r = (x * 10.0).round() / 10.0;
    let r = if r == 0.0 { 0.0 } else { r }; // avoid "-0"
    if r.fract() == 0.0 {
        format!("{r:.0}")
    } else {
        format!("{r:.1}")
    }
}

/// Speaks a dB level: "minus 12.5 dB", "0 dB", "plus 4 dB", or "off" for negative infinity.
///
/// Decision log 2026-12-12: values keep one decimal place, dropping ".0", at every magnitude,
/// so all examples in spec 5.4 hold. Short form rounds to whole numbers and drops "dB".
pub fn speak_db(db: f64, opts: FormatOptions) -> String {
    if db == f64::NEG_INFINITY {
        return "off".into();
    }
    let (mag, unit) = if opts.short_form {
        let r = db.round();
        (format!("{:.0}", r.abs()), "")
    } else {
        (one_decimal(db.abs()), " dB")
    };
    let sign = if mag == "0" {
        ""
    } else if db < 0.0 {
        "minus "
    } else {
        "plus "
    };
    format!("{sign}{mag}{unit}")
}

/// Speaks a pan value from -100 to 100: "centre", "left 30", "right 100".
pub fn speak_pan(pan: f64) -> String {
    let r = pan.round();
    if r == 0.0 {
        "centre".into()
    } else if r < 0.0 {
        format!("left {:.0}", -r)
    } else {
        format!("right {r:.0}")
    }
}

/// Speaks a value as the given parameter would present it, without the parameter name.
pub fn speak_value(def: &ParamDef, value: &Value, opts: FormatOptions) -> String {
    match (def.kind, value) {
        (ParamKind::Level | ParamKind::Meter, Value::Number(db)) => speak_db(*db, opts),
        (ParamKind::Number, Value::Number(n)) => match def.unit {
            Unit::Pan => speak_pan(*n),
            Unit::Db => speak_db(*n, opts),
            Unit::Percent => format!("{} percent", one_decimal(*n)),
            Unit::Hz if n.abs() >= 1000.0 => format!("{} kilohertz", one_decimal(n / 1000.0)),
            Unit::Hz => format!("{} hertz", one_decimal(*n)),
            Unit::Ms => format!("{} milliseconds", one_decimal(*n)),
            Unit::None => one_decimal(*n),
        },
        (ParamKind::Toggle, Value::Bool(b)) => match &def.toggle_labels {
            Some(l) => {
                if *b {
                    l.on.clone()
                } else {
                    l.off.clone()
                }
            }
            None => {
                if *b {
                    "on".into()
                } else {
                    "off".into()
                }
            }
        },
        (ParamKind::Enum | ParamKind::Color, Value::Enum(k)) => def.option_label(k).to_string(),
        (_, Value::Text(t)) if t.is_empty() => "blank".into(),
        (_, Value::Text(t)) => t.clone(),
        (_, Value::Trigger) => String::new(),
        // A value of the wrong type for its kind: speak it plainly rather than fail.
        (_, Value::Number(n)) => one_decimal(*n),
        (_, Value::Bool(b)) => b.to_string(),
        (_, Value::Enum(k)) => k.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::param::ToggleLabels;

    const N: FormatOptions = FormatOptions { short_form: false };
    const S: FormatOptions = FormatOptions { short_form: true };

    #[test]
    fn db_examples_from_spec() {
        assert_eq!(speak_db(-12.5, N), "minus 12.5 dB");
        assert_eq!(speak_db(0.0, N), "0 dB");
        assert_eq!(speak_db(4.0, N), "plus 4 dB");
        assert_eq!(speak_db(f64::NEG_INFINITY, N), "off");
        assert_eq!(speak_db(-12.5, S), "minus 13");
        assert_eq!(speak_db(-12.4, S), "minus 12");
        assert_eq!(speak_db(-5.99, N), "minus 6 dB");
        assert_eq!(speak_db(-0.04, N), "0 dB");
        assert_eq!(speak_db(-89.53, N), "minus 89.5 dB");
    }

    #[test]
    fn pan_examples_from_spec() {
        assert_eq!(speak_pan(0.0), "centre");
        assert_eq!(speak_pan(-30.0), "left 30");
        assert_eq!(speak_pan(100.0), "right 100");
        assert_eq!(speak_pan(0.4), "centre");
    }

    #[test]
    fn toggles_use_semantic_labels() {
        let mut d = ParamDef::new("ch/01/mute", ParamKind::Toggle, "Mute");
        d.toggle_labels = Some(ToggleLabels {
            on: "muted".into(),
            off: "unmuted".into(),
        });
        assert_eq!(speak_value(&d, &Value::Bool(true), N), "muted");
        assert_eq!(speak_value(&d, &Value::Bool(false), N), "unmuted");
    }
}
