// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Filling in `{value}` and reading values back out of what a device says.

use sb_model::Value;

use crate::spec::{Control, ControlKind};

/// A value in the device's own terms.
#[derive(Debug, Clone, PartialEq)]
pub enum Dev {
    /// A number, after scale and offset.
    Num(f64),
    /// Text: the on or off word, an option's value, or text.
    Text(String),
}

/// A number the way people write it: no trailing zeros.
pub fn plain(x: f64) -> String {
    if x.fract() == 0.0 && x.abs() < 1e15 {
        format!("{}", x as i64)
    } else {
        let s = format!("{x:.6}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn format_one(v: &Dev, modifier: &str) -> Result<String, String> {
    match v {
        Dev::Text(t) => {
            if modifier.is_empty() {
                Ok(t.clone())
            } else {
                Err(format!("{{value:{modifier}}} only works on numbers, not on {t}."))
            }
        }
        Dev::Num(x) => {
            if modifier.is_empty() {
                Ok(plain(*x))
            } else if modifier == "int" {
                Ok(format!("{}", x.round() as i64))
            } else if let Some(w) = modifier.strip_prefix("hex") {
                let width: usize = if w.is_empty() {
                    2
                } else {
                    w.parse()
                        .map_err(|_| format!("{{value:{modifier}}} is not understood."))?
                };
                Ok(format!("{:0width$X}", x.round() as i64 & 0xFFFF_FFFF, width = width))
            } else if let Ok(d) = modifier.parse::<usize>() {
                Ok(format!("{x:.d$}"))
            } else {
                Err(format!(
                    "{{value:{modifier}}} is not understood. Use int, hex, hex4 or a number of decimals."
                ))
            }
        }
    }
}

/// Replaces `{value}` and `{value:how}` in a template. Other braces are left alone, so JSON
/// bodies can be written as they are.
pub fn render(t: &str, v: &Dev) -> Result<String, String> {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(i) = rest.find("{value") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 6..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[i..]);
            return Ok(out);
        };
        let inner = &after[..end];
        if inner.is_empty() || inner.starts_with(':') {
            out.push_str(&format_one(v, inner.trim_start_matches(':'))?);
            rest = &after[end + 1..];
        } else {
            // Something like {valued}: not ours.
            out.push_str("{value");
            rest = after;
        }
    }
    out.push_str(rest);
    Ok(out)
}

/// Hex text such as `FF 01 0A` as bytes. Spaces and 0x prefixes are allowed.
pub fn hex_bytes(s: &str) -> Result<Vec<u8>, String> {
    #[allow(unknown_lints, clippy::manual_is_multiple_of)]
    let odd = |n: usize| n % 2 != 0;
    let clean: String = s
        .replace("0x", "")
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ',')
        .collect();
    if odd(clean.len()) || !clean.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("binary messages must be pairs of hexadecimal digits.".into());
    }
    Ok((0..clean.len() / 2)
        .map(|i| u8::from_str_radix(&clean[2 * i..2 * i + 2], 16).unwrap())
        .collect())
}

/// Bytes as hexadecimal text for patterns to read.
pub fn to_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

/// Splits `GET /path` into method and path. A bare path has an empty method.
pub fn split_request(t: &str) -> (&str, &str) {
    match t.split_once(' ') {
        Some((m, p)) if !m.is_empty() && m.chars().all(|c| c.is_ascii_uppercase()) => (m, p.trim()),
        _ => ("", t.trim()),
    }
}

/// The device's form of a value.
pub fn to_dev(c: &Control, v: &Value) -> Result<Dev, String> {
    let s = &c.spec;
    Ok(match (s.kind, v) {
        (ControlKind::Level | ControlKind::Number, Value::Number(x)) => {
            if let (Some(lo), Some(hi)) = (s.min, s.max) {
                Dev::Num(x.clamp(lo, hi) * s.scale + s.offset)
            } else {
                Dev::Num(x * s.scale + s.offset)
            }
        }
        (ControlKind::Toggle, Value::Bool(b)) => Dev::Text(if *b { s.on.clone() } else { s.off.clone() }),
        (ControlKind::Enum, Value::Enum(k)) => {
            let o = s
                .options
                .iter()
                .find(|o| &o.key == k)
                .ok_or_else(|| format!("{} has no option {k}.", s.name))?;
            Dev::Text(o.value.clone().unwrap_or_else(|| o.key.clone()))
        }
        (ControlKind::Text, Value::Text(t)) => Dev::Text(t.clone()),
        (ControlKind::Level | ControlKind::Number, _) => return Err(format!("{} needs a number.", s.name)),
        (ControlKind::Toggle, _) => return Err(format!("{} needs on or off.", s.name)),
        (ControlKind::Enum, _) => return Err(format!("{} needs one of its options.", s.name)),
        (ControlKind::Text, _) => return Err(format!("{} needs text.", s.name)),
        (ControlKind::Trigger, _) => return Err(format!("{} is an action and has no value.", s.name)),
    })
}

