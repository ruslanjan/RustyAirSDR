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
    rows: VecDeque<Row>,
}

struct Row {
    center: f64,
    /// The cached texture can start at a different column in each capture.
    texture_center: f64,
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

    /// Frequency width of the active ring, which may be a detail FFT.
    pub(super) fn ring_hz(&self) -> f64 {
        let rate = self.place.map_or(0.0, |(_, _, rate)| rate);
        match &self.fine {
            Some(f) if self.fine_on => {
                let (a, b) = f.in_band((0.0, 1.0), self.pos);
                rate * (b - a)
            }
            _ => rate,
        }
    }
}

impl Tunings {
    pub(super) fn is_live(&self) -> bool {
        self.center.is_some()
    }

    pub(super) fn whole_band(&mut self) {
        for row in &mut self.rows {
            row.texture_center = row.center;
        }
    }

    pub(super) fn reset_rows(&mut self) {
        self.rows.clear();
    }

    pub(super) fn resize(&mut self, height: usize) {
        self.rows.truncate(height);
    }

    pub(super) fn push(&mut self, height: usize) {
        if let Some(c) = self.center {
            self.rows.push_front(Row { center: c, texture_center: c });
            self.resize(height);
        }
    }

    /// When zoomed, load the part of each original row under the current
    /// axis. Move by whole bins here and leave the fractional part to paint.
    pub(super) fn columns(&mut self, age: usize, cols: Range<usize>, width: usize, hz: f64) -> Range<usize> {
        let (Some(center), Some(row)) = (self.center, self.rows.get_mut(age)) else { return cols };
        let step = hz / width as f64;
        let shift = if step > 0.0 { ((center - row.center) / step).round() } else { 0.0 };
        let start = (cols.start as f64 + shift).clamp(0.0, width.saturating_sub(cols.len()) as f64) as usize;
        row.texture_center = row.center + (start as f64 - cols.start as f64) * step;
        start..start + cols.len()
    }

    /// A drag normally only moves the quads. Reload when the texture runs
    /// out of margin but the original samples still cover that part.
    pub(super) fn needs_columns(&self, view: (f64, f64), cols: &Range<usize>, width: usize, hz: f64) -> bool {
        let Some(center) = self.center else { return false };
        if cols.len() == width || hz <= 0.0 {
            return false;
        }
        let w = width as f64;
        self.rows.iter().any(|r| {
            let old = (r.center - center) / hz * w;
            let tex = (r.texture_center - center) / hz * w;
            let lo = (view.0 * w).max(old);
            let hi = (view.1 * w).min(old + w);
            lo < hi && (lo < cols.start as f64 + tex - 0.5 || hi > cols.end as f64 + tex + 0.5)
        })
    }

    /// Use one frequency axis even when only part of a row overlaps.
    /// The painter clips it. Panning back can reveal the original row.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint(&self, painter: &Painter, tex: TextureId, rect: Rect, x: Range<f32>, hz: f64, head: usize, height: usize) {
        let px = if hz > 0.0 { f64::from(rect.width()) / hz } else { 0.0 };
        let center = self.center.unwrap_or_default();
        let at = |i: usize| self.rows.get(i).map_or(center, |r| r.texture_center);
        let frac = |row| row as f32 / height as f32;
        // Keep a physical pixel on the centre of its texture row. Linear
        // filtering across a retune would mix two different RF positions.
        let ppp = painter.pixels_per_point();
        let top = (rect.top() * ppp).round();
        let lines = (rect.height() * ppp).round();
        let y = |row| (top + lines * frac(row)) / ppp;
        let mut first = 0;
        while first < height {
            let old = at(first);
            let dx = ((old - center) * px) as f32;
            let start = (head + first) % height;
            let limit = height.min(first + height - start);
            let mut end = first + 1;
            while end < limit && at(end) == old {
                end += 1;
            }
            if x.end + dx > rect.left() && x.start + dx < rect.right() {
                let dst = Rect::from_min_max(pos2(x.start + dx, y(first)), pos2(x.end + dx, y(end)));
                let uv = Rect::from_min_max(pos2(0.0, frac(start)), pos2(1.0, frac(start + end - first)));
                painter.image(tex, dst, uv, Color32::WHITE);
            }
            first = end;
        }
    }
}
