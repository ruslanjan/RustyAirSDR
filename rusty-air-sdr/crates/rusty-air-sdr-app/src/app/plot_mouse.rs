// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The mouse on the spectrum and the waterfall (see `central` for the list
//! of what it does): tune, zoom, pan and the menu.

pub(super) mod edges;

use super::RustyAirSdrApp;
use super::central::{Axis, POINTS_PER_STEP};
use super::no_signal::signal_part;
use crate::format::format_freq;
use crate::widgets::spectrum::Band;
use crate::widgets::spectrum_trace::detail_span;
use crate::widgets::view::{FreqView, wheel_steps};
use egui::{CursorIcon, PointerButton, Response, Ui};
use rusty_air_sdr_core::Hz;

/// The id of the panel that identifies signals (`panels::wide`).
pub(super) const IDENTIFY_PANEL: &str = "wide_identify";
/// The id of the panel that identifies and decodes all the signals of the span (`panels::wide`).
const SEARCH_PANEL: &str = "wide_search";
/// Ctrl + wheel zooms this much faster than egui's own zoom.
const ZOOM_GAIN: f32 = 2.0;
/// Share of the view that Shift + wheel moves per notch.
const PAN_PER_NOTCH: f64 = 0.1;

/// What the wheel asks for this frame.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct Wheel {
    /// Notches of a wheel with steps (positive = up or right).
    pub lines: f32,
    /// Movement of a touch pad, in points.
    pub points: f32,
    /// Zoom factor of Ctrl + wheel or a pinch (1 = none).
    pub zoom: f32,
    pub shift: bool,
}

pub(super) fn read_wheel(ui: &Ui) -> Wheel {
    ui.input(|i| {
        let mut w = Wheel { zoom: i.zoom_delta(), shift: i.modifiers.shift, ..Wheel::default() };
        let ctrl = i.modifiers.command || i.modifiers.ctrl;
        for e in &i.events {
            if let egui::Event::MouseWheel { unit, delta, .. } = e {
                // Shift turns the wheel sideways on some systems
                let d = if delta.y != 0.0 { delta.y } else { delta.x };
                match unit {
                    egui::MouseWheelUnit::Point => w.points += d,
                    egui::MouseWheelUnit::Line => w.lines += d,
                    egui::MouseWheelUnit::Page => w.lines += d * 10.0,
                }
            }
        }
        if ctrl {
            // egui turns Ctrl + wheel into a smooth zoom; it is slow for a spectrum
            w.zoom = w.zoom.powf(ZOOM_GAIN);
            w.lines = 0.0;
            w.points = 0.0;
        }
        w
    })
}

impl RustyAirSdrApp {
    /// The mouse on the spectrum or the waterfall: tune, zoom and pan.
    pub(super) fn plot_mouse(&mut self, ui: &Ui, resp: &Response, band: Band, axis: Axis, max_zoom: f32, waterfall: bool) {
        let k = axis.hz_per_px();
        if k <= 0.0 {
            return;
        }
        // fingers on a touch screen have their own rules (`plot_touch`)
        if self.plot_touch(ui, resp, band, axis, max_zoom) {
            return;
        }
        if self.edge_mouse(ui, resp, band, axis) {
            return;
        }
        // A click recalls the RF in the row under the pointer. A drag
        // always uses the live scale, even if it crosses older rows.
        let row = |p: egui::Pos2| {
            if waterfall { self.waterfall.row_offset((p.y - resp.rect.top()) / resp.rect.height()) } else { 0.0 }
        };
        let shift = resp.interact_pointer_pos().map_or(0.0, row);
        if waterfall && resp.hovered() && !resp.dragged()
            && let Some(p) = resp.hover_pos() && row(p).abs() > 0.5
        {
            let freq = axis.freq(p.x) + row(p);
            resp.clone().on_hover_text(format!("Earlier tuning · {}\nClick to tune to this signal.", format_freq(freq)));
        }
        if self.identify_tool {
            // the Identify tool takes the click: it does not tune
            if resp.clicked_by(PointerButton::Primary)
                && let Some(p) = resp.interact_pointer_pos()
            {
                self.identify_click(self.picture().0, axis, axis.freq(p.x) + shift);
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::Help);
            }
        } else if (if self.s.prefs.double_click_tunes { resp.double_clicked_by(PointerButton::Primary) } else { resp.clicked_by(PointerButton::Primary) }
            || resp.dragged_by(PointerButton::Primary))
            && let Some(p) = resp.interact_pointer_pos()
        {
            if !resp.dragged() && shift.abs() > 0.5 {
                self.tune_to(axis.freq(p.x) + shift, true);
                self.followed_offset = None;
            } else {
                self.listen_on_axis(axis.freq(p.x), band);
            }
        }
        if resp.secondary_clicked()
            && let Some(p) = resp.interact_pointer_pos()
        {
            self.menu_freq = Some(axis.freq(p.x) + shift);
        }
        resp.context_menu(|ui| self.plot_menu(ui, band, axis));
        let mut view = FreqView { zoom: self.s.zoom, pan: self.view_pan };
        if resp.dragged_by(PointerButton::Secondary) || resp.dragged_by(PointerButton::Middle) {
            view = self.pan_drag(band, resp.drag_delta().x, k, max_zoom);
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        if resp.contains_pointer() {
            let w = read_wheel(ui);
            let at = ui.input(|i| i.pointer.hover_pos()).map_or(axis.view.center, |p| axis.freq(p.x));
            if w.zoom != 1.0 {
                view = view.zoom_at(self.view_band(band), w.zoom, at, max_zoom);
            } else if w.shift {
                let steps = wheel_steps(&mut self.wheel_acc, w.lines, w.points, POINTS_PER_STEP);
                let by = -f64::from(steps) * PAN_PER_NOTCH * axis.view.rate;
                view = if self.crop_edges() {
                    self.pan_by(view, band, by, k, max_zoom, 0.0)
                } else {
                    view.panned(band, by, max_zoom)
                };
            } else {
                let steps = wheel_steps(&mut self.wheel_acc, w.lines, w.points, POINTS_PER_STEP);
                if self.s.prefs.wheel_zooms {
                    // Settings > Spectrum and waterfall: the wheel zooms
                    view = view.zoom_at(self.view_band(band), 1.25f32.powi(steps), at, max_zoom);
                } else {
                    self.tune_steps(steps);
                }
            }
        }
        self.set_view(view);
    }

