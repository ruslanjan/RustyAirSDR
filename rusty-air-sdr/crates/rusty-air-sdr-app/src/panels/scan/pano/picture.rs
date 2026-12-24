// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The picture row of the Panorama tab: Export as (spectrum CSV, waterfall
//! PNG), the palette, the band plan, the trace, the waterfall levels, and
//! the View / Steps readouts.

use super::{PanoPanel, Trace};
use crate::colormap::ColorMap;
use crate::panels::PanelCtx;
use crate::widgets::phone_bar::TOUCH_H;
use egui::{RichText, Ui, vec2};
use rusty_air_sdr_scan::fastscan::NO_DB;

impl PanoPanel {
    /// Export as, the palette, the band plan, the trace, the waterfall
    /// levels, and the View / Steps readouts.
    pub(super) fn picture_row(&mut self, ui: &mut Ui, _cx: &mut PanelCtx<'_>, phone: bool) {
        let h = if phone { TOUCH_H } else { 0.0 };
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(self.snap.traces.is_some(), |ui| {
                ui.menu_button("Export as…", |ui| {
                    if ui.add(egui::Button::new("Spectrum as CSV…").min_size(vec2(0.0, h))).clicked() {
                        ui.close();
                        self.save_csv();
                    }
                    if ui.add(egui::Button::new("Waterfall as PNG…").min_size(vec2(0.0, h))).clicked() {
                        ui.close();
                        self.save_png();
                    }
                })
                .response
                .on_hover_text("The spectrum of the range (MHz, live, average and peak dBFS) or a picture of the waterfall")
                .on_disabled_hover_text("Start the panorama first");
            });
            let plans = self.plans();
            let s = &mut self.saved;
            crate::widgets::phone_bar::keep_together(ui, 190.0);
            let name = ui.label("Palette");
            egui::ComboBox::from_id_salt("pano-colors")
                .selected_text(s.colors.name())
                .show_ui(ui, |ui| {
                    for m in ColorMap::ALL {
                        ui.selectable_value(&mut s.colors, m, m.name());
                    }
                })
                .response
                .labelled_by(name.id);
            let shown = plans.iter().find(|p| p.id == s.bandplan).map_or("(No band plan)".to_owned(), |p| p.name.clone());
            crate::widgets::phone_bar::keep_together(ui, 250.0);
            let name = ui.label("Band plan");
            egui::ComboBox::from_id_salt("pano-bandplan")
                .selected_text(shown)
                .width(if phone { 150.0 } else { 180.0 })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut s.bandplan, String::new(), "(No band plan)");
                    for p in plans.iter() {
                        ui.selectable_value(&mut s.bandplan, p.id.clone(), &p.name);
                    }
                })
                .response
                .on_hover_text("The bands of a plan over the spectrum (Data > Band plans has them, and your own)")
                .labelled_by(name.id);
            crate::widgets::phone_bar::keep_together(ui, 170.0);
            let name = ui.label("Show");
            egui::ComboBox::from_id_salt("pano-trace")
                .selected_text(s.trace.name())
                .show_ui(ui, |ui| {
                    for t in Trace::ALL {
                        ui.selectable_value(&mut s.trace, t, t.name());
                    }
                })
                .response
                .labelled_by(name.id);
            ui.menu_button("Levels…", |ui| {
                ui.spacing_mut().slider_width = 160.0;
                ui.add(egui::Slider::new(&mut s.below_db, -20.0..=30.0).text("noise brightness dB"))
                    .on_hover_text("Where black sits, in dB under the noise floor of each line: more shows the noise (and weak signals) brighter, less hides it.");
                ui.add(egui::Slider::new(&mut s.span_db, 10.0..=100.0).text("contrast dB"))
                    .on_hover_text("The dB from the darkest to the brightest colour");
                ui.add(
                    egui::Slider::new(&mut s.line_s, 0.0..=5.0)
                        .logarithmic(true)
                        .smallest_positive(0.05)
                        .text("s per line")
                        .custom_formatter(|v, _| if v <= 0.0 { "auto".into() } else { format!("{v:.2}") }),
                )
                .on_hover_text("Time between two waterfall lines. Auto: a quarter of a pass (0.1 to 5 s). A line never repeats a pass with nothing new.");
            })
            .response
            .on_hover_text("Waterfall brightness, contrast and line time");
            if !phone {
                ui.separator();
                self.readouts_ui(ui);
            }
        });
        if phone {
            // a row of their own: a readout never breaks in the middle
            ui.horizontal_wrapped(|ui| self.readouts_ui(ui));
        }
    }

    fn readouts_ui(&self, ui: &mut Ui) {
        let (bw, steps) = self.readouts();
        ui.label(RichText::new(format!("View {bw}")).monospace()).on_hover_text("The width of the spectrum on the screen");
        ui.label(RichText::new(format!("Steps {steps}")).monospace()).on_hover_text("Steps measured since the start");
    }

    /// The readouts: the width on the screen and the steps measured (the marker has its own row).
    pub(super) fn readouts(&self) -> (String, u64) {
        let width = match (self.view, self.snap.traces.as_ref()) {
            (Some((a, b)), _) => Some(b - a),
            (None, Some(t)) if t.bins() > 1 => {
                let (a, b) = super::draw::full_range(t);
                Some(b - a)
            }
            _ => None,
        };
        let bw = width.map_or_else(|| "--".to_owned(), |w| format!("{w:.5} MHz"));
        (bw, self.snap.stats.steps)
    }

    fn save_csv(&mut self) {
        let Some(t) = self.snap.traces.clone() else {
            self.msg = "Nothing to save yet: start the panorama first.".into();
            return;
        };
        let Some(p) = crate::filedlg::FileDialog::new()
            .set_title("Save the panorama")
            .set_file_name("panorama.csv")
            .add_filter("CSV", &["csv"])
            .save_file()
        else {
            return;
        };
        let db = |v: f32| if v <= NO_DB { String::new() } else { format!("{v:.1}") };
        let mut csv = String::from("freq_mhz,live_dbfs,average_dbfs,peak_dbfs\n");
        for i in (0..t.bins()).filter(|&i| !t.mask.get(i).copied().unwrap_or(false)) {
            csv.push_str(&format!("{:.6},{},{},{}\n", t.freq_of(i) / 1e6, db(t.cur[i]), db(t.avg[i]), db(t.max[i])));
        }
        self.msg = match crate::filedlg::written(&p, std::fs::write(&p, csv)) {
            Ok(()) => format!("Saved {}", p.display()),
            Err(e) => format!("Cannot write {}: {e}", p.display()),
        };
    }

    fn save_png(&mut self) {
        let Some(img) = self.waterfall_image() else {
            self.msg = "No waterfall yet: let the panorama run a few passes first.".into();
            return;
        };
        let Some(p) = crate::filedlg::FileDialog::new()
            .set_title("Save the panorama waterfall")
            .set_file_name("panorama.png")
            .add_filter("PNG", &["png"])
            .save_file()
        else {
            return;
        };
        self.msg = match crate::filedlg::written(&p, crate::shot::save_png(&p, &img)) {
            Ok(()) => format!("Saved {} ({} x {}, newest line on top)", p.display(), img.width(), img.height()),
            Err(e) => format!("Cannot write {e}"),
        };
    }
}
