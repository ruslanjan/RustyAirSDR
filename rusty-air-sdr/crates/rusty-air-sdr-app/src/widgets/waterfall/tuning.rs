// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! A retune must not cut columns off the old rows. Keep them as received
//! and move the texture at draw time where the frequencies still overlap.

use super::Waterfall;
use egui::{Color32, Painter, Rect, TextureId, pos2};
use std::{collections::VecDeque, ops::Range};

#[derive(Default)]
pub(super) struct Tunings {
    center: Option<f64>,
    rows: VecDeque<f64>,
    /// First row and difference from the live frequency axis, newest first.
    sections: Vec<(usize, f64)>,
    height: usize,
}

impl Waterfall {
    /// A live radio may move many times per second. Leave the old rows
    /// alone, including the fine rows, and shift only a row still forming.
    pub fn follow_live(&mut self, center: f64, rate: f64) {
        if let Some((_, last, old_rate)) = self.place
            && old_rate == rate && rate > 0.0
        {
            if last != center {
                self.smooth = Default::default();
                self.group.shift((center - last) / rate);
            }
        } else if self.place.is_some() {
            self.clear();
        }
        self.place = Some((center, center, rate));
        self.tuning.center = Some(center);
    }

    /// Correction to the live axis for a point in an earlier tuning.
    pub fn row_offset(&self, fraction_down: f32) -> f64 {
        let row = (fraction_down.clamp(0.0, 1.0) * self.tuning.height as f32) as usize;
        self.tuning.sections.iter().rev().find(|(first, _)| *first <= row).map_or(0.0, |&(_, delta)| delta)
    }

    /// How much of the picture at the top shares the live axis.
    pub fn live_fraction(&self) -> f32 {
        let t = &self.tuning;
        t.sections.iter().find(|(_, d)| *d != 0.0).map_or(1.0, |&(i, _)| i as f32 / t.height as f32)
    }
}

impl Tunings {
    pub(super) fn reset_rows(&mut self) {
        self.rows.clear();
        self.sections.clear();
    }

    pub(super) fn resize(&mut self, height: usize) {
        self.rows.truncate(height);
    }

    pub(super) fn push(&mut self, height: usize) {
        if let Some(c) = self.center {
            self.rows.push_front(c);
            self.resize(height);
        }
    }

    /// Keep a row aligned with the live dial if its texture still covers
    /// the screen. Otherwise show its own band, with an explicit boundary
    /// and its own frequency mapping for clicks.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint(&mut self, painter: &Painter, tex: TextureId, rect: Rect, x: Range<f32>, hz: f64, head: usize, height: usize) {
        self.height = height;
        self.sections.clear();
        let px = if hz > 0.0 { f64::from(rect.width()) / hz } else { 0.0 };
        let shifted = |d: f64| (d * px) as f32;
        let mut first = 0;
        while first < height {
            let center = self.center.unwrap_or_default();
            let old = self.rows.get(first).copied().unwrap_or(center);
            let d = old - center;
            let dx = shifted(d);
            let aligned = x.start + dx <= rect.left() + 0.01 && x.end + dx >= rect.right() - 0.01;
            let (dx, offset) = if aligned { (dx, 0.0) } else { (0.0, d) };
            if self.sections.last().is_none_or(|&(_, v)| v != offset) {
                self.sections.push((first, offset));
            }
            let start = (head + first) % height;
            let limit = height.min(first + height - start);
            let mut end = first + 1;
            while end < limit && self.rows.get(end).copied().unwrap_or(center) == old {
                end += 1;
            }
            let frac = |row| row as f32 / height as f32;
            let y = |row| rect.top() + rect.height() * frac(row);
            let dst = Rect::from_min_max(pos2(x.start + dx, y(first)), pos2(x.end + dx, y(end)));
            let uv = Rect::from_min_max(pos2(0.0, frac(start)), pos2(1.0, frac(start + end - first)));
            painter.image(tex, dst, uv, Color32::WHITE);
            first = end;
        }
    }
}
