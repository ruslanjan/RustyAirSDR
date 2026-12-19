// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The vertical sliders beside the spectrum and the waterfall: zoom, the
//! Max and Min levels, and the noise floor of the automatic levels.

use super::super::RustyAirSdrApp;
use super::super::plot_mouse::read_wheel;
use super::POINTS_PER_STEP;
use crate::settings::MAX_ZOOM;
use egui::{Response, Ui};

/// Zoom of one wheel notch on the Zoom slider.
const ZOOM_PER_NOTCH: f32 = 1.25;
/// Level change of one wheel notch on the Max and Min sliders, dB.
const DB_PER_NOTCH: f32 = 2.0;

/// Wheel notches on a slider under the pointer (the C++ app does the same).
fn slider_wheel(ui: &Ui, resp: &Response) -> f32 {
    if !resp.contains_pointer() {
        return 0.0;
    }
    let w = read_wheel(ui);
    w.lines + w.points / POINTS_PER_STEP
}

impl RustyAirSdrApp {
    /// The vertical sliders beside the spectrum: zoom, max and min dB, and
    /// the noise floor (with automatic levels).
    pub(super) fn level_sliders(&mut self, ui: &mut Ui, height: f32) {
        // the labels and the "auto" button are higher with the large controls of the phone layout
        let row = if self.mobile.on { 36.0 } else { 22.0 };
        let h = ((height - 5.0 * row) / 4.0).max(40.0);
        ui.spacing_mut().slider_width = h;
        ui.vertical_centered(|ui| {
            ui.weak("Zoom");
            // no spectrum yet (stopped): nothing to zoom into
            let max = self.max_zoom();
            let rz = ui
                .add_enabled(max > 1.0, egui::Slider::new(&mut self.s.zoom, 1.0..=MAX_ZOOM).vertical().logarithmic(true).show_value(false));
            let rz = rz.on_disabled_hover_text("Start the receiver to zoom");
            let notches = slider_wheel(ui, &rz);
            if notches != 0.0 {
                self.s.zoom = (self.s.zoom * ZOOM_PER_NOTCH.powf(notches)).clamp(1.0, MAX_ZOOM);
            }
            rz.on_hover_text(format!("Zoom x{:.1}. Ctrl + wheel on the spectrum zooms around the pointer.", self.s.zoom));
            // with automatic levels the sliders start from the levels on the screen
            let shown = self.spectrum.shown_range().unwrap_or((self.s.spec_min_db, self.s.spec_max_db));
            let (mut lo, mut hi) = if self.s.auto_range { shown } else { (self.s.spec_min_db, self.s.spec_max_db) };
            ui.weak("Max");
            let r1 = ui
                .add(egui::Slider::new(&mut hi, -150.0..=20.0).vertical().show_value(false))
                .on_hover_text(format!("Top of the spectrum: {hi:.0} dB"));
            ui.weak("Min");
            let r2 = ui
                .add(egui::Slider::new(&mut lo, -200.0..=0.0).vertical().show_value(false))
                .on_hover_text(format!("Bottom of the spectrum: {lo:.0} dB"));
            #[cfg(test)]
            {
                self.geom.max_slider = Some(r1.rect);
            }
            let (w1, w2) = (slider_wheel(ui, &r1), slider_wheel(ui, &r2));
            hi = (hi + w1 * DB_PER_NOTCH).clamp(-150.0, 20.0);
            lo = (lo + w2 * DB_PER_NOTCH).clamp(-200.0, 0.0);
            if r1.changed() || r2.changed() || w1 != 0.0 || w2 != 0.0 {
                // a level slider turns the automatic levels off; the waterfall follows.
                // The slider that moves pushes the other one, so 5 dB always stay between them.
                if r1.changed() || w1 != 0.0 {
                    lo = lo.min(hi - 5.0);
                } else {
                    hi = hi.max(lo + 5.0);
                }
                self.s.auto_range = false;
                self.s.spec_max_db = hi;
                self.s.spec_min_db = lo;
                let pad = ((hi - lo) / 9.0).min(10.0);
                self.s.wf_max_db = hi - pad;
                self.s.wf_min_db = lo + pad;
            }
            if ui.selectable_label(self.s.auto_range, "auto").on_hover_text("The levels follow the noise floor").clicked() {
                self.s.auto_range = !self.s.auto_range;
            }
            self.floor_slider(ui);
        });
    }

    /// The "Floor" slider: the noise floor of the automatic levels, lifted
    /// (up) or pushed down out of sight, in the spectrum and the waterfall.
    fn floor_slider(&mut self, ui: &mut Ui) {
        use crate::widgets::waterfall_look::{BELOW_DB, DEFAULT_BELOW_DB, FLOOR_HELP};
        let auto = self.s.auto_range;
        ui.add_enabled_ui(auto, |ui| ui.weak("Floor"));
        let mut lift = self.s.waterfall.floor_lift();
        let (lo, hi) = (BELOW_DB.0 - DEFAULT_BELOW_DB, BELOW_DB.1 - DEFAULT_BELOW_DB);
        let r = ui.add_enabled(auto, egui::Slider::new(&mut lift, lo..=hi).vertical().show_value(false).step_by(0.5));
        #[cfg(test)]
        {
            self.geom.floor_slider = Some(r.rect);
        }
        let notches = if auto { slider_wheel(ui, &r) } else { 0.0 };
        if r.changed() || notches != 0.0 {
            lift = (lift + notches).clamp(lo, hi);
            self.s.waterfall.below_db = lift + DEFAULT_BELOW_DB;
        }
        let r = r
            .on_hover_text(format!("Noise floor {lift:+.1} dB (double-click: 0). {FLOOR_HELP}"))
            .on_disabled_hover_text("The noise floor works with automatic levels: turn on auto, or set Min by hand");
        if r.double_clicked() {
            self.s.waterfall.below_db = DEFAULT_BELOW_DB;
        }
    }
}
