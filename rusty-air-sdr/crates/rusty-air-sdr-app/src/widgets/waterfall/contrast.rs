// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Display-only waterfall levels. The ring always holds the original dBFS.

use super::reduce_max;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Levels {
    /// dB above the display black point of each row.
    Auto,
    /// Fixed dBFS, including when replaying history.
    Manual(f32, f32),
}

impl Levels {
    pub fn range(self) -> (f32, f32) {
        match self {
            Self::Auto => (0.0, 32.0),
            Self::Manual(lo, hi) => (lo, hi),
        }
    }
}

#[derive(Default)]
pub(super) struct Contrast {
    average: Vec<f32>,
    bins: Vec<f32>,
    scratch: Vec<f32>,
}

fn percentile(values: &[f32], pct: usize, scratch: &mut Vec<f32>) -> Option<f32> {
    scratch.clear();
    scratch.extend(values.iter().copied().filter(|v| v.is_finite()));
    if scratch.is_empty() {
        return None;
    }
    let k = scratch.len() * pct / 100;
    Some(*scratch.select_nth_unstable_by(k, f32::total_cmp).1)
}

impl Contrast {
    pub fn reset(&mut self) {
        self.average.clear();
    }

    pub fn pixels(&mut self, row: &[f32], visible: &[f32], width: usize) -> Vec<f32> {
        // Use the full row so zooming in on one station does not make it
        // the background. Remove common gain before smoothing across time.
        let Some(floor) = percentile(row, 20, &mut self.scratch) else {
            self.reset();
            return vec![f32::NEG_INFINITY; width];
        };
        self.average.resize(visible.len(), f32::NEG_INFINITY);
        self.bins.clear();
        for (&db, avg) in visible.iter().zip(&mut self.average) {
            if !db.is_finite() {
                *avg = f32::NEG_INFINITY;
                self.bins.push(*avg);
                continue;
            }
            let rel = db - floor;
            // The engine already averages power. Lightly smooth the residual
            // in dB before peak reduction. Keep a fast path for strong bursts.
            *avg = if avg.is_finite() { *avg + 0.22 * (rel - *avg) } else { rel };
            self.bins.push(avg.max(rel - 6.0));
        }
        let mut pixels = reduce_max(&self.bins, width);
        // Peak reduction raises the background more on narrow screens.
        // Limit the adjustment so busy channels cannot set their own black point.
        let black = percentile(&pixels, 85, &mut self.scratch).unwrap_or(0.0).clamp(0.0, 6.0);
        for db in &mut pixels {
            *db -= black;
        }
        pixels
    }
}
