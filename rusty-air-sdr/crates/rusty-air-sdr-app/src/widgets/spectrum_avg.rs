// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Smoothing of the spectrum line and averaging in time (OnAir's "Spectrum averaging").
//! The engine sends 30 spectra a second; with a fast radio each one jumps
//! by the noise, and the trace flickers. The average is of power, over a
//! time constant in seconds, so a steady signal keeps its level and the
//! noise settles into a calm line. The waterfall keeps its own smoothing.

use super::waterfall_look::{Response, RowSmoother};

/// Longest averaging of the trace, in seconds.
pub const MAX_AVG_S: f32 = 3.0;

/// The setting in its range (a hand-edited settings file).
pub fn sane(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, MAX_AVG_S) } else { 0.0 }
}

/// Calm the small variations between adjacent screen columns after peak
/// reduction. A 1:2:1 filter fades out between 2 and 4 dB of contrast on
/// either side, so a narrow carrier neither shrinks nor spreads. Only
/// this frame contributes, including the first one after a retune.
pub(super) fn smooth_columns(db: &mut [f32]) {
    if db.len() < 3 {
        return;
    }
    let mut left = db[0];
    for i in 1..db.len() - 1 {
        let (mid, right) = (db[i], db[i + 1]);
        let contrast = (left - mid).abs().max((right - mid).abs());
        if contrast < 4.0 && left.is_finite() && mid.is_finite() && right.is_finite() {
            let weight = ((4.0 - contrast) * 0.5).min(1.0);
            db[i] = mid + weight * 0.25 * ((left - mid) + (right - mid));
        }
        left = mid;
    }
}

/// The averaged trace of the spectrum view.
#[derive(Debug, Default)]
pub struct TraceAverager {
    smoother: RowSmoother,
    /// The radio's centre of the average: a retune starts it again.
    center: f64,
}

impl TraceAverager {
    /// The trace `db` (of part `span` of the band at `center`) averaged
    /// over `tau` s at `fps` frames a second. `steps`: the engine frames
    /// since the last call (0: none, a repaint shows the last average; more
    /// than 1: the screen skipped frames, and the one shown stands for all
    /// of them, so the average keeps its time constant in seconds).
    pub fn trace(&mut self, db: &[f32], span: (f64, f64), center: f64, steps: u32, tau: f32, fps: f32) -> &[f32] {
        if center.to_bits() != self.center.to_bits() {
            self.center = center;
            self.smoother = RowSmoother::default();
        }
        let rate = if steps == 0 { 0.0 } else { fps / steps as f32 };
        self.smoother.frame(db, span, tau, rate, Response::Trace)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoothing_keeps_single_column_bursts_sharp_without_a_trail() {
        let mut line = [-100.0, -102.0, -100.0, -102.0, -100.0, -94.0, -100.0, -61.0, -100.0];
        smooth_columns(&mut line);
        assert_eq!(&line[1..4], &[-101.0; 3]);
        assert_eq!(&line[4..], &[-100.0, -94.0, -100.0, -61.0, -100.0]);
    }

    #[test]
    fn a_capture_edge_does_not_pull_the_line_down() {
        let mut line = [f32::NEG_INFINITY, -100.0, -102.0, f32::NAN];
        smooth_columns(&mut line);
        assert_eq!(&line[1..3], &[-100.0, -102.0]);
        assert!(line[3].is_nan());
        smooth_columns(&mut []);
        smooth_columns(&mut [-100.0]);
    }

    #[test]
    fn trace_rises_faster_than_it_falls_and_redraws_only_on_new_data() {
        let mut a = TraceAverager::default();
        let mut frame = |v, steps| a.trace(&[v], (0.0, 1.0), 1e8, steps, 0.0, 30.0)[0];
        assert_eq!(frame(-100.0, 1), -100.0);
        let up = frame(-80.0, 1);
        assert!((up + 86.23).abs() < 0.01, "{up}");
        assert_eq!(frame(-80.0, 0), up);
        let down = frame(-100.0, 1);
        assert!((down + 93.00).abs() < 0.01, "{down}");
        assert!((frame(-100.0, 3) + 99.08).abs() < 0.01);
    }

    #[test]
    fn panning_to_a_different_detail_of_the_same_frame_never_reuses_old_bins() {
        for tau in [0.0, 0.15] {
            let mut a = TraceAverager::default();
            a.trace(&[-30.0], (0.2, 0.3), 1e8, 1, tau, 30.0);
            assert_eq!(a.trace(&[-94.0], (0.6, 0.7), 1e8, 0, tau, 30.0), &[-94.0]);
        }
    }

    #[test]
    fn averaging_calms_the_trace() {
        let mut a = TraceAverager::default();
        // The first frame has no history.
        assert_eq!(a.trace(&[-90.0], (0.0, 1.0), 1e8, 1, 0.0, 30.0), &[-90.0]);
        let mut spread = (f32::MAX, f32::MIN);
        for i in 0..600 {
            let v = if i % 2 == 0 { -95.0 } else { -85.0 };
            let t = a.trace(&[v], (0.0, 1.0), 1e8, 1, 1.0, 30.0)[0];
            if i > 300 {
                spread = (spread.0.min(t), spread.1.max(t));
            }
        }
        // the frames jump 10 dB, the average under 1 dB
        assert!(spread.1 - spread.0 < 1.0, "{spread:?}");
        // a repaint without a new frame does not move the average
        let last = a.trace(&[-50.0], (0.0, 1.0), 1e8, 0, 1.0, 30.0)[0];
        assert!((last - spread.0).abs() < 1.0 || (last - spread.1).abs() < 1.0, "{last}");
        // a retune starts again
        assert_eq!(a.trace(&[-50.0], (0.0, 1.0), 2e8, 1, 1.0, 30.0), &[-50.0]);
        assert_eq!(sane(f32::NAN), 0.0);
    }

    #[test]
    fn a_slow_screen_averages_over_the_same_seconds() {
        // a step from -100 to -80 dB, seen at 30 frames a second and at 10
        // (every third engine frame drawn): after 1 s both are as far along
        let (mut fast, mut slow) = (TraceAverager::default(), TraceAverager::default());
        fast.trace(&[-100.0], (0.0, 1.0), 1e8, 1, 1.0, 30.0);
        slow.trace(&[-100.0], (0.0, 1.0), 1e8, 1, 1.0, 30.0);
        let mut f = 0.0;
        for _ in 0..30 {
            f = fast.trace(&[-80.0], (0.0, 1.0), 1e8, 1, 1.0, 30.0)[0];
        }
        let mut s = 0.0;
        for _ in 0..10 {
            s = slow.trace(&[-80.0], (0.0, 1.0), 1e8, 3, 1.0, 30.0)[0];
        }
        assert!((f - s).abs() < 0.1, "{f} {s}");
        assert_eq!(sane(9.0), MAX_AVG_S);
    }
}
