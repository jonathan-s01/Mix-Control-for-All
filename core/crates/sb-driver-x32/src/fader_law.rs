// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! X32 fader law: float 0.0 to 1.0 to dB and back (spec section 7.2).
//!
//! VERIFY: the segment formulas come from Patrick-Gilles Maillot's unofficial X32/M32 OSC
//! protocol document. Confirm against a real console before release.

/// Number of fader positions the console stores.
pub const STEPS: f64 = 1023.0;
/// Highest level in dB.
pub const MAX_DB: f64 = 10.0;
/// Bottom of the dB scale; at or below this the fader is off.
pub const MIN_DB: f64 = -90.0;

/// Converts a console float to dB. 0.0 is off (negative infinity).
pub fn float_to_db(f: f64) -> f64 {
    let f = f.clamp(0.0, 1.0);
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

/// Converts dB to a console float (not yet quantized). Off or anything at or below -90 dB is 0.
pub fn db_to_float(db: f64) -> f64 {
    if db.is_nan() || db <= MIN_DB {
        0.0
    } else if db >= MAX_DB {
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

/// Snaps a float to the console's 1024 positions.
pub fn quantize(f: f64) -> f64 {
    (f.clamp(0.0, 1.0) * STEPS).round() / STEPS
}

/// dB to the float actually sent to the console.
pub fn db_to_wire(db: f64) -> f32 {
    quantize(db_to_float(db)) as f32
}

/// The dB value the console will hold after receiving `db`, so the model matches the device.
pub fn snap_db(db: f64) -> f64 {
    float_to_db(quantize(db_to_float(db)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn segment_boundaries_float_to_db() {
        assert_eq!(float_to_db(0.0), f64::NEG_INFINITY);
        assert!(close(float_to_db(1.0), 10.0));
        assert!(close(float_to_db(0.75), 0.0));
        assert!(close(float_to_db(0.5), -10.0));
        assert!(close(float_to_db(0.25), -30.0));
        assert!(close(float_to_db(0.0625), -60.0));
        // Just below each boundary uses the lower segment and stays continuous.
        let e = 1e-12;
        assert!(close(float_to_db(0.5 - e), -10.0));
        assert!(close(float_to_db(0.25 - e), -30.0));
        assert!(close(float_to_db(0.0625 - e), -60.0));
        // Tiny positive float approaches -90 dB.
        assert!(float_to_db(1e-9) > -90.0 && float_to_db(1e-9) < -89.99);
    }

    #[test]
    fn segment_boundaries_db_to_float() {
        assert_eq!(db_to_float(f64::NEG_INFINITY), 0.0);
        assert_eq!(db_to_float(-90.0), 0.0);
        assert_eq!(db_to_float(-200.0), 0.0);
        assert_eq!(db_to_float(f64::NAN), 0.0);
        assert!(close(db_to_float(10.0), 1.0));
        assert!(close(db_to_float(50.0), 1.0));
        assert!(close(db_to_float(0.0), 0.75));
        assert!(close(db_to_float(-10.0), 0.5));
        assert!(close(db_to_float(-30.0), 0.25));
        assert!(close(db_to_float(-60.0), 0.0625));
        assert!(close(db_to_float(-75.0), 15.0 / 480.0));
    }

    #[test]
    fn inverse_is_exact_before_quantizing() {
        let mut db = -89.9;
        while db <= 10.0 {
            assert!(close(float_to_db(db_to_float(db)), db), "{db}");
            db += 0.1;
        }
    }

    #[test]
    fn every_quantized_step_round_trips() {
        for i in 0..=1023 {
            let f = f64::from(i) / STEPS;
            let db = float_to_db(f);
            let back = quantize(db_to_float(db));
            assert!(close(back, f), "step {i}: {f} -> {db} dB -> {back}");
            // Snapping is stable: snapping a snapped value changes nothing.
            if db.is_finite() {
                assert!(close(snap_db(db), db), "step {i}");
            }
        }
    }

    #[test]
    fn common_levels_snap_close() {
        for db in [-60.0, -30.0, -20.0, -10.0, -6.0, -3.0, 0.0, 5.0, 10.0] {
            let s = snap_db(db);
            assert!((s - db).abs() < 0.1, "{db} snapped to {s}");
        }
        assert_eq!(snap_db(f64::NEG_INFINITY), f64::NEG_INFINITY);
        assert_eq!(db_to_wire(0.0), (767.0 / 1023.0) as f32);
    }

    #[test]
    fn half_db_fine_step_always_moves_the_fader() {
        // A 0.5 dB step must never round back to the same console position.
        for i in 1..1023 {
            let db = float_to_db(f64::from(i) / STEPS);
            if db + 0.5 <= MAX_DB {
                assert!(snap_db(db + 0.5) > db, "stuck going up at step {i}");
            }
            if db - 0.5 > MIN_DB {
                assert!(snap_db(db - 0.5) < db, "stuck going down at step {i}");
            }
        }
    }
}
