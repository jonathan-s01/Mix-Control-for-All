// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Physical control positions (0.0 to 1.0) and parameter values, for motor faders and knobs
//! (spec 10). Levels use the common four-segment audio fader law, which is also the X32 law
//! (spec 7.2), so a surface fader and the console fader sit at the same place.

use crate::{ParamDef, ParamKind, Unit, Value};

/// dB for a fader position under the four-segment law. Zero is off (negative infinity).
pub fn law_db(pos: f64) -> f64 {
    let f = pos.clamp(0.0, 1.0);
    if f <= 0.0 {
        f64::NEG_INFINITY
    } else if f >= 0.5 {
        40.0 * f - 30.0
    } else if f >= 0.25 {
        80.0 * f - 50.0
    } else if f >= 0.0625 {
        160.0 * f - 70.0
    } else {
        480.0 * f - 90.0
    }
}

/// Fader position for a level under the four-segment law.
pub fn law_position(db: f64) -> f64 {
    if db.is_nan() || db <= -90.0 {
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

/// The value a control at `pos` sets, or `None` if the parameter cannot follow a position.
pub fn value_at(def: &ParamDef, pos: f64) -> Option<Value> {
    if def.readonly {
        return None;
    }
    let pos = pos.clamp(0.0, 1.0);
    match def.kind {
        ParamKind::Level => {
            let db = law_db(pos);
            if db == f64::NEG_INFINITY && def.has_off {
                return Some(Value::Number(db));
            }
            let r = def.range?;
            Some(Value::Number(round_tenth(db.clamp(r.min, r.max))))
        }
        ParamKind::Number => {
            let r = def.range?;
            let n = if def.log && r.min > 0.0 {
                r.min * (r.max / r.min).powf(pos)
            } else {
                r.min + pos * (r.max - r.min)
            };
            let n = if def.unit == Unit::Pan {
                n.round()
            } else {
                round_tenth(n)
            };
            Some(Value::Number(n))
        }
        ParamKind::Toggle => Some(Value::Bool(pos >= 0.5)),
        ParamKind::Enum | ParamKind::Color => {
            let last = def.options.len().checked_sub(1)?;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let i = (pos * last as f64).round() as usize;
            Some(Value::Enum(def.options[i.min(last)].key.clone()))
        }
        _ => None,
    }
}

/// Where a control should sit for a value, or `None` if the parameter has no position.
pub fn position_of(def: &ParamDef, value: &Value) -> Option<f64> {
    match (def.kind, value) {
        (ParamKind::Level, Value::Number(db)) => Some(law_position(*db)),
        (ParamKind::Number, Value::Number(n)) => {
            let r = def.range?;
            if r.max <= r.min {
                return None;
            }
            if def.log && r.min > 0.0 && *n > 0.0 {
                return Some(((n / r.min).ln() / (r.max / r.min).ln()).clamp(0.0, 1.0));
            }
            Some(((n - r.min) / (r.max - r.min)).clamp(0.0, 1.0))
        }
        (ParamKind::Toggle, Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
        (ParamKind::Enum | ParamKind::Color, Value::Enum(k)) => {
            let last = def.options.len().checked_sub(1)?;
            let i = def.options.iter().position(|o| &o.key == k)?;
            #[allow(clippy::cast_precision_loss)]
            Some(if last == 0 { 0.0 } else { i as f64 / last as f64 })
        }
        _ => None,
    }
}

fn round_tenth(n: f64) -> f64 {
    (n * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Range;

    fn level() -> ParamDef {
        let mut d = ParamDef::new("ch/01/fader", ParamKind::Level, "Vocal 1 fader");
        d.unit = Unit::Db;
        d.range = Some(Range { min: -90.0, max: 10.0 });
        d.has_off = true;
        d
    }

    #[test]
    fn levels_follow_the_fader_law_both_ways() {
        let d = level();
        assert_eq!(value_at(&d, 0.75), Some(Value::Number(0.0)));
        assert_eq!(value_at(&d, 0.0), Some(Value::Number(f64::NEG_INFINITY)));
        assert_eq!(value_at(&d, 1.0), Some(Value::Number(10.0)));
        for db in [-80.0, -60.0, -45.0, -30.0, -20.0, -10.0, -6.0, 0.0, 5.0] {
            let p = position_of(&d, &Value::Number(db)).unwrap();
            assert_eq!(value_at(&d, p), Some(Value::Number(db)), "{db}");
        }
        assert_eq!(position_of(&d, &Value::Number(f64::NEG_INFINITY)), Some(0.0));
    }

    #[test]
    fn numbers_toggles_and_options() {
        let mut pan = ParamDef::new("ch/01/pan", ParamKind::Number, "Pan");
        pan.unit = Unit::Pan;
        pan.range = Some(Range {
            min: -100.0,
            max: 100.0,
        });
        assert_eq!(value_at(&pan, 0.5), Some(Value::Number(0.0)));
        assert_eq!(position_of(&pan, &Value::Number(100.0)), Some(1.0));
        let t = ParamDef::new("ch/01/mute", ParamKind::Toggle, "Mute");
        assert_eq!(value_at(&t, 0.9), Some(Value::Bool(true)));
        assert_eq!(position_of(&t, &Value::Bool(false)), Some(0.0));
        let mut ro = level();
        ro.readonly = true;
        assert_eq!(value_at(&ro, 0.5), None);
    }
}
