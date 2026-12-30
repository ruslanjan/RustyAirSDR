// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! How the waterfall shows a weak signal: where the noise floor sits in
//! the colours and in the spectrum and how many dB the colours span (with
//! automatic levels), and the smoothing of its rows in time (OnAir's
//! "Auto: under the floor", "Auto: range" and "Waterfall time smoothing").
//! The controls are in `display_settings`; the noise floor also has a
//! slider beside the spectrum.

use super::waterfall::WfLevels;
use super::waterfall_rate::{ROW_RATES, RowCombine};
use serde::{Deserialize, Serialize};

/// Least and most dB the colours span with automatic levels.
pub const SPAN_DB: (f32, f32) = (10.0, 80.0);
/// Least and most dB under the noise floor where the colours start (less
/// than 0: the noise is under the start, black).
pub const BELOW_DB: (f32, f32) = (-12.0, 15.0);
/// `below_db` of the default look: the "Noise floor" control reads its
/// value from here (0 dB), so plus lifts the noise and minus hides it.
pub const DEFAULT_BELOW_DB: f32 = 3.0;
/// Longest smoothing of the rows, in seconds.
pub const MAX_SMOOTH_S: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WfLook {
    /// dB the colours span from their start (automatic levels): fewer dB
    /// give a weak signal brighter colours over the noise.
    pub span_db: f32,
    /// dB under the noise floor where the colours start (automatic
    /// levels): more lifts the noise, and what is just over it, out of the
    /// dark end of the map; less than 0 puts the noise in the black. The
    /// spectrum moves with it (`floor_lift`): the "Noise floor" control.
    pub below_db: f32,
    /// Extra power averaging of each row, in seconds (0: off).
    /// Smooths the noise; a short burst is smeared over a few rows.
    pub smooth_s: f32,
    /// Automatic levels taken for each row from its own noise floor, not
    /// for the whole view (OnAir has no such switch: its range follows
    /// slowly). A gain change then shows at once and leaves the colours of
    /// the old rows as they were; the colour scale reads dB over the floor.
    pub per_row: bool,
    /// Rows a second (0: a row for every spectrum frame). Slower rows
    /// keep a longer time on the screen, for watching a band.
    pub row_rate: f32,
    /// How the frames of a slower row are put together.
    pub combine: RowCombine,
}

impl Default for WfLook {
    fn default() -> Self {
        WfLook { span_db: 40.0, below_db: DEFAULT_BELOW_DB, smooth_s: 0.0, per_row: true, row_rate: 0.0, combine: RowCombine::Peak }
    }
}

/// The listed speed nearest to `r` (a hand-edited value between two
/// would light no speed button); 0, not a number or below: every frame.
fn listed_rate(r: f32) -> f32 {
    if !(r.is_finite() && r > 0.0) {
        return 0.0;
    }
    let off = |v: f32| (v.ln() - r.ln()).abs();
    ROW_RATES[1..].iter().copied().min_by(|a, b| off(*a).total_cmp(&off(*b))).unwrap_or(0.0)
}

impl WfLook {
    /// The values in their ranges (a hand-edited settings file).
    pub fn sane(self) -> WfLook {
        let d = WfLook::default();
        let fix = |v: f32, (lo, hi): (f32, f32), def: f32| if v.is_finite() { v.clamp(lo, hi) } else { def };
        WfLook {
            span_db: fix(self.span_db, SPAN_DB, d.span_db),
            below_db: fix(self.below_db, BELOW_DB, d.below_db),
            smooth_s: fix(self.smooth_s, (0.0, MAX_SMOOTH_S), d.smooth_s),
            per_row: self.per_row,
            row_rate: listed_rate(self.row_rate),
            combine: self.combine,
        }
    }

    /// The "Noise floor" control: dB the noise is lifted in the picture
    /// over the default (plus: higher in the spectrum and brighter in the
    /// waterfall; minus: lower and darker, down to out of sight).
    pub fn floor_lift(&self) -> f32 {
        self.below_db - DEFAULT_BELOW_DB
    }

    /// The waterfall range for a noise floor of `floor` dB.
    pub fn range(&self, floor: f32) -> (f32, f32) {
        let lo = floor - self.below_db;
        (lo, lo + self.span_db.max(SPAN_DB.0))
    }