/// Finds the value text in a message: the pattern's first group, a JSON pointer, or all of it.
pub fn extract(c: &Control, text: &str) -> Option<String> {
    if let Some(re) = &c.regex {
        return re.captures(text)?.get(1).map(|m| m.as_str().to_string());
    }
    if let Some(p) = &c.pointer {
        let j: serde_json::Value = serde_json::from_str(text).ok()?;
        return Some(match j.pointer(p)? {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Null => return None,
            other => other.to_string(),
        });
    }
    let t = text.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// Turns text from the device into a value, or None if it makes no sense for this control.
pub fn to_value(c: &Control, text: &str) -> Option<Value> {
    let s = &c.spec;
    let t = text.trim();
    match s.kind {
        ControlKind::Level | ControlKind::Number => {
            let x: f64 = if s.read_hex {
                i64::from_str_radix(t.trim_start_matches("0x"), 16).ok()? as f64
            } else {
                t.parse().ok().filter(|x: &f64| x.is_finite())?
            };
            Some(Value::Number((x - s.offset) / s.scale))
        }
        ControlKind::Toggle => {
            if t == s.on {
                Some(Value::Bool(true))
            } else if t == s.off {
                Some(Value::Bool(false))
            } else if let Ok(x) = t.parse::<f64>() {
                Some(Value::Bool(x != 0.0))
            } else {
                match t.to_ascii_lowercase().as_str() {
                    "true" | "on" | "yes" => Some(Value::Bool(true)),
                    "false" | "off" | "no" => Some(Value::Bool(false)),
                    _ => None,
                }
            }
        }
        ControlKind::Enum => s
            .options
            .iter()
            .find(|o| o.value.as_deref().unwrap_or(&o.key) == t)
            .or_else(|| {
                t.parse::<f64>().ok().and_then(|n| {
                    s.options
                        .iter()
                        .find(|o| o.value.as_deref().and_then(|v| v.parse::<f64>().ok()) == Some(n))
                })
            })
            .map(|o| Value::Enum(o.key.clone())),
        ControlKind::Text => Some(Value::Text(text.trim_end_matches(['\r', '\n']).to_string())),
        ControlKind::Trigger => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_values() {
        assert_eq!(render("FADER {value}\r\n", &Dev::Num(0.5)).unwrap(), "FADER 0.5\r\n");
        assert_eq!(render("{value:int}", &Dev::Num(2.6)).unwrap(), "3");
        assert_eq!(render("{value:2}", &Dev::Num(1.0)).unwrap(), "1.00");
        assert_eq!(render("{value:hex}", &Dev::Num(171.0)).unwrap(), "AB");
        assert_eq!(render("{value:hex4}", &Dev::Num(171.0)).unwrap(), "00AB");
        assert_eq!(render("{value}", &Dev::Text("ON".into())).unwrap(), "ON");
        assert!(render("{value:int}", &Dev::Text("ON".into())).is_err());
        assert!(render("{value:bogus}", &Dev::Num(1.0)).is_err());
    }

    #[test]
    fn json_braces_survive() {
        let t = r#"{"volume": {value}, "mode": "x"}"#;
        assert_eq!(render(t, &Dev::Num(3.0)).unwrap(), r#"{"volume": 3, "mode": "x"}"#);
        assert_eq!(render("{valued}", &Dev::Num(3.0)).unwrap(), "{valued}");
    }

    #[test]
    fn hex_and_requests() {
        assert_eq!(hex_bytes("FF 01 0a").unwrap(), vec![0xFF, 1, 10]);
        assert!(hex_bytes("F").is_err());
        assert_eq!(to_hex(&[1, 255]), "01FF");
        assert_eq!(split_request("POST /a/b"), ("POST", "/a/b"));
        assert_eq!(split_request("/a/b"), ("", "/a/b"));
    }

    #[test]
    fn plain_numbers() {
        assert_eq!(plain(3.0), "3");
        assert_eq!(plain(-0.25), "-0.25");
        assert_eq!(plain(1.0 / 3.0), "0.333333");
    }
}
