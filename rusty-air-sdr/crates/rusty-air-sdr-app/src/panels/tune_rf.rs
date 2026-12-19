// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tune to a radio frequency from a panel (a sweep hit, an identified
//! signal): inside the band that the receiver hears, only the channel moves;
//! outside it the radio is retuned. A recording or a test signal cannot be
//! retuned: its centre stays where the file has it, so a hit beside the
//! centre must be reached with the channel's offset, never with a retune.

use super::PanelCtx;
use rusty_air_sdr_core::{Hz, SourceKind};

/// Part of the sample rate that a channel may sit away from the centre.
pub const IN_BAND: f64 = 0.45;

/// The centre and offset that put the channel on `rf`: (Some(centre) to
/// retune, offset). `centre` and `rate`: the band the receiver hears now;
/// `fixed`: the source cannot be retuned (a recording).
pub fn plan(rf: Hz, centre: Hz, rate: f64, fixed: bool) -> (Option<Hz>, Hz) {
    let off = rf - centre;
    if rate > 0.0 && (off.abs() <= IN_BAND * rate || fixed) {
        (None, off)
    } else {
        (Some(rf), 0.0)
    }
}

/// The source cannot be retuned.
pub fn fixed_source(s: Option<&SourceKind>) -> bool {
    matches!(s, Some(SourceKind::File { .. } | SourceKind::TestSignal(_)))
}

/// Tune the channel to `rf`; a note for the user when it cannot be heard
/// (a recording whose band does not reach it), else empty.
pub fn tune_rf(cx: &mut PanelCtx<'_>, rf: Hz) -> String {
    let running = cx.snapshot.sample_rate > 0.0;
    let (centre, rate) = if running { (cx.snapshot.center, cx.snapshot.sample_rate) } else { (cx.center, 0.0) };
    let fixed = fixed_source(cx.source);
    match plan(rf, centre, rate, fixed) {
        (Some(c), off) => {
            cx.tune(Some(c), Some(off));
            String::new()
        }
        (None, off) => {
            // the top bar's centre may differ from the band heard (a recording keeps its own): the offset is from the latter
            let keep = (centre - cx.center).abs() > 0.5;
            cx.tune(keep.then_some(centre), Some(off));
            if fixed && off.abs() > rate / 2.0 {
                format!(
                    "{:.4} MHz is outside the recording ({:.4} MHz +- {:.0} kHz).",
                    rf / 1e6,
                    centre / 1e6,
                    rate / 2e3
                )
            } else {
                String::new()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hit_in_a_recording_is_reached_with_the_offset() {
        // the review's case: a 100.3 MHz hit in a file centred at 100 MHz
        assert_eq!(plan(100.3e6, 100e6, 2.4e6, true), (None, 0.3e6));
        // a radio: in the band, only the channel moves
        assert_eq!(plan(100.3e6, 100e6, 2.4e6, false), (None, 0.3e6));
        // a radio: outside the band, it is retuned
        assert_eq!(plan(150e6, 100e6, 2.4e6, false), (Some(150e6), 0.0));
        // a recording never is
        assert_eq!(plan(150e6, 100e6, 2.4e6, true), (None, 50e6));
        // not running yet: retune
        assert_eq!(plan(150e6, 100e6, 0.0, false), (Some(150e6), 0.0));
    }
}
