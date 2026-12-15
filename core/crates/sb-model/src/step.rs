// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Stepping values by fine or coarse steps (spec section 8.4).

use crate::param::{ParamDef, ParamKind};
use crate::value::Value;

/// Which default step to use.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StepSize {
    /// The fine step (level default 0.5 dB).
    Fine,
    /// The coarse step (level default 3 dB).
    Coarse,
    /// An explicit step size in display units, from a user override.
    Custom(f64),
}

/// Default level steps when a definition has none.
const LEVEL_FINE: f64 = 0.5;
const LEVEL_COARSE: f64 = 3.0;
/// Where stepping up from off lands when the definition does not say. VERIFY (spec 8.4).
pub const DEFAULT_OFF_STEP_UP_DB: f64 = -60.0;

fn size_of(def: &ParamDef, size: StepSize) -> f64 {
    let (fine, coarse) = match (def.steps, def.kind) {
        (Some(s), _) => (s.fine, s.coarse),
        (None, ParamKind::Level) => (LEVEL_FINE, LEVEL_COARSE),
        (None, _) => (1.0, 10.0),
    };
    match size {
        StepSize::Fine => fine,
        StepSize::Coarse => coarse,
        StepSize::Custom(c) => c.abs(),
    }
}

/// Returns the value after moving `steps` steps (negative = down), or `None` if the kind
/// cannot be stepped. Results are clamped to the range; drivers then snap to device resolution.
///
/// Levels with an off position: stepping down past the bottom of the range goes to off;
/// stepping up from off lands on `off_step_up` (default -60 dB), then continues stepping.
pub fn step_value(def: &ParamDef, current: &Value, steps: i32, size: StepSize) -> Option<Value> {
    if def.readonly || steps == 0 {
        return None;
    }
    let step = size_of(def, size);
    match (def.kind, current) {
        (ParamKind::Level | ParamKind::Number, Value::Number(v)) => {
            let (min, max) = def.range.map(|r| (r.min, r.max)).unwrap_or((f64::MIN, f64::MAX));
            if *v == f64::NEG_INFINITY {
                if steps < 0 {
                    return Some(Value::Number(f64::NEG_INFINITY));
                }
                let floor = def.off_step_up.unwrap_or(DEFAULT_OFF_STEP_UP_DB).clamp(min, max);
                let n = floor + step * f64::from(steps - 1);
                return Some(Value::Number(n.min(max)));
            }
            if def.log && def.kind == ParamKind::Number && *v > 0.0 {
                // Log scale: a step is a fraction of an octave.
                let n = v * 2f64.powf(step * f64::from(steps));
                return Some(Value::Number(n.clamp(min, max)));
            }
            let n = v + step * f64::from(steps);
            if def.has_off && n <= min {
                return Some(Value::Number(f64::NEG_INFINITY));
            }
            Some(Value::Number(n.clamp(min, max)))
        }
        (ParamKind::Enum | ParamKind::Color, Value::Enum(k)) => {
            if def.options.is_empty() {
                return None;
            }
            let i = def.options.iter().position(|o| &o.key == k).unwrap_or(0) as i64;
            let last = def.options.len() as i64 - 1;
            let j = (i + i64::from(steps)).clamp(0, last) as usize;
            Some(Value::Enum(def.options[j].key.clone()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::param::{Range, Unit};

    fn level() -> ParamDef {
        let mut d = ParamDef::new("ch/01/fader", ParamKind::Level, "Fader");
        d.unit = Unit::Db;
        d.range = Some(Range { min: -90.0, max: 10.0 });
        d.has_off = true;
        d
    }

    fn n(v: Option<Value>) -> f64 {
        v.unwrap().as_number().unwrap()
    }

    #[test]
    fn fine_and_coarse() {
        let d = level();
        assert_eq!(n(step_value(&d, &Value::Number(0.0), 1, StepSize::Fine)), 0.5);
        assert_eq!(n(step_value(&d, &Value::Number(0.0), -2, StepSize::Coarse)), -6.0);
        assert_eq!(n(step_value(&d, &Value::Number(9.0), 1, StepSize::Coarse)), 10.0);
    }

    #[test]
    fn steps_across_off() {
        let d = level();
        assert_eq!(
            n(step_value(&d, &Value::Number(-89.6), -1, StepSize::Fine)),
            f64::NEG_INFINITY
        );
        let off = Value::Number(f64::NEG_INFINITY);
        assert_eq!(n(step_value(&d, &off, -1, StepSize::Fine)), f64::NEG_INFINITY);
        assert_eq!(n(step_value(&d, &off, 1, StepSize::Fine)), -60.0);
        assert_eq!(n(step_value(&d, &off, 3, StepSize::Fine)), -59.0);
    }

    #[test]
    fn readonly_does_not_step() {
        let mut d = level();
        d.readonly = true;
        assert_eq!(step_value(&d, &Value::Number(0.0), 1, StepSize::Fine), None);
    }
}

#[cfg(test)]
mod log_tests {
    use super::*;
    use crate::param::{Range, Steps};

    #[test]
    fn log_numbers_step_by_octave_fractions() {
        let mut d = ParamDef::new("ch/01/eq/1/f", ParamKind::Number, "f");
        d.log = true;
        d.range = Some(Range {
            min: 20.0,
            max: 20000.0,
        });
        d.steps = Some(Steps {
            fine: 1.0 / 12.0,
            coarse: 1.0 / 3.0,
        });
        let Some(Value::Number(n)) = step_value(&d, &Value::Number(1000.0), 12, StepSize::Fine) else {
            panic!()
        };
        assert!((n - 2000.0).abs() < 1e-6);
        let Some(Value::Number(n)) = step_value(&d, &Value::Number(1000.0), 100, StepSize::Coarse) else {
            panic!()
        };
        assert_eq!(n, 20000.0);
    }
}
