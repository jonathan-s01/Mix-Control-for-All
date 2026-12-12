// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Meter history, peaks and spoken meter text (spec 7.4).

use std::collections::VecDeque;

/// At or above this level counts as clipping, in dBFS. VERIFY the threshold (spec 7.4).
pub const CLIP_DBFS: f64 = -0.5;
/// Below this level a meter is spoken as "no signal".
pub const SILENCE_DBFS: f64 = -90.0;

/// Recent meter levels for one meter. Times are milliseconds on any steady clock.
#[derive(Debug, Clone, Default)]
pub struct MeterHistory {
    samples: VecDeque<(u64, Option<f64>)>,
}

impl MeterHistory {
    /// How much history is kept.
    pub const KEEP_MS: u64 = 5_000;

    /// Adds a level (dBFS, None for silence) at time `now_ms`.
    pub fn push(&mut self, now_ms: u64, db: Option<f64>) {
        self.samples.push_back((now_ms, db));
        while let Some(&(t, _)) = self.samples.front() {
            if now_ms.saturating_sub(t) > Self::KEEP_MS {
                self.samples.pop_front();
            } else {
                break;
            }
        }
    }

    /// The peak over the last `window_ms`. Outer None: no samples in that window. Inner None:
    /// silence throughout.
    pub fn peak(&self, now_ms: u64, window_ms: u64) -> Option<Option<f64>> {
        let mut any = false;
        let mut peak: Option<f64> = None;
        for &(t, db) in self.samples.iter().rev() {
            if now_ms.saturating_sub(t) > window_ms {
                break;
            }
            any = true;
            peak = match (peak, db) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
        }
        any.then_some(peak)
    }

    /// The latest level.
    pub fn latest(&self) -> Option<Option<f64>> {
        self.samples.back().map(|&(_, db)| db)
    }
}

/// Speaks a meter peak: "Vocal 1, peak minus 18", "Vocal 1, no signal",
/// "Vocal 1, peak 0, clipping". Whole decibels: meters move too fast for decimals.
pub fn speak_meter(name: &str, peak: Option<f64>) -> String {
    match peak {
        Some(db) if db >= SILENCE_DBFS => {
            let r = db.round();
            let level = if r == 0.0 {
                "0".to_string()
            } else if r < 0.0 {
                format!("minus {}", -r)
            } else {
                format!("plus {r}")
            };
            if db >= CLIP_DBFS {
                format!("{name}, peak {level}, clipping")
            } else {
                format!("{name}, peak {level}")
            }
        }
        _ => format!("{name}, no signal"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_over_window() {
        let mut h = MeterHistory::default();
        h.push(0, Some(-10.0));
        h.push(500, Some(-30.0));
        h.push(1500, None);
        h.push(1900, Some(-24.0));
        assert_eq!(h.peak(2000, 1000), Some(Some(-24.0)));
        assert_eq!(h.peak(2000, 2000), Some(Some(-10.0)));
        assert_eq!(h.peak(5000, 1000), None);
        assert_eq!(h.latest(), Some(Some(-24.0)));
        h.push(9000, None);
        assert_eq!(h.peak(9000, 10_000), Some(None), "old samples dropped");
    }

    #[test]
    fn spoken() {
        assert_eq!(speak_meter("Vocal 1", Some(-18.06)), "Vocal 1, peak minus 18");
        assert_eq!(speak_meter("Vocal 1", Some(-0.2)), "Vocal 1, peak 0, clipping");
        assert_eq!(speak_meter("Vocal 1", Some(-95.0)), "Vocal 1, no signal");
        assert_eq!(speak_meter("Vocal 1", None), "Vocal 1, no signal");
        assert_eq!(speak_meter("Bus 1", Some(-0.4)), "Bus 1, peak 0, clipping");
    }
}
