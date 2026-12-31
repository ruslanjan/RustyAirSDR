// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The middle of the window: the state line, the spectrum, the divider, the
//! waterfall and the level sliders, and the mouse on them.
//!
//! The mouse on the spectrum and the waterfall:
//! * click or drag with the left button: the mode listens there (the offset);
//! * the wheel: the offset moves by the tuning step, a notch a step;
//! * Ctrl + wheel (or a pinch): zoom around the pointer;
//! * Shift + wheel, or a drag with the right or the middle button: pan; at
//!   the edge of the band such a drag moves the radio's centre frequency;
//! * a drag of an edge of the channel: the filter gets wider or narrower;
//! * drag the frequency scale to pan, then move the radio at the edge;
//! * when a drag moves the radio the channel stays on its frequency, until it
//!   comes to the edge of the band (`kept.rs`);
//! * a drag of the divider: more spectrum or more waterfall.

use super::RustyAirSdrApp;
use crate::format::format_rate;
use crate::widgets::rx_state::RxState;
use crate::widgets::spectrum::{Band, CENTER_COLOR, SpectrumOut, SpectrumParams, Trace, paint_center_arrow};
use crate::widgets::spectrum_trace::detail_moved;
use crate::widgets::waterfall::DetailRow;
use super::no_signal::{no_signal_blank, shade_no_signal, signal_part, usable_part};
use crate::widgets::{view::{FreqView, bin_range, span_zoom_limit}, waterfall_rate::{frames_per_row, rows_per_sec}, waterfall_scale::paint_scales};
use super::plot_input::Drawn;
use egui::{Color32, CursorIcon, Id, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use rusty_air_sdr_core::Hz;
use rusty_air_sdr_engine::{Snapshot, Tap, TapCtx, TapEvent, TapMask};
use std::sync::Arc;

mod kept;
mod levels;
mod tuning;
pub(super) use {kept::Kept, tuning::Grid};

/// Share of the height that the spectrum takes when the user did not move the divider.
pub const DEFAULT_SPEC_FRAC: f32 = 0.42;
/// Height of the divider between the spectrum and the waterfall.
const DIVIDER_H: f32 = 7.0;
/// Touch pad movement (points) that makes one tuning step.
pub(super) const POINTS_PER_STEP: f32 = 40.0;

/// Wakes the window when the engine has a new spectrum frame, so the frame
/// is on the screen at once (the window does not poll for it).
pub(super) struct RepaintTap(pub egui::Context);

/// The wait of [`RepaintTap`]'s repaint. It is not zero because egui draws
/// two passes for each immediate request (`Context::request_repaint`) and
/// one for a request with a wait: with zero the window drew each spectrum
/// frame twice.
const REPAINT_WAIT: std::time::Duration = std::time::Duration::from_millis(1);

impl Tap for RepaintTap {
    fn name(&self) -> &str {
        "repaint"
    }
    fn wants(&self) -> TapMask {
        TapMask::SPECTRUM
    }
    fn preview_ready(&mut self) {
        self.0.request_repaint_after(REPAINT_WAIT);
    }
    fn event(&mut self, ev: &TapEvent<'_>, _ctx: &mut TapCtx) {
        if matches!(ev, TapEvent::Spectrum { .. }) {
            self.0.request_repaint_after(REPAINT_WAIT);
        }
    }
}

/// Resolution of the spectrum: (Hz per FFT bin, Hz per screen pixel).
pub fn resolution(rate: f64, fft: usize, shown: f64, px: f32) -> (f64, f64) {
    let rbw = if fft > 0 { rate / fft as f64 } else { 0.0 };
    let per_px = if px > 0.0 { shown / f64::from(px) } else { 0.0 };
    (rbw, per_px)
}

/// "281 Hz", "2.87 kHz", "1.8 MHz".
pub fn hz_text(hz: f64) -> String {
    if !hz.is_finite() {
        "--".to_owned()
    } else if hz >= 1e6 {
        format!("{:.3} MHz", hz / 1e6).replace(".000 ", " ")
    } else if hz >= 1e3 {
        format!("{:.2} kHz", hz / 1e3)
    } else {
        format!("{hz:.0} Hz")
    }
}

/// The frequency axis on the screen: the view and its pixels.
#[derive(Debug, Clone, Copy)]
pub(super) struct Axis {
    pub view: Band,
    pub x0: f32,
    pub x1: f32,
}

impl Axis {
    pub fn hz_per_px(&self) -> f64 {
        let w = f64::from(self.x1 - self.x0);
        if w > 0.0 { self.view.rate / w } else { 0.0 }
    }
    /// The frequency at screen x (inside the view).
    pub fn freq(&self, x: f32) -> Hz {
        self.view.lo() + f64::from(x.clamp(self.x0, self.x1) - self.x0) * self.hz_per_px()
    }
    pub fn x(&self, freq: Hz) -> f32 {
        let k = self.hz_per_px();
        if k > 0.0 { self.x0 + ((freq - self.view.lo()) / k) as f32 } else { self.x0 }
    }
}

/// Where the parts were drawn last frame (the mouse tests aim at them).
#[cfg(test)]
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Geom {
    pub dial: Hz,
    pub view: Option<Band>,
    pub x: (f32, f32),
    pub spectrum: Option<Rect>,
    pub waterfall: Option<Rect>,
    pub divider: Option<Rect>,
    pub scale: Option<Rect>,
    pub max_slider: Option<Rect>,
    pub floor_slider: Option<Rect>,
    /// The line of `kept.rs`, and the handle of the marker.
    pub hint: Option<Rect>,
    pub handle: Option<Rect>,
    /// The part of the band that the noise floor is taken from.
    pub inner: (f64, f64),
}

impl RustyAirSdrApp {
    /// The view of the frequency axis (zoom of the settings, pan of this run).
    fn view(&self, band: Band) -> FreqView {
        FreqView { zoom: self.s.zoom, pan: self.view_pan }.clamped(band, self.view_limit())
    }

    /// The highest zoom that the user can choose now (1 without a spectrum).
    pub(super) fn max_zoom(&self) -> f32 {
        span_zoom_limit(self.snap.spectrum.len(), self.band().rate, self.display_fraction())
    }

    /// The highest zoom that a view keeps (1 before the first spectrum): the spectrum is empty for a moment at each start
    /// and change of the band, and the zoom of before must come back with it.
    fn view_limit(&self) -> f32 {
        span_zoom_limit(self.snap.spectrum.len().max(usize::from(self.snap.spectrum_seq > 0)), self.band().rate, self.display_fraction())
    }

    pub(super) fn set_view(&mut self, v: FreqView) {
        self.s.zoom = v.zoom;
        self.view_pan = v.pan;
    }

    /// The line above the spectrum: the state of the receiver.
    fn state_line(&self, ui: &mut Ui) {
        let snap = &self.snap;
        ui.horizontal(|ui| {
            ui.weak("State");
            let st = &snap.status;
            let mut text = self.rx_state().text();
            // what the receiver says of the signal; many say only "searching"
            if snap.running && !snap.failed && !snap.starting && !st.text.is_empty() && !st.text.eq_ignore_ascii_case("searching") {
                text = format!("{text}: {}", st.text);
            }
            // a long state (the calls of both DMR slots) is cut at the edge and shown whole under the pointer: it must
            // not make the spectrum wider than its room
            ui.add(egui::Label::new(text).truncate());
        });
    }

    /// The header of the spectrum: title, channel, centre, panorama and resolution.
    fn spectrum_header(&mut self, ui: &mut Ui, band: Band, vis: Band, bins: usize, plot_px: f32) {
        if self.mobile.on {
            return self.phone_spectrum_header(ui, band, vis);
        }
        // wrapped: a narrow spectrum puts the frequencies on more lines
        ui.horizontal_wrapped(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            ui.label(RichText::new("SPECTRUM").strong());
            ui.monospace(format!("{:.4} MHz", (band.center + self.s.offset) / 1e6))
                .on_hover_text("Where the mode listens. Click the spectrum or turn the wheel on it to move it.");
            ui.label(RichText::new(format!("\u{25BC} {:.4} MHz", band.center / 1e6)).monospace().color(CENTER_COLOR))
                .on_hover_text("The radio's centre frequency (the arrow on the spectrum). Drag the frequency scale to move it.");
            self.run_state_label(ui);
            // the trace of a zoomed view is from a larger FFT (`Snapshot::detail`)
            let fft = Trace::pick(&self.snap.spectrum, self.snap.detail.as_deref(), self.picture().0, vis).fft;
            let fft = if fft == self.snap.spectrum.len() { self.snap.measured_bins() } else { fft };
            let fft = if fft > 0 || self.s.prefs.fft_auto { fft } else { self.s.fft_size };
            let (rbw, per_px) = resolution(band.rate, fft, vis.rate, plot_px);
            // a narrow window has room for the bandwidth only, on a line of its own
            let mut text = format!("RBW {}  {}/px  BW {}", hz_text(rbw), hz_text(per_px), hz_text(vis.rate));
            if ui.available_size_before_wrap().x < text_width(ui, &text) + 12.0 {
                text = format!("BW {}", hz_text(vis.rate));
                if ui.available_size_before_wrap().x < text_width(ui, &text) + 12.0 {
                    ui.end_row();
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.weak(text).on_hover_text(format!(
                    "Resolution bandwidth: {} per FFT bin ({} bins of {}). The plot shows {} bins.",
                    hz_text(rbw),
                    fft,
                    format_rate(band.rate),
                    if band.rate > 0.0 { (vis.rate / band.rate * fft as f64).round() as usize } else { bins }
                ));
            });
        });
        self.spectrum_tool_row(ui);
    }

    pub(super) fn central(&mut self, ui: &mut Ui) {
        // `data` is the band of the samples; `band` is the band that the radio
        // is going to. The last complete FFT can predate both of them.
        let data = self.band();
        let band = self.display_band();
        let (pic, dc_shift) = self.picture();
        let snap = Arc::clone(&self.snap);
        if !self.mobile.on {
            // the phone layout has the state in its top bar
            self.state_line(ui);
            ui.separator();
        }
        let n = snap.spectrum.len();
        // a lost radio still "runs" while it is tried again
        let live = snap.running && !snap.failed;
        let max_zoom = self.view_limit();
        if n > 0 && let Some(z) = self.zoom_option.take() {
            self.s.zoom = z;
        }
        // a new channel that is not on the screen: bring the view to it
        let screen = self.view_band(band);
        let mut view = self.view(screen);
        if self.followed_offset != Some(self.s.offset) {
            self.followed_offset = Some(self.s.offset);
            view = view.following(screen, band.center + self.s.offset, max_zoom);
        }
        self.set_view(view);
        let requested = view.visible(screen);
        self.spectrum_view = finer_part(requested, data);
        // Keep accepting every drag and wheel step while the device catches
        // up. Only the painted axis is limited by the samples on hand.
        let vis = if live && n > 0 && self.can_retune() && band.center != pic.center {
            let usable = if self.crop_edges() { snap.usable } else { None };
            covered_view(requested, pic, dc_shift, usable)
        } else {
            requested
        };

        let slider_w = 48.0;
        let plot_w = (ui.available_width() - slider_w - 8.0).max(100.0);
        // Resolution and bin indices belong to the capture even if the
        // display stops short of the radio's filter edges.
        self.spectrum_header(ui, Band { center: band.center, ..data }, vis, bin_range(data, n, vis).len(), plot_w);
        self.filter_bar(ui, band);
        let full_h = ui.available_height();
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(plot_w, full_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                // Keep the channel handles reachable on a landscape phone.
                let strip = (self.s.show_bands && (!self.mobile.on || full_h >= 165.0)).then(|| {
                    let height = if self.mobile.on { 44.0 } else { 21.0 };
                    ui.allocate_exact_size(vec2(plot_w, height), Sense::click())
                });
                // A phone's full-sized memory buttons can otherwise cover
                // the filter handles. Give them their own row above the trace.
                let labels = (self.mobile.on && ui.available_height() >= 175.0 && self.has_favourites(vis))
                    .then(|| ui.allocate_space(vec2(plot_w, 51.0)).1);
                let plots_h = ui.available_height();
                let frac = self.s.spec_frac.clamp(0.15, 0.85);
                let spec_h = ((plots_h - DIVIDER_H) * frac).max(80.0);
                self.spectrum.set_measured_bins(snap.measured_bins());
                let out = self.spectrum.ui(
                    ui,
                    &SpectrumParams {
                        spectrum: &snap.spectrum,
                        seq: snap.spectrum_seq,
                        valid: signal_part(pic.rate, dc_shift),
                        usable: usable_part(pic.rate, snap.usable),
                        detail: snap.detail.as_deref(),
                        band: pic,
                        tuned: band.center,
                        view: vis,
                        mode: self.s.mode,
                        channel_band: self.channel_band(),
                        offset: self.s.offset,
                        peak_hold: self.s.peak_hold,
                        auto_range: self.s.auto_range,
                        spec_range: (self.s.spec_min_db, self.s.spec_max_db),
                        wf_range: (self.s.wf_min_db, self.s.wf_max_db),
                        wf_look: self.s.waterfall,
                        avg_s: self.s.spec_avg_s,
                        fps: super::SPECTRUM_FPS,
                        height: spec_h,
                        labels: self.s.show_labels,
                        grid: !self.s.prefs.hide_grid,
                        floor_line: self.s.prefs.floor_line,
                    },
                );
                let axis = Axis { view: vis, x0: out.x_range.0, x1: out.x_range.1 };
                if let Some((rect, response)) = strip {
                    self.band_strip(ui, rect, response, axis);
                }
                #[cfg(test)]
                {
                    self.geom.view = Some(vis);
                    self.geom.x = out.x_range;
                    self.geom.spectrum = Some(out.response.rect);
                    self.geom.inner = out.inner;
                }
                shade_no_signal(ui.painter(), out.response.rect, axis, pic, dc_shift, true);
                self.plot_overlays(&ui.painter_at(out.response.rect), out.response.rect, axis);
                if self.s.faint_marks
                    && let Some(f) = snap.faint.as_deref()
                {
                    let x = |hz: f64| axis.x(hz);
                    crate::widgets::faint_marks::paint(&ui.painter_at(out.response.rect), out.response.rect, (vis.lo(), vis.hi()), pic.center, f, self.s.show_labels, &x);
                }
                if n > 0 && !live && !snap.starting {
                    super::no_signal::shade_old(ui, out.response.rect, self.rx_state());
                }
                let scale = self.freq_scale(ui, &out, axis);
                self.edge_marks(ui, (out.response.id, out.response.rect), band, axis, true);
                self.spectrum_favourites(ui, labels.unwrap_or(out.response.rect), axis);
                self.show_channel_button(ui, out.response.rect, axis, band);
                self.divider(ui, plot_w, plots_h);
                let waterfall = self.waterfall_area(ui, &snap, band, axis, &out);
                let bias = (self.crop_edges() && self.s.zoom > 1.0).then_some(screen.center - band.center);
                self.drawn = Some(Drawn { axis, bias, max_zoom, scale, plots: [out.response.id, waterfall] });
            });
            ui.allocate_ui_with_layout(vec2(slider_w, full_h), egui::Layout::top_down(egui::Align::Center), |ui| {
                self.level_sliders(ui, full_h)
            });
        });
    }

    /// A zoomed pan can leave the station outside the plot. Keep listening
    /// there and offer a way back without resetting the user's zoom.
    fn show_channel_button(&mut self, ui: &mut Ui, rect: Rect, axis: Axis, band: Band) {
        let channel = band.center + self.s.offset;
        if self.s.zoom <= 1.0 || (axis.view.lo()..=axis.view.hi()).contains(&channel) || self.snap.spectrum.is_empty() {
            return;
        }
        let left = channel < axis.view.lo();
        let size = if self.mobile.on { vec2(124.0, 44.0) } else { vec2(114.0, 24.0) };
        if rect.height() < size.y + 8.0 || axis.x1 - axis.x0 < size.x + 10.0 {
            return;
        }
        let x = if left { axis.x0 + 5.0 } else { axis.x1 - size.x - 5.0 };
        let area = Rect::from_min_size(pos2(x, rect.bottom() - size.y - 5.0), size);
        let label = if left { "< Show channel" } else { "Show channel >" };
        if ui.put(area, egui::Button::new(label).min_size(size))
            .on_hover_text("Return to the tuned frequency at this zoom.").clicked()
        {
            self.followed_offset = None;
        }
    }

    /// The divider between the spectrum and the waterfall.
    fn divider(&mut self, ui: &mut Ui, width: f32, full_h: f32) {
        let (rect, resp) = ui.allocate_exact_size(vec2(width, DIVIDER_H), Sense::click_and_drag());
        #[cfg(test)]
        {
            self.geom.divider = Some(rect);
        }
        if resp.dragged() && full_h > 1.0 {
            self.s.spec_frac = (self.s.spec_frac + resp.drag_delta().y / full_h).clamp(0.15, 0.85);
        }
        if resp.double_clicked() {
            self.s.spec_frac = DEFAULT_SPEC_FRAC;
        }
        let active = resp.hovered() || resp.dragged();
        if active {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
        }
        let v = ui.visuals();
        let color = if active { v.widgets.hovered.fg_stroke.color } else { v.widgets.noninteractive.bg_stroke.color };
        let c = rect.center();
        ui.painter().line_segment([pos2(c.x - 24.0, c.y), pos2(c.x + 24.0, c.y)], Stroke::new(if active { 3.0 } else { 2.0 }, color));
        resp.on_hover_text("Drag to give the spectrum or the waterfall more room. Double-click for the default.");
    }

    /// The waterfall, lined up with the plot's frequency axis.
    fn waterfall_area(&mut self, ui: &mut Ui, snap: &Snapshot, band: Band, axis: Axis, out: &SpectrumOut) -> Id {
        let avail = ui.available_rect_before_wrap();
        let rect = Rect::from_min_max(pos2(axis.x0.max(avail.left()), avail.top()), pos2(axis.x1.min(avail.right()), avail.bottom()));
        ui.allocate_rect(avail, Sense::hover());
        // Retuning changes incoming rows. An in-band pan moves the crop.
        let (data, dc_shift) = self.picture();
        let radio = self.can_retune();
        // The filter can be asymmetric and Tune beside can reverse by
        // 60 kHz. Store each row relative to its own usable centre. Only
        // a deliberate pan inside the capture moves the history texture.
        let bias = self.view_band(band).center - band.center;
        let shift = bias / data.rate;
        if radio {
            self.waterfall.follow_live(data.center + bias, data.rate);
            if self.s.zoom > 1.0 {
                // The visible axis already includes our hardware hop and
                // the opposite digital movement. Use the same axis for
                // history, even before the new samples have arrived.
                self.waterfall.set_live_pan(band.rate);
            } else {
                self.waterfall.set_live_view(self.view_pan);
            }
        } else {
            self.waterfall.follow(data.center, data.rate);
        }
        let (look, fps) = (self.s.waterfall, super::SPECTRUM_FPS);
        self.waterfall.set_clock(ui.input(|i| i.time), rows_per_sec(look.row_rate, fps));
        self.waterfall.set_row_rate(frames_per_row(look.row_rate, fps), look.combine);
        self.waterfall.set_inner(((out.inner.0 - shift).max(0.0), (out.inner.1 - shift).min(1.0)));
        // Pointer frames can outnumber FFTs. Avoid copying and masking
        // the whole capture and detail again for each mouse event.
        if self.waterfall.needs_row(snap.spectrum_seq) {
            let mut spectrum = no_signal_blank(&snap.spectrum, (0.0, 1.0), data.rate, dc_shift);
            if shift != 0.0 {
                center_row(spectrum.to_mut(), shift);
            }
            self.spectrum.match_preview_floor(&mut spectrum);
            let detail_db = snap.detail.as_deref().map(|d| no_signal_blank(&d.spectrum, d.span, data.rate, d.at.dc_shift));
            let detail = snap.detail.as_deref().zip(detail_db.as_deref()).map(|(d, db)| {
                let moved = detail_moved(d, data);
                let fresh = d.seq == snap.spectrum_seq && moved == 0.0;
                let span = (d.span.0 - shift, d.span.1 - shift);
                DetailRow { db, span, fft: d.fft_size, fresh, moved: if radio { 0.0 } else { moved } }
            });
            self.waterfall.feed_smoothed(&spectrum, snap.spectrum_seq, detail, look.smooth_s, fps);
        }
        let part = |f: Hz| if data.rate > 0.0 { (f - data.lo() - bias) / data.rate } else { 0.0 };
        let view = (part(axis.view.lo()), part(axis.view.hi()));
        self.waterfall.paint(ui, rect, view, self.s.colormap, out.wf_levels);

        let id = ui.interact(rect, ui.make_persistent_id("waterfall"), Sense::click_and_drag()).id;
        #[cfg(test)]
        {
            self.geom.waterfall = Some(rect);
            self.geom.hint = None;
        }

        // the channel and the radio's centre on the waterfall
        let painter = ui.painter_at(rect);
        let (lo, hi) = self.channel_band();
        let channel = band.center + self.s.offset;
        let marker = Color32::from_rgba_unmultiplied(255, 255, 255, 90);
        for f in [channel + lo, channel + hi] {
            let x = axis.x(f);
            painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(1.0, marker));
        }
        self.edge_marks(ui, (id, rect), band, axis, false);
        paint_center_arrow(&painter, rect, axis.x(band.center));
        let handle = self.marker_handle(&painter, rect, axis.x(channel));
        #[cfg(test)]
        {
            self.geom.handle = handle;
        }
        self.edge_hint(&painter, rect, axis.x(channel));
        paint_scales(&painter, rect, self.s.colormap, out.wf_levels, rows_per_sec(look.row_rate, fps), &self.waterfall, handle);
        if !snap.running || snap.starting || snap.failed {
            let msg = match self.rx_state() {
                RxState::Starting => "Starting…",
                RxState::Error if snap.running => "Error. The radio is tried again…",
                RxState::Error => "Error. Press Start to try again.",
                RxState::EndOfFile => "End of file. Press Start to play it again.",
                _ => "Stopped. Press Start.",
            };
            super::no_signal::plate(ui, &painter, rect.center(), msg);
        }
        id
    }
}

