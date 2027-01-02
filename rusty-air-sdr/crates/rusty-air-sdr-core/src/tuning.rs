// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tuning policy shared by radio controllers. All offsets are in Hz.

use crate::Hz;

/// Part of the band on each side of the centre where a click only moves the
/// channel (as the C++ `tunedrag::clickPlan`). A click farther out retunes
/// the radio.
pub const INSIDE_FRAC: f64 = 0.45;

/// What a click or a typed frequency does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TunePlan {
    /// Only the channel moves: the new offset from the radio's centre.
    Offset(Hz),
    /// The radio retunes: the new centre (the offset becomes 0).
    Center(Hz),
}

/// Where a click on `target` (Hz, absolute) tunes, as the C++
/// `spectrumTune`: inside [`INSIDE_FRAC`] of the band only the channel
/// moves; outside it, the radio centre goes to the target. A source that
/// cannot retune (a file) always moves the channel only.
pub fn tune_plan(target: Hz, center: Hz, rate: f64, can_retune: bool) -> TunePlan {
    let offset = target - center;
    if !can_retune || !rate.is_finite() || offset.abs() < rate * INSIDE_FRAC { TunePlan::Offset(offset) } else { TunePlan::Center(target) }
}

/// Round an offset to a sensible tuning step for the mode.
pub fn snap_offset(offset: Hz, step: Hz) -> Hz {
    if step <= 0.0 {
        offset
    } else {
        (offset / step).round() * step
    }
}

/// The step for a drag, where the mode's own step would move the channel in jumps of more than `most` Hz: a tenth of it,
/// a hundredth and so on.
pub fn drag_step(step: Hz, most: Hz) -> Hz {
    // Dividing infinity never makes progress. Use continuous tuning for an invalid step.
    if !step.is_finite() {
        return 0.0;
    }
    let mut s = step;
    while s > most && s >= 10.0 {
        s /= 10.0;
    }
    s
}

/// The offset for a finger that has the marker at `raw`: on the tuning step, inside `lo..hi`.
pub fn held_offset(raw: Hz, step: Hz, lo: Hz, hi: Hz) -> Hz {
    let kept = raw.clamp(lo, hi.max(lo));
    let on = snap_offset(kept, step);
    // the step at an edge can be outside; a view narrower than a step has none
    let inside = [on, on - step, on + step].into_iter().find(|o| (lo..=hi).contains(o));
    inside.unwrap_or_else(|| kept.round().clamp(lo, hi.max(lo)))
}

/// The offset of a channel that wants to be at `want` from the centre: there, but inside `lo..hi`. A channel that was
/// farther out when the drag began (at `from`) is not pushed in, and can come in.
pub fn kept_offset(want: Hz, from: Hz, (lo, hi): (Hz, Hz)) -> Hz {
    want.clamp(lo.min(from), hi.max(from))
}

/// The part `lo..hi` of the band for the line of a channel that reaches from `b_lo` to `b_hi` around it: all of the
/// channel is in it. One as wide as the band stays in the middle.
pub fn room_for((lo, hi): (Hz, Hz), (b_lo, b_hi): (Hz, Hz)) -> (Hz, Hz) {
    ((lo - b_lo.min(0.0)).min(0.0), (hi - b_hi.max(0.0)).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_retunable_sources_move_the_center_at_the_band_boundary() {
        let center = 100_000_000.0;
        for sign in [-1.0, 1.0] {
            let target = center + sign * 450.0;
            assert_eq!(tune_plan(target, center, 1_000.0, true), TunePlan::Center(target));
            assert_eq!(tune_plan(target, center, 1_000.0, false), TunePlan::Offset(sign * 450.0));
            assert_eq!(tune_plan(target - sign, center, 1_000.0, true), TunePlan::Offset(sign * 449.0));
            assert_eq!(tune_plan(target, center, f64::NAN, true), TunePlan::Offset(sign * 450.0));
        }
    }

    #[test]
    fn snapping() {
        assert_eq!(snap_offset(12_345.0, 1000.0), 12_000.0);
        assert_eq!(snap_offset(12_345.0, 0.0), 12_345.0);
        assert_eq!(drag_step(10e3, 500.0), 100.0);
        assert_eq!(drag_step(10e3, 40e3), 10e3);
        assert_eq!(drag_step(0.0, 1.0), 0.0);
        assert_eq!(drag_step(5.0, 1e-9), 5.0);
        assert_eq!(drag_step(f64::INFINITY, 1.0), 0.0);
    }

    #[test]
    fn the_marker_stays_on_the_step_and_in_the_view() {
        assert_eq!(held_offset(12_400.0, 5_000.0, -50e3, 50e3), 10_000.0);
        assert_eq!(held_offset(12_600.0, 5_000.0, -50e3, 50e3), 15_000.0);
        // past an edge that is not on the step
        assert_eq!(held_offset(90e3, 5_000.0, -48e3, 48e3), 45_000.0);
        assert_eq!(held_offset(-90e3, 5_000.0, -48e3, 48e3), -45_000.0);
        // a fractional view can contain no whole Hz at all
        assert_eq!(held_offset(100.3, 1_000.0, 100.2, 100.4), 100.2);
        // a view narrower than a step: a plain frequency in it
        assert_eq!(held_offset(12_345.6, 100e3, 10e3, 20e3), 12_346.0);
        assert_eq!(held_offset(12_345.6, 0.0, 10e3, 20e3), 12_345.6);
    }

    #[test]
    fn the_channel_keeps_its_frequency_until_the_edge_of_the_band() {
        let room = (-1.08e6, 1.08e6);
        assert_eq!(kept_offset(150e3, 200e3, room), 150e3);
        assert_eq!(kept_offset(700e3, 200e3, room), 700e3);
        // the edge takes it along, on both sides
        assert_eq!(kept_offset(-1.3e6, 200e3, room), -1.08e6);
        assert_eq!(kept_offset(1.09e6, 1.08e6, room), 1.08e6);
        // a channel nearer to the end of the band is not pushed in, and can come in
        assert_eq!(kept_offset(1.16e6, 1.15e6, room), 1.15e6);
        assert_eq!(kept_offset(1.14e6, 1.15e6, room), 1.14e6);
        // the filter of the radio is not even
        assert_eq!(kept_offset(-300e3, 200e3, (-100e3, 300e3)), -100e3);
    }

    #[test]
    fn all_of_a_wide_channel_stays_in_the_band() {
        let room = (-1.08e6, 1.08e6);
        assert_eq!(room_for(room, (-100e3, 100e3)), (-980e3, 980e3));
        // one sideband
        assert_eq!(room_for(room, (0.0, 2_800.0)), (-1.08e6, 1_077_200.0));
        // nearly as wide as the band, and wider
        assert_eq!(room_for(room, (-1e6, 1e6)), (-80e3, 80e3));
        assert_eq!(room_for(room, (-3e6, 3e6)), (0.0, 0.0));
    }
}
