// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The waterfall: a ring of spectrum rows in an egui texture, newest on top.
//! A row is added only when `Snapshot::spectrum_seq` changes. The ring keeps
//! the levels in dB for the whole band, so a new colour map, range, zoom or
//! pan draws the old rows again. The texture holds only the part on the screen.

use super::band_edges::{ROW_SHARE, WHOLE, floor_of, part_bins};
pub use super::waterfall_detail::DetailRow;
use super::waterfall_detail::Fine;
use super::waterfall_look::RowSmoother;
use super::waterfall_rate::{RowCombine, RowGroup};
use crate::colormap::ColorMap;
use egui::{Color32, ColorImage, Rect, TextureHandle, TextureOptions, Ui};
use levels::color_row;
use std::ops::Range;

pub use levels::WfLevels;
pub use ring::{Ring, reduce_max};

/// Maximum columns across the screen or a detail texture.
pub const MAX_COLUMNS: usize = 4096;
/// Cap the full-band pan cache at 32 MiB even on a tall desktop.
const PAN_TEXELS: usize = 8192 * 1024;
/// Widest detail row.
pub const RING_COLUMNS: usize = 4096;
/// Keep peaks across the whole capture even when looking at a small slice.
/// Bound desktop storage to 64 KiB per row. Keep the smaller mobile budget.
const FULL_COLUMNS: usize = if cfg!(any(
    target_os = "android", target_os = "ios", target_pointer_width = "32",
    all(target_os = "linux", target_arch = "aarch64")
)) { RING_COLUMNS } else { 16_384 };
/// Tallest history in rows.
pub const MAX_ROWS: usize = 2048;
const MIN_ROWS: usize = 16;

/// The waterfall widget state.
pub struct Waterfall {
    ring: Ring,
    texture: Option<TextureHandle>,
    /// Only needed when the active texture covers a narrow part of
    /// the band and rows from a previous capture are still visible.
    pan_history: Option<TextureHandle>,
    last_seq: Option<u64>,
    /// Last spectrum admitted to smoothing, including a slow row still being collected.
    last_input: Option<u64>,
    /// The map and the levels of the colours in the texture.
    colored: Option<(ColorMap, WfLevels)>,
    lut: [Color32; 256],
    full_upload: bool,
    scratch: Vec<Color32>,
    /// The columns of the ring that the texture holds (more than the screen shows, so that a pan does not make it
    /// again), and its width.
    held: (Range<usize>, usize),
    /// The columns on the screen.
    #[cfg(test)]
    seen: Range<usize>,
    /// The finer history of the part of the band that the engine sends a
    /// detail for, and whether the texture shows it.
    fine: Option<Fine>,
    fine_on: bool,
    /// The smoothing in time of the band's rows and of the detail's.
    smooth: [RowSmoother; 2],
    /// Frames a row (1: a row for every frame), how they are put together,
    /// and the running row.
    rate: (u64, RowCombine),
    /// The part of the band between the radio's filter edges, for the next row.
    inner: (f64, f64),
    group: RowGroup,
    /// Bins of the last spectrum.
    coarse_fft: usize,
    /// Rows since the history was cleared, and rows since the speed last
    /// changed while older rows were on screen (their time scale differs).
    speed_rows: (u64, Option<u64>),
    /// The centre that the columns of `ring` are lined up with (it moves by whole columns), and the centre of the
    /// last row, and the width of the band.
    place: Option<(f64, f64, f64)>,
    /// How far the centre went up since the start, in widths of the band: the bins of the finer history keep their
    /// place over the retunes.
    pos: f64,
    /// When each row came.
    ages: ages::Ages,
    /// Live rows retain their capture centre even on fast, large retunes.
    tuning: tuning::Tunings,
}

