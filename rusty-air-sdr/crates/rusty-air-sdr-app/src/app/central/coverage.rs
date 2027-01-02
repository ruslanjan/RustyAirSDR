// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Map a requested RF view to the samples available during retuning.

use crate::widgets::spectrum::Band;
use rusty_air_sdr_core::Hz;

/// Pan immediately through spare samples, then wait at the last fully
/// drawable position. The requested centre can be many retunes ahead.
/// A full-width view has no spare bins, so keep the last axis with its FFT.
pub(super) fn covered_view(requested: Band, pic: Band, shift: Hz, usable: Option<(Hz, Hz)>) -> Band {
    let (mut lo, mut hi) = rusty_air_sdr_engine::valid_span(pic.rate, shift);
    if let Some((from, to)) = usable {
        // Fit zoomed views inside the actual passband. A receiver can
        // have a narrower or asymmetric passband even at the 80% setting.
        lo = lo.max(from);
        hi = hi.min(to);
    }
    let half = requested.rate / 2.0;
    let center = if lo + half <= hi - half {
        pic.center + (requested.center - pic.center).clamp(lo + half, hi - half)
    } else {
        // Tune-beside can leave fewer valid samples than the entire
        // requested width. Never pan beyond the physical capture.
        let room = ((pic.rate - requested.rate) / 2.0).max(0.0);
        pic.center + (requested.center - pic.center).clamp(-room, room)
    };
    Band { center, ..requested }
}

/// Translate the incoming row once, before reduction. Missing edge bins
/// stay missing, and can never wrap around as a signal at the other end.
pub(super) fn center_row(db: &mut [f32], shift: f64) {
    let n = db.len();
    let by = ((shift.abs() * n as f64).round() as usize).min(n);
    if shift > 0.0 {
        db.copy_within(by.., 0);
        db[n - by..].fill(f32::NEG_INFINITY);
    } else {
        db.copy_within(..n - by, by);
        db[..by].fill(f32::NEG_INFINITY);
    }
}

/// The part of the band `data` (fractions) that the engine makes a finer spectrum of, for a screen that shows `vis`.
/// While the radio goes to a new centre the screen reaches over an edge of the samples: the part keeps its width, and
/// for the whole band there is no part.
pub(super) fn finer_part(vis: Band, data: Band) -> Option<(f64, f64)> {
    let w = vis.rate / data.rate;
    // also false for a rate that is not known
    if !(w > 0.0 && w < 0.999) {
        return None;
    }
    let lo = ((vis.lo() - data.lo()) / data.rate).clamp(0.0, 1.0 - w);
    Some((lo, lo + w))
}
