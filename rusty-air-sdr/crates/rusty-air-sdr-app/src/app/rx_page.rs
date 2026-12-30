// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The page of the RX tab.

use super::RustyAirSdrApp;
use crate::tour::{self, Anchor};
use crate::widgets::toolbar::{ToolbarOut, ToolbarState, toolbar};
use egui::{Panel, Ui};

/// The width the spectrum keeps between the panels, points, and the narrowest panel.
const SPECTRUM_MIN: f32 = 420.0;
const PANEL_MIN: f32 = 260.0;

/// What is known of the width of a side panel: the one that the user gave it, and the one it was drawn with.
type SideWidth = (f32, f32);

/// The widths that the side panel `name` may have in this frame. egui keeps only the last width, so a panel that gave
/// way in a narrow window would stay narrow: with room again it gets the width back that the user gave it.
fn side_range(ui: &Ui, name: &'static str, default: f32, min: f32, max: f32) -> std::ops::RangeInclusive<f32> {
    let (wanted, last) = ui.data(|d| d.get_temp::<SideWidth>(egui::Id::unique((name, "width")))).unwrap_or((default, default));
    let back = wanted.min(max);
    if last < back - 0.5 { back..=back } else { min.min(max)..=max }
}

/// Keeps the width that the panel was drawn with. At its widest it gave way (or was dragged there): that is not a width
/// that the user asked for, unless it is more than that.
fn side_drawn(ui: &Ui, name: &'static str, default: f32, width: f32, max: f32) {
    ui.data_mut(|d| {
        let v = d.get_temp_mut_or_insert_with::<SideWidth>(egui::Id::unique((name, "width")), || (default, width));
        if width < max - 0.5 || width > v.0 {
            v.0 = width;
        }
        v.1 = width;
    });
}

impl RustyAirSdrApp {
    /// The RX tab: the top bar, the left panel, the mode's right panel, the
    /// spectrum and the waterfall.
    pub(super) fn rx_page(&mut self, ui: &mut Ui) {
        let st = ToolbarState {
            running: self.runs(),
            engine_ok: self.engine.is_ok(),
            state: self.rx_state(),
            recording: self.recording(),
            adc_peak_db: self.snap.adc_peak_db,
            listen: self.readout_hz(),
            cleanup: &self.snap.cleanup.stats,
            starred: self.starred,
        };
        #[cfg(test)]
        {
            self.geom.dial = st.listen;
        }
        let s = &mut self.s;
        let text = &mut self.toolbar_text;
        let tb = Panel::top("toolbar").show(ui, |ui| toolbar(ui, s, &st, text)).inner;
        self.toolbar_actions(tb);

        Panel::bottom("status-bar").show(ui, |ui| self.status_bar(ui));
        if self.s.dock.on {
            // View > Docking: the body is a dock space (`docking`)
            let frame = egui::Frame::central_panel(ui.style()).inner_margin(0.0);
            egui::CentralPanel::default().frame(frame).show(ui, |ui| self.dock_space(ui));
            return;
        }
        // a narrow window: the panels give way before the spectrum does
        let open = if self.s.show_left && self.s.show_decodes { 2.0 } else { 1.0 };
        let side_max = ((ui.available_width() - SPECTRUM_MIN) / open).max(PANEL_MIN);
        if self.s.show_left {
            let range = side_range(ui, "left-panel", 330.0, 240.0, side_max);
            let r = Panel::left("left-panel").resizable(true).default_size(330.0).size_range(range).show(ui, |ui| self.left_panel(ui));
            side_drawn(ui, "left-panel", 330.0, r.response.rect.width(), side_max);
        }
        if self.s.show_decodes {
            let range = side_range(ui, "decode-panel", 400.0, PANEL_MIN, side_max);
            let r = Panel::right("decode-panel").resizable(true).default_size(400.0).size_range(range).show(ui, |ui| {
                self.right_panel(ui);
                #[cfg(test)]
                ui.data_mut(|d| d.insert_temp(egui::Id::unique("right-content"), ui.min_rect().width() - ui.max_rect().width()));
            });
            side_drawn(ui, "decode-panel", 400.0, r.response.rect.width(), side_max);
            tour::mark(ui.ctx(), Anchor::Panel, r.response.rect);
        }
        egui::CentralPanel::default().show(ui, |ui| {
            tour::mark(ui.ctx(), Anchor::Spectrum, ui.max_rect());
            if !self.s.show_left && ui.small_button(">>").on_hover_text("Show the left panel").clicked() {
                self.s.show_left = true;
            }
            self.central(ui)
        });
    }

    /// The receiver runs, or its source is being opened: the button is Stop. After a Stop during the opening it is
    /// Start again, although the engine can only stop once the radio is open.
    pub(super) fn runs(&self) -> bool {
        if self.snap.starting { !self.stop_asked } else { self.snap.running }
    }

    /// The state of reception, for every place that shows it.
    pub(super) fn rx_state(&self) -> crate::widgets::rx_state::RxState {
        if self.snap.starting && self.stop_asked {
            return crate::widgets::rx_state::RxState::Stopped;
        }
        crate::widgets::rx_state::RxState::of(&self.snap, self.engine.error().is_some() || (self.source_error.is_some() && !self.snap.running))
    }

    /// Why nothing is received, or what else went wrong: of the engine, or of a source that cannot be opened as it is
    /// filled in.
    pub(super) fn reception_error(&self) -> Option<String> {
        let form = self.source_error.as_ref().filter(|_| !self.snap.running);
        self.engine.error().or(form.map(String::as_str)).map(str::to_owned).or_else(|| self.snap.error.clone())
    }

    /// Does what the top bar asked for.
    pub(super) fn toolbar_actions(&mut self, tb: ToolbarOut) {
        if let Some(shift) = tb.mode_picked {
            self.mode_picked(shift);
        }
        if tb.star {
            self.toggle_star();
        }
        if tb.open_memories {
            self.open_panel("store_memories");
        }
        if tb.open_settings {
            self.settings_window.open = true;
        }
        if let Some(f) = tb.tune {
            let b = self.band();
            if !self.can_retune() && b.rate > 0.0 && (f - b.center).abs() > b.rate / 2.0 {
                let (lo, hi) = ((b.center - b.rate / 2.0) / 1e6, (b.center + b.rate / 2.0) / 1e6);
                let what = if self.s.source.kind == crate::settings::SourceType::File { "file" } else { "test signal" };
                crate::notice::show(&self.egui_ctx, format!("{:.4} MHz is not in this {what}: it holds {lo:.4} to {hi:.4} MHz.", f / 1e6));
            }
            self.tune_to(f, false);
        }
        if tb.start {
            self.start();
        }
        if tb.stop {
            self.stop();
        }
    }
}
