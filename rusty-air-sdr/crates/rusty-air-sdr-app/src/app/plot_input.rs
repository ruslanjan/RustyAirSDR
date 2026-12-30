// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The mouse and the fingers on the plots, before they are drawn. egui knows at the start of a frame what the pointer
//! did to the parts of the last one: a drag that is used at once has its place in the picture of the same frame, and
//! one that is used after the drawing is always a frame late.

use super::RustyAirSdrApp;
use super::central::Axis;
use super::plot_touch::drag_view;
use crate::format::format_freq;
use crate::widgets::spectrum::{Band, SpectrumOut};
use crate::widgets::view::FreqView;
use egui::{CursorIcon, Id, Rect, Sense, Ui, pos2};

/// The parts of the last frame that take the mouse, and the frequencies that they had.
pub(super) struct Drawn {
    pub axis: Axis,
    pub max_zoom: f32,
    pub scale: Option<Id>,
    /// The spectrum and the waterfall.
    pub plots: [Id; 2],
}

impl RustyAirSdrApp {
    /// All drag surfaces use the captured band first. Only the remaining
    /// motion at its edge can request a different radio centre.
    pub(super) fn pan_drag(&mut self, band: Band, dx: f32, k: f64, max_zoom: f32) -> FreqView {
        let view = FreqView { zoom: self.s.zoom, pan: self.view_pan };
        let travel = self.kept.travel(self.s.center, self.s.offset);
        let (v, rest) = drag_view(view, band, -f64::from(dx) * k, max_zoom, travel);
        self.move_radio(rest, k);
        v
    }

    /// What the pointer did since the last frame.
    pub(super) fn plot_input(&mut self, ui: &Ui) {
        self.new_touch(ui.ctx());
        let Some(d) = self.drawn.take() else { return };
        if let Some(r) = d.scale.and_then(|id| ui.ctx().read_response(id))
            && r.dragged()
        {
            let k = d.axis.hz_per_px();
            let view = self.pan_drag(self.display_band(), r.drag_delta().x, k, d.max_zoom);
            self.set_view(view);
        }
        for id in d.plots {
            if let Some(r) = ui.ctx().read_response(id) {
                self.plot_mouse(ui, &r, self.display_band(), d.axis, d.max_zoom, id == d.plots[1]);
            }
        }
    }

    /// The frequency scale under the plot follows the same drag as the plots.
    pub(super) fn freq_scale(&mut self, ui: &mut Ui, out: &SpectrumOut, axis: Axis) -> Option<Id> {
        let plot = out.response.rect;
        let bottom = ui.cursor().top();
        if bottom - plot.bottom() < 4.0 {
            return None;
        }
        let rect = Rect::from_min_max(pos2(axis.x0, plot.bottom()), pos2(axis.x1, bottom));
        let resp = ui.interact(rect, ui.make_persistent_id("spectrum-scale"), Sense::drag());
        #[cfg(test)]
        {
            self.geom.scale = Some(rect);
        }
        if !self.can_retune() && self.s.zoom <= 1.0 {
            resp.on_hover_text("Zoom in to drag the frequency scale.");
            return None;
        }
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        let id = resp.id;
        if self.s.zoom > 1.0 {
            resp.on_hover_text(if self.can_retune() {
                "Drag to pan. Keep dragging past the edge to move the radio's centre frequency."
            } else {
                "Drag to pan across the recording."
            });
        } else {
            resp.on_hover_text(format!("Drag to move the radio's centre frequency ({})", format_freq(self.s.center)));
        }
        Some(id)
    }
}
