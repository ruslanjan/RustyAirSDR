// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The history of the waterfall: as dB rows (to save it as a picture), and at a retune.

use super::super::waterfall_detail::Window;
use super::{Fine, Waterfall};

impl Waterfall {
    /// The next row is of a band of `rate` Hz around `center`: after a retune the rows that are there move, so that
    /// they stay at their frequencies.
    pub fn follow(&mut self, center: f64, rate: f64) {
        if self.tuning.is_live() {
            self.clear();
        }
        let cols = self.ring.width();
        let known = self.place.filter(|p| p.2 == rate && cols > 1 && rate > 0.0);
        let Some((at, last, _)) = known else {
            if self.place.is_some_and(|p| p.2 != rate) {
                // a band of another width: the columns of the rows there are have other frequencies
                self.clear();
            }
            self.place = Some((center, center, rate));
            return;
        };
        if last == center {
            return;
        }
        let part = (center - last) / rate;
        if !part.is_finite() {
            return;
        }
        self.retuned(part);
        let col_hz = rate / cols as f64;
        let k = ((center - at) / col_hz).round();
        self.place = Some((at + k * col_hz, center, rate));
        if k != 0.0 {
            self.ring.shift(-(k.clamp(-1e9, 1e9) as isize));
            self.full_upload |= !self.fine_on;
        }
        // the part of the band on the screen stays the same: the finer history goes there with what it has
        if let Some(f) = &self.fine {
            let win = f.win.moved((self.pos * f.win.fft as f64).round() as i64 - ((self.pos - part) * f.win.fft as f64).round() as i64);
            self.move_fine(win);
        }
    }

    /// The finer history goes to the bins `win`, with what it has of them.
    pub(super) fn move_fine(&mut self, win: Window) {
        let old = self.fine.take();
        if self.fine_on {
            // the columns in the texture are copied: it goes along as it is when all of them are still there
            let by = old.as_ref().and_then(|f| f.win.columns_right(&win));
            let to = |c: usize| by.and_then(|by| usize::try_from(c as i64 + by).ok());
            match (to(self.held.0.start), to(self.held.0.end)) {
                (Some(a), Some(b)) if b <= win.width() => self.held.0 = a..b,
                _ => self.full_upload = true,
            }
        }
        self.fine = Some(Fine::rebuild(&self.ring, self.coarse_fft, self.pos, old, win));
    }

    /// The radio's centre went up by `part` of the band. What the next row is made from besides its own frame (the
    /// average in time, the frames of a slow row) must not mix two centres: the average starts again, and the frames
    /// of a slow row move with their frequencies (a row must still come when the retunes do not stop).
    fn retuned(&mut self, part: f64) {
        self.smooth = Default::default();
        self.group.shift(part);
        self.pos += part;
    }

    /// The newest `n` rows of the history in dB (newest first), each
    /// [`Self::width`] columns (a picture of the waterfall to save).
    pub fn history(&self, n: usize) -> impl Iterator<Item = &[f32]> {
        (0..n.min(self.ring.height())).map(|age| self.ring.row_by_age(age))
    }
}