    /// How the waterfall colours its rows: with `auto` levels, per row or
    /// from `range` (the automatic range of the whole view); without, from
    /// `range` (Min and Max).
    pub fn levels(&self, auto: bool, range: (f32, f32)) -> WfLevels {
        if auto && self.per_row {
            WfLevels::PerRow { below: self.below_db, span: self.span_db.max(SPAN_DB.0) }
        } else {
            WfLevels::Fixed(range.0, range.1)
        }
    }
}

/// The help of the "Noise floor" control.
pub const FLOOR_HELP: &str = "Where the noise sits in the picture. Plus lifts it higher in the spectrum and brighter in the waterfall, so what is just over it shows; minus pushes it down and darker, so the noise goes out of sight and only signals stay. Works with Automatic levels.";

/// Display response to rising and falling levels. The waterfall responds
/// faster to keep the start and end of a short burst visible.
#[derive(Clone, Copy)]
pub(super) enum Response {
    Trace,
    Waterfall,
}

impl Response {
    fn weights(self, fps: f32) -> (f32, f32) {
        // Fraction of the change in dB to show in one 30 Hz frame.
        let (attack, decay) = match self {
            Self::Trace => (0.688_524_6, 0.491_803_3),
            Self::Waterfall => (0.934_426_25, 0.786_885_26),
        };
        let weight = |w: f32| 1.0 - (1.0 - w).powf(30.0 / fps);
        (weight(attack), weight(decay))
    }
}

/// The display follows the engine's levels in dB. The optional, longer
/// average is in power, before this envelope. Neither affects the decoder.
#[derive(Debug, Default)]
pub struct RowSmoother {
    pow: Vec<f32>,
    out: Vec<f32>,
    key: (usize, u64, u64, bool),
}

impl RowSmoother {
    /// One fresh waterfall row, with optional power averaging over `tau` s.
    pub fn smooth(&mut self, row: &[f32], span: (f64, f64), tau: f32, fps: f32) -> &[f32] {
        self.frame(row, span, tau, fps, Response::Waterfall)
    }

    /// `fps` is the effective rate including skipped frames. Zero means
    /// repaint the previous frame, unless the view now needs other bins.
    pub(super) fn frame(&mut self, row: &[f32], span: (f64, f64), tau: f32, fps: f32, response: Response) -> &[f32] {
        let average = tau.is_finite() && tau >= 0.005;
        let key = (row.len(), span.0.to_bits(), span.1.to_bits(), average);
        if self.key != key {
            self.key = key;
            self.out.clear();
            self.out.extend_from_slice(row);
            self.pow.clear();
            if average {
                self.pow.extend(row.iter().copied().map(db_to_pow));
            }
            return &self.out;
        }
        if !fps.is_finite() || fps <= 0.0 {
            return &self.out;
        }
        let (rise, fall) = response.weights(fps);
        let follow = |old: &mut f32, level: f32| {
            if old.is_finite() && level.is_finite() {
                let weight = if level > *old { rise } else { fall };
                *old += weight * (level - *old);
            } else {
                // No history across a gap at an edge of the capture.
                *old = level;
            }
        };
        if average {
            let alpha = 1.0 - (-1.0 / (fps * tau)).exp();
            for ((old, p), &v) in self.out.iter_mut().zip(&mut self.pow).zip(row) {
                let power = db_to_pow(v);
                if !old.is_finite() || !v.is_finite() {
                    *p = power;
                    *old = v;
                } else {
                    *p += alpha * (power - *p);
                    follow(old, 10.0 * p.max(1e-30).log10());
                }
            }
        } else {
            // Usually the engine has already averaged enough power. This
            // path needs no per-bin exponentials or logarithms.
            for (old, &v) in self.out.iter_mut().zip(row) {
                follow(old, v);
            }
        }
        &self.out
    }
}