/// Pan immediately through spare samples, then wait at the last fully
/// drawable position. The requested centre can be many retunes ahead.
/// A full-width view has no spare bins, so keep the last axis with its FFT.
fn covered_view(requested: Band, pic: Band, shift: Hz, usable: Option<(Hz, Hz)>) -> Band {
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
fn center_row(db: &mut [f32], shift: f64) {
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
fn finer_part(vis: Band, data: Band) -> Option<(f64, f64)> {
    let w = vis.rate / data.rate;
    // also false for a rate that is not known
    if !(w > 0.0 && w < 0.999) {
        return None;
    }
    let lo = ((vis.lo() - data.lo()) / data.rate).clamp(0.0, 1.0 - w);
    Some((lo, lo + w))
}

#[cfg(test)]
#[derive(Clone, Copy)]
pub(super) struct TestAxis(Axis);

#[cfg(test)]
pub(super) fn test_axis(view: Band, x: (f32, f32)) -> TestAxis {
    TestAxis(Axis { view, x0: x.0, x1: x.1 })
}

#[cfg(test)]
impl RustyAirSdrApp {
    pub(super) fn identify_region_for_test(&self, axis: TestAxis, freq: Hz) -> (Hz, Hz) {
        self.identify_region(self.picture().0, axis.0, freq)
    }
}

/// The width of `text` in the weak body font.
pub(super) fn text_width(ui: &Ui, text: &str) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font, egui::Color32::WHITE).size().x)
}
