// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Typed value entry (spec section 8.3). Parsing lives in the core so every platform agrees.

use crate::format::{FormatOptions, speak_db, speak_pan, speak_value};
use crate::param::{ParamDef, ParamKind, Unit};
use crate::value::Value;

/// Why typed input was rejected. The message is meant to be spoken and names what is allowed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct EntryError(pub String);

/// Parses what a user typed, for example "-6", "-6 dB", "off", "centre", "L30", "muted".
pub fn parse_entry(def: &ParamDef, input: &str) -> Result<Value, EntryError> {
    if def.readonly {
        return Err(EntryError(format!("{} is read only.", def.name)));
    }
    let raw = input.trim();
    let s = raw.to_lowercase();
    match def.kind {
        ParamKind::Level => parse_level(def, &s),
        ParamKind::Number if def.unit == Unit::Pan => parse_pan(def, &s),
        ParamKind::Number => parse_number(def, &s),
        ParamKind::Toggle => parse_toggle(def, &s),
        ParamKind::Enum | ParamKind::Color => parse_option(def, &s),
        ParamKind::Text => parse_text(def, raw),
        ParamKind::Trigger => Err(EntryError(format!(
            "{} is an action. Activate it instead of typing a value.",
            def.name
        ))),
        ParamKind::Meter => Err(EntryError(format!("{} is a meter and is read only.", def.name))),
    }
}

fn range_of(def: &ParamDef) -> (f64, f64) {
    def.range.map(|r| (r.min, r.max)).unwrap_or((f64::MIN, f64::MAX))
}

/// Turns "minus 6", "plus 4", "-6", "+4" into a number.
fn signed_number(s: &str) -> Option<f64> {
    let s = s.trim();
    let (neg, rest) = if let Some(r) = s.strip_prefix("minus") {
        (true, r)
    } else if let Some(r) = s.strip_prefix("plus") {
        (false, r)
    } else {
        (false, s)
    };
    let n: f64 = rest.trim().parse().ok()?;
    if !n.is_finite() {
        return None;
    }
    Some(if neg { -n } else { n })
}

fn level_range_text(def: &ParamDef) -> String {
    let (min, max) = range_of(def);
    let fmt = FormatOptions::default();
    let low = if def.has_off {
        "off".to_string()
    } else {
        speak_db(min, fmt)
    };
    format!("Enter a level from {low} to {}.", speak_db(max, fmt))
}

fn parse_level(def: &ParamDef, s: &str) -> Result<Value, EntryError> {
    if def.has_off && matches!(s, "off" | "-inf" | "minus infinity" | "-infinity") {
        return Ok(Value::Number(f64::NEG_INFINITY));
    }
    let body = s.strip_suffix("db").unwrap_or(s);
    let n = signed_number(body).ok_or_else(|| EntryError(level_range_text(def)))?;
    let (min, max) = range_of(def);
    if n < min || n > max {
        return Err(EntryError(level_range_text(def)));
    }
    Ok(Value::Number(n))
}

fn parse_pan(def: &ParamDef, s: &str) -> Result<Value, EntryError> {
    let (min, max) = range_of(def);
    let err = || {
        EntryError(format!(
            "Enter a pan from {} to {}, centre, or a number from {min} to {max}. For example L30 or right 100.",
            speak_pan(min),
            speak_pan(max)
        ))
    };
    let n = if matches!(s, "c" | "centre" | "center") {
        0.0
    } else if let Some(r) = s.strip_prefix("left").or_else(|| s.strip_prefix('l')) {
        -r.trim().parse::<f64>().map_err(|_| err())?
    } else if let Some(r) = s.strip_prefix("right").or_else(|| s.strip_prefix('r')) {
        r.trim().parse::<f64>().map_err(|_| err())?
    } else {
        signed_number(s).ok_or_else(err)?
    };
    if !(min..=max).contains(&n) {
        return Err(err());
    }
    Ok(Value::Number(n))
}

fn parse_number(def: &ParamDef, s: &str) -> Result<Value, EntryError> {
    let suffixes: &[&str] = match def.unit {
        Unit::Db => &["db"],
        Unit::Percent => &["%", "percent"],
        Unit::Hz => &["khz", "hz", "hertz"],
        Unit::Ms => &["ms", "milliseconds"],
        _ => &[],
    };
    let mut body = s;
    let mut scale = 1.0;
    for suf in suffixes {
        if let Some(b) = s.strip_suffix(suf) {
            body = b;
            if *suf == "khz" {
                scale = 1000.0;
            }
            break;
        }
    }
    let (min, max) = range_of(def);
    let opts = FormatOptions::default();
    let err = || {
        if def.range.is_none() {
            return EntryError("Enter a number.".into());
        }
        EntryError(format!(
            "Enter a value from {} to {}.",
            speak_value(def, &Value::Number(min), opts),
            speak_value(def, &Value::Number(max), opts)
        ))
    };
    let n = signed_number(body).ok_or_else(err)? * scale;
    if !(min..=max).contains(&n) {
        return Err(err());
    }
    Ok(Value::Number(n))
}