fn db_to_pow(v: f32) -> f32 {
    if v.is_finite() { 10f32.powf(v / 10.0) } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_and_sane_values() {
        let l = WfLook::default();
        assert_eq!(l.range(-100.0), (-103.0, -63.0));
        let bad = WfLook { span_db: f32::NAN, below_db: 99.0, smooth_s: -1.0, per_row: false, row_rate: 99.0, ..WfLook::default() }.sane();
        assert_eq!(bad, WfLook { span_db: 40.0, below_db: BELOW_DB.1, smooth_s: 0.0, per_row: false, row_rate: 10.0, ..WfLook::default() });
        // a speed between two listed ones becomes the nearer, so a button is lit
        assert_eq!(listed_rate(3.0), 2.0);
        assert_eq!(listed_rate(0.3), 0.2);
        assert_eq!(listed_rate(0.01), 1.0 / 30.0);
        assert_eq!(listed_rate(-1.0), 0.0);
        assert!(ROW_RATES.iter().all(|&r| listed_rate(r) == r));
        // per row only with automatic levels
        assert_eq!(l.levels(true, (-100.0, -60.0)), WfLevels::PerRow { below: 3.0, span: 40.0 });
        assert_eq!(l.levels(false, (-100.0, -60.0)), WfLevels::Fixed(-100.0, -60.0));
        let whole = WfLook { per_row: false, ..l };
        assert_eq!(whole.levels(true, (-100.0, -60.0)), WfLevels::Fixed(-100.0, -60.0));
        // a settings file from before the switch: per row
        let old: WfLook = ron::from_str("(span_db: 30.0, below_db: 2.0, smooth_s: 0.5)").unwrap();
        assert!(old.per_row && old.row_rate == 0.0 && old.combine == RowCombine::Peak);
    }

    #[test]
    fn slow_waterfall_counts_each_input_once_and_resets_between_sources() {
        use super::super::waterfall::Waterfall;
        let mut w = Waterfall::default();
        w.set_row_rate(2, RowCombine::Peak);
        assert!(!w.feed_smoothed(&[-95.0; 8], 1, None, 0.0, 30.0));
        assert!(!w.feed_smoothed(&[-20.0; 8], 1, None, 0.0, 30.0));
        assert!(w.feed_smoothed(&[-95.0; 8], 2, None, 0.0, 30.0));
        assert_eq!(w.history(1).next().unwrap(), &[-95.0; 8]);
        w.clear();
        w.set_row_rate(1, RowCombine::Peak);
        assert!(w.feed_smoothed(&[-30.0; 8], 2, None, 0.0, 30.0));
        assert_eq!(w.history(1).next().unwrap(), &[-30.0; 8]);
    }

    #[test]
    fn waterfall_tracks_a_burst_and_drops_missing_bins_immediately() {
        let mut s = RowSmoother::default();
        for tau in [0.0, 1.0] {
            let frame = |s: &mut RowSmoother, v| s.smooth(&[v], (0.0, 1.0), tau, 30.0)[0];
            assert_eq!(frame(&mut s, -100.0), -100.0);
            let up = frame(&mut s, -80.0);
            let down = frame(&mut s, -100.0);
            if tau == 0.0 {
                assert!((up + 81.31).abs() < 0.01, "{up}");
                assert!((down + 96.02).abs() < 0.01, "{down}");
            }
            assert_eq!(frame(&mut s, f32::NEG_INFINITY), f32::NEG_INFINITY);
            assert_eq!(frame(&mut s, -105.0), -105.0);
        }
    }

    #[test]
    fn smoothing_flattens_the_noise_and_keeps_no_data() {
        let mut s = RowSmoother::default();
        // The first frame has no history.
        assert_eq!(s.smooth(&[-90.0, -80.0], (0.0, 1.0), 0.0, 30.0), &[-90.0, -80.0]);
        let mut last = Vec::new();
        for i in 0..300 {
            let a = if i % 2 == 0 { -90.0 } else { -80.0 };
            last = s.smooth(&[a, f32::NEG_INFINITY], (0.0, 1.0), 1.0, 30.0).to_vec();
        }
        // the mean power of -90 and -80 dB is -82.6 dB: the row no longer jumps 10 dB
        assert!((last[0] + 82.6).abs() < 0.5, "{}", last[0]);
        assert_eq!(last[1], f32::NEG_INFINITY);
        // another part of the band starts again
        let r = s.smooth(&[-70.0, -70.0], (0.2, 0.4), 1.0, 30.0).to_vec();
        assert_eq!(r, vec![-70.0, -70.0]);
    }
}
