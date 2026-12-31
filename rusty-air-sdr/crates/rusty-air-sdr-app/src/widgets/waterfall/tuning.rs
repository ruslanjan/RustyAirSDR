// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Paint each live row in its own capture coordinates. A retune changes
//! only the incoming rows, while zoom and in-band pan still work on all rows.

use super::Waterfall;
use egui::{Color32, Painter, Rect, TextureId, pos2};
use std::{collections::VecDeque, ops::Range};

#[derive(Default)]
pub(super) struct Tunings {
    center: Option<f64>,
    rows: VecDeque<f64>,
    desired_offset: Option<f64>,
    axis_correction: f64,
    /// Usable capture width for zoomed panning, and the last painted
    /// view's offset from the capture centre and spare travel per side.
    usable: Option<f64>,
    pan: Option<(f64, f64)>,
}

impl Waterfall {
    /// A live radio may move many times per second. Leave the old rows
    /// alone, including the fine rows, and shift only a row still forming.
    pub fn follow_live(&mut self, center: f64, rate: f64) {
        if let Some((_, last, old_rate)) = self.place
            && self.tuning.is_live() && old_rate == rate && rate > 0.0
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

    /// Offset of the next displayed centre from the requested hardware centre.
    /// Keep this crop while the spectrum uses spare bins awaiting a retune.
    pub fn set_live_view(&mut self, offset_hz: f64) {
        self.tuning.usable = None;
        self.tuning.desired_offset = offset_hz.is_finite().then_some(offset_hz);
    }

    /// Scroll through overlapping captures at their actual frequencies.
    /// Stop each old row at its own edge when it runs out of samples.
    pub fn set_live_pan(&mut self, usable: f64) {
        self.tuning.desired_offset = None;
        self.tuning.usable = Some(usable);
    }

    /// Add this to the frequency on the spectrum axis to tune to what was
    /// received at this point in the last painted waterfall (0 = top).
    pub fn row_offset(&self, fraction_down: f32) -> f64 {
        let height = self.ring.height();
        let age = ((fraction_down * height as f32) as usize).min(height - 1);
        match (self.tuning.rows.get(age), self.tuning.center) {
            (Some(row), Some(center)) => row - center + self.tuning.axis_correction + self.tuning.shift(age),
            _ => 0.0,
        }
    }
}

impl Tunings {
    pub(super) fn is_live(&self) -> bool {
        self.center.is_some()
    }

    pub(super) fn reset_rows(&mut self) {
        self.rows.clear();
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

    pub(super) fn view(&mut self, covered: (f64, f64), rate: f64) -> (f64, f64) {
        self.axis_correction = 0.0;
        self.pan = self.usable.map(|usable| {
            let offset = (covered.0 + covered.1 - 1.0) * rate * 0.5;
            let room = (usable - (covered.1 - covered.0) * rate).max(0.0) * 0.5;
            (offset, room)
        });
        let Some(offset) = self.desired_offset.take() else { return covered };
        if !self.is_live() || rate <= 0.0 {
            return covered;
        }
        let span = (covered.1 - covered.0).clamp(0.0, 1.0);
        let start = ((1.0 - span) * 0.5 + offset / rate).clamp(0.0, 1.0 - span);
        let correction = (start - covered.0) * rate;
        if correction.abs() < 1e-6 {
            return covered;
        }
        self.axis_correction = correction;
        (start, start + span)
    }

    /// Extra crop in Hz applied to a stored row. Drawing and clicking
    /// must use the same shift, including when only part of a hop fits.
    fn shift(&self, age: usize) -> f64 {
        let (Some((offset, room)), Some(center), Some(row)) = (self.pan, self.center, self.rows.get(age)) else {
            return 0.0;
        };
        if center == *row {
            return 0.0;
        }
        (center - row + offset).clamp(-room, room) - offset
    }

    pub(super) fn mixed(&self) -> bool {
        self.pan.is_some() && self.rows.iter().any(|c| Some(*c) != self.center)
    }
}

/// New rows use the active texture. A previous capture can require
/// columns outside a narrow detail texture.
pub(super) struct Strip {
    pub tex: TextureId,
    pub x: Range<f32>,
}

/// One quad per run of equal crops, split at the ring wrap.
pub(super) fn paint(painter: &Painter, rect: Rect, active: Strip, history: Strip, hz: f64, w: &Waterfall) {
    let (head, height) = (w.active().head(), w.active().height());
    let frac = |row| row as f32 / height as f32;
    // Align physical pixel centres to texture rows so linear filtering
    // cannot mix neighbouring rows received at different frequencies.
    let ppp = painter.pixels_per_point();
    let top = (rect.top() * ppp).round();
    let lines = (rect.height() * ppp).round();
    let y = |row| (top + lines * frac(row)) / ppp;
    let mut first = 0;
    while first < height {
        let start = (head + first) % height;
        let limit = height.min(first + height - start);
        let shift = w.tuning.shift(first);
        let mut end = limit;
        if w.tuning.pan.is_some() {
            end = first + 1;
            while end < limit && w.tuning.shift(end) == shift {
                end += 1;
            }
        }
        let strip = if shift == 0.0 { &active } else { &history };
        let dx = (shift / hz.max(1e-12)) as f32 * rect.width();
        let dst = Rect::from_min_max(pos2(strip.x.start - dx, y(first)), pos2(strip.x.end - dx, y(end)));
        let uv = Rect::from_min_max(pos2(0.0, frac(start)), pos2(1.0, frac(start + end - first)));
        painter.image(strip.tex, dst, uv, Color32::WHITE);
        first = end;
    }
}
