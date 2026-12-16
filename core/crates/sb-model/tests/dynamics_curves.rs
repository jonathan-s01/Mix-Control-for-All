// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Static transfer curves for compressors and gates.

use sb_model::{Compressor, Gate, compressor_out_db, gate_out_db, transfer_curve};

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn compressor_hard_knee() {
    let c = Compressor {
        threshold: -20.0,
        ratio: 4.0,
        knee: 0.0,
        makeup: 0.0,
    };
    assert!(close(compressor_out_db(&c, -40.0), -40.0));
    assert!(close(compressor_out_db(&c, -20.0), -20.0));
    assert!(close(compressor_out_db(&c, 0.0), -15.0));
}

#[test]
fn compressor_makeup_adds_everywhere() {
    let c = Compressor {
        threshold: -20.0,
        ratio: 2.0,
        knee: 0.0,
        makeup: 6.0,
    };
    assert!(close(compressor_out_db(&c, -40.0), -34.0));
    assert!(close(compressor_out_db(&c, 0.0), -4.0));
}

#[test]
fn compressor_soft_knee_is_continuous_and_between() {
    let c = Compressor {
        threshold: -20.0,
        ratio: 4.0,
        knee: 10.0,
        makeup: 0.0,
    };
    // Outside the knee it matches the hard knee.
    assert!(close(compressor_out_db(&c, -40.0), -40.0));
    assert!(close(compressor_out_db(&c, 0.0), -15.0));
    // At the threshold, the soft knee compresses a little: below the input, above the hard line.
    let at = compressor_out_db(&c, -20.0);
    assert!(at < -20.0 && at > -20.0 - 10.0, "{at}");
    assert!(close(at, -20.0 - 0.75 * 10.0 / 8.0), "{at}");
    // Continuous at both knee edges.
    for edge in [-25.0, -15.0] {
        let a = compressor_out_db(&c, edge - 1e-7);
        let b = compressor_out_db(&c, edge + 1e-7);
        assert!((a - b).abs() < 1e-4, "{edge}: {a} {b}");
    }
}

#[test]
fn compressor_ratio_one_or_less_is_unity() {
    let c = Compressor {
        threshold: -20.0,
        ratio: 1.0,
        knee: 6.0,
        makeup: 0.0,
    };
    for x in [-60.0, -20.0, 0.0] {
        assert!(close(compressor_out_db(&c, x), x));
    }
    let c = Compressor {
        threshold: -20.0,
        ratio: 0.5,
        knee: 0.0,
        makeup: 0.0,
    };
    assert!(close(compressor_out_db(&c, 0.0), 0.0));
}

#[test]
fn gate_attenuates_below_threshold_by_range() {
    let g = Gate {
        threshold: -40.0,
        range: 30.0,
    };
    assert!(close(gate_out_db(&g, -50.0), -80.0));
    assert!(close(gate_out_db(&g, -40.0), -40.0));
    assert!(close(gate_out_db(&g, -10.0), -10.0));
    // A negative range means the same attenuation.
    let g = Gate {
        threshold: -40.0,
        range: -30.0,
    };
    assert!(close(gate_out_db(&g, -50.0), -80.0));
}

#[test]
fn transfer_curve_spans_the_input_range() {
    let c = Compressor {
        threshold: -20.0,
        ratio: 4.0,
        knee: 0.0,
        makeup: 0.0,
    };
    let pts = transfer_curve(|x| compressor_out_db(&c, x), -60.0, 0.0, 61);
    assert_eq!(pts.len(), 61);
    assert!(close(pts[0].0, -60.0) && close(pts[60].0, 0.0));
    assert!(close(pts[60].1, -15.0));
    assert!(close(pts[30].0, -30.0) && close(pts[30].1, -30.0));
    // At least two points even if asked for fewer.
    assert_eq!(transfer_curve(|x| x, -60.0, 0.0, 0).len(), 2);
}