fn parse_toggle(def: &ParamDef, s: &str) -> Result<Value, EntryError> {
    if let Some(l) = &def.toggle_labels {
        if s == l.on.to_lowercase() {
            return Ok(Value::Bool(true));
        }
        if s == l.off.to_lowercase() {
            return Ok(Value::Bool(false));
        }
    }
    match s {
        "yes" | "true" => Ok(Value::Bool(true)),
        "no" | "false" => Ok(Value::Bool(false)),
        _ => {
            let (on, off) = def
                .toggle_labels
                .as_ref()
                .map(|l| (l.on.as_str(), l.off.as_str()))
                .unwrap_or(("yes", "no"));
            Err(EntryError(format!("Enter {on} or {off}.")))
        }
    }
}

fn parse_option(def: &ParamDef, s: &str) -> Result<Value, EntryError> {
    def.options
        .iter()
        .find(|o| o.key.to_lowercase() == s || o.label.to_lowercase() == s)
        .map(|o| Value::Enum(o.key.clone()))
        .ok_or_else(|| {
            let labels: Vec<&str> = def.options.iter().map(|o| o.label.as_str()).collect();
            EntryError(format!("Choose one of: {}.", labels.join(", ")))
        })
}

fn parse_text(def: &ParamDef, raw: &str) -> Result<Value, EntryError> {
    if let Some(max) = def.max_len
        && raw.chars().count() > max
    {
        return Err(EntryError(format!("{} can be at most {max} characters.", def.name)));
    }
    Ok(Value::Text(raw.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::param::{EnumOption, Range, ToggleLabels};

    fn level() -> ParamDef {
        let mut d = ParamDef::new("ch/01/fader", ParamKind::Level, "Fader");
        d.unit = Unit::Db;
        d.range = Some(Range { min: -90.0, max: 10.0 });
        d.has_off = true;
        d
    }

    #[test]
    fn levels() {
        let d = level();
        assert_eq!(parse_entry(&d, "-6"), Ok(Value::Number(-6.0)));
        assert_eq!(parse_entry(&d, "-6 dB"), Ok(Value::Number(-6.0)));
        assert_eq!(parse_entry(&d, "minus 6"), Ok(Value::Number(-6.0)));
        assert_eq!(parse_entry(&d, "+4"), Ok(Value::Number(4.0)));
        assert_eq!(parse_entry(&d, "OFF"), Ok(Value::Number(f64::NEG_INFINITY)));
        let e = parse_entry(&d, "11").unwrap_err();
        assert_eq!(e.0, "Enter a level from off to plus 10 dB.");
        assert!(parse_entry(&d, "loud").is_err());
        assert!(parse_entry(&d, "nan").is_err());
    }

    #[test]
    fn pans() {
        let mut d = ParamDef::new("ch/01/pan", ParamKind::Number, "Pan");
        d.unit = Unit::Pan;
        d.range = Some(Range {
            min: -100.0,
            max: 100.0,
        });
        assert_eq!(parse_entry(&d, "centre"), Ok(Value::Number(0.0)));
        assert_eq!(parse_entry(&d, "L30"), Ok(Value::Number(-30.0)));
        assert_eq!(parse_entry(&d, "right 100"), Ok(Value::Number(100.0)));
        assert_eq!(parse_entry(&d, "-20"), Ok(Value::Number(-20.0)));
        assert!(parse_entry(&d, "L130").is_err());
    }

    #[test]
    fn toggles_and_options() {
        let mut t = ParamDef::new("ch/01/mute", ParamKind::Toggle, "Mute");
        t.toggle_labels = Some(ToggleLabels {
            on: "muted".into(),
            off: "unmuted".into(),
        });
        assert_eq!(parse_entry(&t, "Muted"), Ok(Value::Bool(true)));
        assert_eq!(parse_entry(&t, "no"), Ok(Value::Bool(false)));
        assert_eq!(parse_entry(&t, "on").unwrap_err().0, "Enter muted or unmuted.");

        let mut c = ParamDef::new("ch/01/color", ParamKind::Color, "Colour");
        c.options = vec![EnumOption {
            key: "RD".into(),
            label: "red".into(),
        }];
        assert_eq!(parse_entry(&c, "Red"), Ok(Value::Enum("RD".into())));
        assert_eq!(parse_entry(&c, "blue").unwrap_err().0, "Choose one of: red.");
    }

    #[test]
    fn text_length() {
        let mut d = ParamDef::new("ch/01/name", ParamKind::Text, "Name");
        d.max_len = Some(12);
        assert_eq!(parse_entry(&d, " Vocal 1 "), Ok(Value::Text("Vocal 1".into())));
        assert!(parse_entry(&d, "a very long channel name").is_err());
    }

    #[test]
    fn a_number_without_a_range_is_not_explained_with_huge_limits() {
        let d = ParamDef::new("x/y", ParamKind::Number, "Y");
        assert_eq!(parse_entry(&d, "loud").unwrap_err().0, "Enter a number.");
        assert_eq!(parse_entry(&d, "-250").unwrap(), Value::Number(-250.0));
    }
}