    /// A large drag can leave the painted axis behind the requested
    /// centre. Clicks must still tune the indicated frequency.
    fn listen_on_axis(&mut self, freq: Hz, band: Band) {
        if self.can_retune() && !self.in_display(freq - band.center) {
            self.tune_to(freq, true);
        } else {
            self.set_offset(freq - band.center);
            self.followed_offset = Some(self.s.offset);
        }
    }

    /// The right-click menu of the spectrum and the waterfall.
    pub(super) fn plot_menu(&mut self, ui: &mut Ui, band: Band, axis: Axis) {
        let Some(freq) = self.menu_freq else {
            ui.close();
            return;
        };
        ui.weak(format_freq(freq));
        let data = self.picture().0;
        if ui.add_enabled((data.lo()..=data.hi()).contains(&freq), egui::Button::new("Identify signal"))
            .on_disabled_hover_text("Tune here first to receive fresh samples.")
            .on_hover_text("Find out what the signal at this frequency is (the Signal identifier window)").clicked() {
            let (lo, hi) = self.identify_rf(self.picture().0, axis, freq);
            self.ask_identify(crate::panels::IdentifyAsk::Region(lo, hi));
            ui.close();
        }
        if ui.button("Identify all signals").on_hover_text("Scan once and try matching decoders on up to 12 strong signals.").clicked() {
            self.ask_identify(crate::panels::IdentifyAsk::Scan);
            ui.close();
        }
        if ui
            .button("Monitor all signals continuously")
            .on_hover_text("Keep finding the carriers of the span, identify each one and decode it, until you stop it (the Wide search window)")
            .clicked()
        {
            self.start_identify_all();
            self.open_panel(SEARCH_PANEL);
            ui.close();
        }
        if ui.button("Listen here").clicked() {
            self.listen_on_axis(freq, band);
            ui.close();
        }
        if ui.add_enabled(self.can_retune(), egui::Button::new("Centre the radio here")).clicked() {
            // the channel stays on the same frequency when it is still in the band
            let keep = band.center + self.s.offset - freq;
            self.s.center = freq.max(0.0).round();
            self.s.offset = if self.in_display(keep) { keep } else { 0.0 };
            ui.close();
        }
        let full = if self.crop_edges() { "Show the middle 80%" } else { "Show the whole band" };
        if ui.add_enabled(self.s.zoom > 1.0, egui::Button::new(full)).clicked() {
            self.s.zoom = 1.0;
            ui.close();
        }
    }

    /// [`Self::identify_region`] as radio frequencies (what the identifier
    /// takes: the radio may move before its samples come).
    pub(super) fn identify_rf(&self, band: Band, axis: Axis, freq: Hz) -> (Hz, Hz) {
        let (lo, hi) = self.identify_region(band, axis, freq);
        (band.center + lo, band.center + hi)
    }

    /// The region to identify for a right-click at `freq` (Hz from the
    /// centre): what the user sees there, finest first. A faint mark under
    /// the pointer (when the marks are shown), else the signal in the fine
    /// trace of a zoomed view, else the signal in the spectrum, else a
    /// small part of the view around it.
    pub(super) fn identify_region(&self, band: Band, axis: Axis, freq: Hz) -> (Hz, Hz) {
        let snap = &self.snap;
        let faint = if self.s.faint_marks { snap.faint.as_deref().map(|f| f.signals.as_slice()) } else { None };
        let detail = snap.detail.as_deref().map(|d| crate::widgets::region::Fine { db: &d.spectrum, span: detail_span(d, band), fft: d.fft_size });
        let shown = crate::widgets::region::Shown {
            hz_per_px: axis.hz_per_px(),
            rate: axis.view.rate,
            valid: signal_part(band.rate, self.picture().1),
            usable: super::no_signal::usable_part(band.rate, snap.usable),
        };
        crate::widgets::region::click_region(&snap.spectrum, detail, faint.unwrap_or(&[]), band, shown, freq)
    }
}
