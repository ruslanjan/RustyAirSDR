// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Choose the columns to keep, independently of the texture backend.

use std::{ops::Range, time::Duration};

/// Wait for a stable zoom before re-colouring the whole live band. A
/// previously reduced row keeps its strongest bin in each column. Only
/// the resolution changes during the wait, never the displayed RF span.
#[derive(Default)]
pub(super) struct Zoom {
    pending: Option<(usize, f64)>,
}

impl Zoom {
    pub(super) fn live(&mut self, now: f64, needed: usize, limit: usize, cached: Option<usize>) -> (usize, Option<Duration>) {
        const SETTLE: f64 = 0.120;
        let target = needed.max(1).next_power_of_two().min(limit);
        let pending = self.pending.take();
        // A texture with over two texels per display pixel can hide
        // a narrow peak during minification. Shrink immediately.
        if let Some(old) = cached
            && old < target
            && now.is_finite()
        {
            let since = match pending {
                Some((size, t)) if size == needed && t <= now => t,
                _ => now,
            };
            let remaining = SETTLE - (now - since);
            if remaining > 0.0 {
                self.pending = Some((needed, since));
                return (old, Some(Duration::from_secs_f64(remaining)));
            }
        }
        (target, None)
    }
}

/// The columns of a ring of `width` columns that touch the part `lo..hi`
/// of the band (fractions, 0 = the low edge). At least one column.
pub fn view_columns(width: usize, lo: f64, hi: f64) -> Range<usize> {
    let w = width.max(1);
    let (lo, hi) = if lo.is_finite() && hi.is_finite() && hi > lo { (lo, hi) } else { (0.0, 1.0) };
    let a = ((lo * w as f64).floor().max(0.0) as usize).min(w - 1);
    let b = ((hi * w as f64).ceil().max(0.0) as usize).clamp(a + 1, w);
    a..b
}

/// The columns that the texture holds and its width, for a view (fractions of a ring of `width` columns) on `px`
/// pixels: the view and half its width on each side, so that a pan only moves the texture. What it holds now (`now`)
/// stays while the view is in it and its columns are about as fine as the pixels.
pub(super) fn hold_columns(width: usize, view: (f64, f64), px: usize, max: usize, now: &(Range<usize>, usize)) -> (Range<usize>, usize) {
    let cols = view_columns(width, view.0, view.1);
    // texture columns for a column of the ring: the same while a view moves over the edge of the band
    let across = ((view.1 - view.0) * width as f64).max(1.0);
    let need = if across.is_finite() { (px as f64 / across).min(1.0) } else { 1.0 };
    let (held, tex_w) = (&now.0, now.1);
    let have = tex_w as f64 / held.len().max(1) as f64;
    if held.start <= cols.start && held.end >= cols.end && held.end <= width.max(1) && have >= 0.99 * need && (have <= 2.0 * need || held.len() <= cols.len()) {
        return now.clone();
    }
    let room = cols.len() / 2;
    let all = cols.start.saturating_sub(room)..(cols.end + room).min(width.max(1));
    let tex_w = (all.len() as f64 * need).ceil() as usize;
    let len = all.len();
    (all, tex_w.clamp(1, max.min(len)))
}