impl Default for Waterfall {
    fn default() -> Self {
        Waterfall {
            ring: Ring::new(1, MIN_ROWS),
            texture: None,
            pan_history: None,
            last_seq: None,
            last_input: None,
            colored: None,
            lut: ColorMap::Turbo.lut(),
            full_upload: true,
            scratch: Vec::new(),
            held: (0..1, 1),
            #[cfg(test)]
            seen: 0..1,
            place: None,
            pos: 0.0,
            ages: ages::Ages::default(),
            tuning: Default::default(),
            fine: None,
            fine_on: false,
            smooth: Default::default(),
            rate: (1, RowCombine::Peak),
            inner: WHOLE,
            group: RowGroup::default(),
            coarse_fft: 0,
            speed_rows: (0, None),
        }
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
fn hold_columns(width: usize, view: (f64, f64), px: usize, max: usize, now: &(Range<usize>, usize)) -> (Range<usize>, usize) {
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

fn row_floor(shown: &[f32], span: (f64, f64), inner: (f64, f64)) -> Option<f32> {
    let part = &shown[part_bins(shown.len(), span, inner)];
    floor_of(part, ROW_SHARE).or_else(|| floor_of(shown, ROW_SHARE))
}

impl Waterfall {
    /// Columns of the history.
    pub fn width(&self) -> usize {
        self.ring.width()
    }

    /// The columns on the screen and the width of the texture (tests).
    #[cfg(test)]
    pub fn shown(&self) -> (Range<usize>, usize) {
        (self.seen.clone(), self.held.1)
    }

    /// Forget the history (new source or FFT size).
    pub fn clear(&mut self) {
        self.ring = Ring::new(self.ring.width(), self.ring.height());
        self.smooth = Default::default();
        self.last_input = None;
        self.last_seq = None;
        self.group.reset();
        (self.fine, self.fine_on) = (None, false);
        self.full_upload = true;
        self.speed_rows = (0, None);
        self.place = None;
        self.ages = ages::Ages::default();
        self.tuning = Default::default();
        self.pan_history = None;
    }

    /// Rows made since the speed last changed, when rows of the old speed
    /// are still on screen (the time scale holds only for the newer ones).
    pub fn rows_since_speed_change(&self) -> Option<u64> {
        self.speed_rows.1
    }

    /// The history that the texture shows.
    fn active(&self) -> &Ring {
        match &self.fine {
            Some(f) if self.fine_on => &f.ring,
            _ => &self.ring,
        }
    }

    /// True when the finer history is on the screen (tests).
    #[cfg(test)]
    pub fn fine_shown(&self) -> bool {
        self.fine_on && self.fine.is_some()
    }

    /// The part between the filter edges that the newest row has (tests).
    #[cfg(test)]
    pub fn newest_inner(&self) -> (f64, f64) {
        self.ring.inner(self.ring.head())
    }

    /// Colour the part of a row that the texture holds.
    fn render_row(&mut self, stored: usize, levels: WfLevels) {
        let (cols, tex_w) = self.held.clone();
        let row = self.active().stored_row(stored);
        let part = row.get(cols.clone()).unwrap_or(row);
        let shown = reduce_max(part, tex_w);
        // the filter edges of the radio (as they were when the row came) are not its noise
        let w = row.len() as f64;
        let span = if part.len() == row.len() { WHOLE } else { (cols.start as f64 / w, cols.end as f64 / w) };
        let of = match &self.fine {
            Some(f) if self.fine_on => f.in_band(span, self.pos),
            _ => span,
        };
        let inner = self.ring.inner(stored);
        let find = || row_floor(&shown, of, inner);
        let all = !self.fine_on && part.len() == row.len();
        let (lo, hi) = levels.over(|| if all { self.ring.floor(stored, tex_w, find) } else { find() });
        color_row(&shown, &self.lut, lo, hi, &mut self.scratch);
        self.scratch.resize(tex_w, Color32::BLACK);
    }

    /// A row for every `frames` spectrum frames (1: every frame), put
    /// together as `how` says ([`super::waterfall_rate`]).
    pub fn set_row_rate(&mut self, frames: u64, how: RowCombine) {
        if frames.max(1) != self.rate.0 && self.speed_rows.0 > 0 {
            self.speed_rows.1 = Some(0);
        }
        self.rate = (frames.max(1), how);
    }

    /// The part of the band (fractions) between the radio's filter edges:
    /// the levels of the rows that come now are taken there.
    pub fn set_inner(&mut self, inner: (f64, f64)) {
        self.inner = inner;
    }

    pub fn needs_row(&self, seq: u64) -> bool {
        self.last_input != Some(seq)
    }

    /// As [`Waterfall::feed`], with a fast display response and optional
    /// extra averaging (`tau` seconds at `fps` frames a second), then put
    /// together into slower rows when [`Waterfall::set_row_rate`] says so.
    pub fn feed_smoothed(&mut self, spectrum: &[f32], seq: u64, detail: Option<DetailRow<'_>>, tau: f32, fps: f32) -> bool {
        if spectrum.is_empty() || self.last_input == Some(seq) {
            return false;
        }
        let steps = match self.last_input.replace(seq) {
            Some(last) if seq > last => seq - last,
            _ => {
                self.smooth = Default::default();
                self.group.reset();
                self.last_seq = None;
                1
            }
        };
        let fps = fps / steps as f32;
        let mut sm = std::mem::take(&mut self.smooth);
        let [band, fine] = &mut sm;
        let row = band.smooth(spectrum, (0.0, 1.0), tau, fps);
        let detail = detail.map(|d| if d.fresh { DetailRow { db: fine.smooth(d.db, d.span, tau, fps), ..d } } else { d });
        let added = if self.rate.0 > 1 {
            let mut group = std::mem::take(&mut self.group);
            let added = match group.add(row, seq, detail, self.rate.0, self.rate.1) {
                Some((row, detail)) => self.feed(row, seq, detail),
                None => false,
            };
            self.group = group;
            added
        } else {
            self.feed(row, seq, detail)
        };
        self.smooth = sm;
        added
    }

    /// Add the spectrum of the whole band as a row if `seq` is new. Returns
    /// true if a row was added. The history keeps up to `FULL_COLUMNS`
    /// columns, so a zoom or a pan shows the old rows too. `detail`: the
    /// finer spectrum of the part on the screen, when the engine sends one;
    /// its rows go to a second history, which [`Waterfall::paint`] shows
    /// when it covers the view.
    pub fn feed(&mut self, spectrum: &[f32], seq: u64, detail: Option<DetailRow<'_>>) -> bool {
        if spectrum.is_empty() || self.last_seq == Some(seq) {
            return false;
        }
        self.last_seq = Some(seq);
        let row = reduce_max(spectrum, spectrum.len().min(FULL_COLUMNS));
        if row.len() != self.ring.width() {
            self.ring = Ring::new(row.len(), self.ring.height());
            self.tuning.reset_rows();
            self.pan_history = None;
            self.fine = None;
            self.full_upload = true;
            self.speed_rows = (0, None);
        }
        self.coarse_fft = spectrum.len();
        let detail = detail.filter(|d| !d.db.is_empty());
        match &detail {
            // a detail from before a retune makes no history: the one there is was moved (`follow`)
            Some(d) if (d.moved == 0.0 || self.fine.is_none()) && !self.fine.as_ref().is_some_and(|f| f.win == d.window(self.pos)) => {
                self.move_fine(d.window(self.pos));
            }
            None if self.fine.is_some() => {
                self.full_upload |= self.fine_on;
                (self.fine, self.fine_on) = (None, false);
            }
            _ => {}
        }
        self.ring.push(&row);
        self.ring.set_inner(self.inner);
        self.ages.push(self.ring.height());
        self.tuning.push(self.ring.height());
        if let (Some(tex), Some((_, levels))) = (&mut self.pan_history, self.colored) {
            let width = tex.resolution()[0];
            let shown = reduce_max(&row, width);
            let (lo, hi) = levels.over(|| row_floor(&shown, WHOLE, self.inner));
            color_row(&shown, &self.lut, lo, hi, &mut self.scratch);
            let img = ColorImage::new([width, 1], std::mem::take(&mut self.scratch));
            tex.set_partial([0, self.ring.head()], img, TextureOptions::LINEAR);
        }
        self.speed_rows.0 += 1;
        self.speed_rows.1 = self.speed_rows.1.map(|n| n + 1).filter(|&n| n < self.ring.height() as u64);
        if let (Some(f), Some(d)) = (self.fine.as_mut(), &detail) {
            f.push(&row, spectrum.len(), self.pos, d);
        }
        if !self.full_upload
            && let (true, Some((_, levels))) = (self.texture.is_some(), self.colored)
        {
            let head = self.active().head();
            self.render_row(head, levels);
            let img = ColorImage::new([self.held.1, 1], std::mem::take(&mut self.scratch));
            if let Some(tex) = self.texture.as_mut() {
                tex.set_partial([0, head], img, TextureOptions::LINEAR);
            }
        }
        true
    }

    /// Build a large pan cache on a zoom change. Each complete row is
    /// independent, so split this one-off conversion across a few cores.
    fn pan_pixels(&self, width: usize, levels: WfLevels, workers: usize) -> Vec<Color32> {
        let ring = &self.ring;
        let rows = ring.height().div_ceil(workers);
        let lut = &self.lut;
        let mut pixels = vec![Color32::BLACK; width * ring.height()];
        std::thread::scope(|scope| {
            for (block, strip) in pixels.chunks_mut(width * rows).enumerate() {
                scope.spawn(move || {
                    let mut colors = Vec::with_capacity(width);
                    for (i, dst) in strip.chunks_exact_mut(width).enumerate() {
                        let r = block * rows + i;
                        let shown = reduce_max(ring.stored_row(r), width);
                        let (lo, hi) = levels.over(|| row_floor(&shown, WHOLE, ring.inner(r)));
                        color_row(&shown, lut, lo, hi, &mut colors);
                        dst.copy_from_slice(&colors);
                    }
                });
            }
        });
        pixels
    }

    fn upload(&mut self, ui: &Ui) {
        let Some((_, levels)) = self.colored else {
            return;
        };
        let (w, h) = (self.held.1, self.active().height());
        let large = self.tuning.is_live() && !self.fine_on && self.held.0.len() == self.ring.width() && w * h >= 1_000_000;
        let workers = if large { std::thread::available_parallelism().map_or(1, |n| n.get().min(6)) } else { 1 };
        let px = if workers > 1 {
            self.pan_pixels(w, levels, workers)
        } else {
            let mut pixels = Vec::with_capacity(w * h);
            for r in 0..h {
                self.render_row(r, levels);
                pixels.extend_from_slice(&self.scratch);
            }
            pixels
        };
        let img = ColorImage::new([w, h], px);
        match &mut self.texture {
            Some(t) if t.resolution() == [w, h] => t.set(img, TextureOptions::LINEAR),
            _ => self.texture = Some(ui.ctx().load_texture("rusty-air-sdr-waterfall", img, TextureOptions::LINEAR)),
        }
        self.full_upload = false;
    }

    /// Draw into `rect` the part `view` of the band (fractions of the band,
    /// low and high edge). The history has one row per physical pixel of
    /// height, and the texture at most one column per pixel of width.
    pub fn paint(&mut self, ui: &Ui, rect: Rect, view: (f64, f64), map: ColorMap, levels: WfLevels) {
        let painter = ui.painter_at(rect);
        // Unobserved parts of the history use the same colour as missing bins.
        painter.rect_filled(rect, 0.0, map.color(0.0));
        if rect.width() < 1.0 || rect.height() < 1.0 {
            return;
        }
        let ppp = ui.ctx().pixels_per_point();
        let max_side = ui.ctx().input(|i| i.max_texture_side).max(64);
        let rows = ((rect.height() * ppp).round() as usize).clamp(MIN_ROWS, MAX_ROWS.min(max_side));
        if rows != self.ring.height() {
            self.ring.set_height(rows);
            self.pan_history = None;
            self.tuning.resize(rows);
            if let Some(f) = self.fine.as_mut() {
                f.ring.set_height(rows);
            }
            self.full_upload = true;
        }
        let rate = self.place.map_or(0.0, |(_, _, rate)| rate);
        let view = self.tuning.view(view, rate);
        let capture = view;
        // the finer history when it covers the view, else the whole band
        let local = self.fine.as_ref().and_then(|f| f.local(view, self.pos));
        if local.is_some() != self.fine_on {
            self.fine_on = local.is_some();
            self.full_upload = true;
        }
        let view = local.unwrap_or(view);
        let px = ((rect.width() * ppp) as usize).clamp(1, MAX_COLUMNS.min(max_side));
        let width = self.active().width();
        let span = (view.1 - view.0).max(1e-12);
        // Retuning used to re-colour every row whenever another capture
        // crossed a texture margin. Cache the entire live band when we can
        // still provide one texel per pixel. Only upload the new row as we pan.
        let full = ((px as f64 / span).ceil() as usize).min(width);
        let limit = max_side.min(8192).min(PAN_TEXELS / rows);
        let held = if self.tuning.is_live() && !self.fine_on && full <= limit {
            (0..width, full.max(1).next_power_of_two().min(width).min(limit))
        } else {
            hold_columns(width, view, px, MAX_COLUMNS.min(max_side), &self.held)
        };
        if held != self.held {
            self.held = held;
            self.full_upload = true;
        }
        #[cfg(test)]
        {
            self.seen = view_columns(self.active().width(), view.0, view.1);
        }
        let recolor = match self.colored {
            Some((m, l)) => m != map || l.differs(&levels),
            None => true,
        };
        if recolor {
            if self.colored.map(|c| c.0) != Some(map) {
                self.lut = map.lut();
            }
            self.colored = Some((map, levels));
            self.full_upload = true;
            self.pan_history = None;
        }
        if self.full_upload || self.texture.is_none() {
            self.upload(ui);
        }
        let Some(tex) = &self.texture else { return };
        // the texture covers whole columns: it can reach past the view edges
        let w = self.active().width() as f64;
        let x_of = |col: usize| rect.left() + ((col as f64 / w - view.0) / span) as f32 * rect.width();
        let (left, right) = (x_of(self.held.0.start), x_of(self.held.0.end));
        let active = tuning::Strip { tex: tex.id(), x: left..right };
        let fraction = (capture.1 - capture.0).max(1e-12);
        let history = if (self.fine_on || self.held.0.len() != width) && self.tuning.mixed() {
            // A deep zoom's active texture cannot address the bins from
            // before the hop. Cache them once, then upload one row at a time.
            let cols = self.ring.width().min(limit);
            if self.pan_history.as_ref().is_none_or(|t| t.resolution() != [cols, rows]) {
                let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(6));
                let pixels = self.pan_pixels(cols, levels, workers);
                let img = ColorImage::new([cols, rows], pixels);
                self.pan_history = Some(ui.ctx().load_texture("waterfall-pan-history", img, TextureOptions::LINEAR));
            }
            let x = |p: f64| rect.left() + ((p - capture.0) / fraction) as f32 * rect.width();
            tuning::Strip { tex: self.pan_history.as_ref().unwrap().id(), x: x(0.0)..x(1.0) }
        } else {
            self.pan_history = None;
            tuning::Strip { tex: tex.id(), x: left..right }
        };
        tuning::paint(&painter, rect, active, history, fraction * rate, self);
    }
}

mod ages;
mod history;
mod levels;
mod ring;
mod tuning;
#[cfg(test)]
mod retune_tests;
#[cfg(test)]
mod tests;
