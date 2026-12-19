// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Scan, Identify and Pick, and the Spectrum button of the plot, as in the
//! C++ app's scan and identify bar. Scan: every signal of the capture once.
//! Identify: the selected (tuned) signal. Pick: while it is on, a click on a
//! signal asks the Signal identifier what it is (the click does not tune).
//! Spectrum: the settings of the picture.

use super::RustyAirSdrApp;
use super::central::Axis;
use crate::colormap::ColorMap;
use crate::panels::IdentifyAsk;
use crate::settings::FFT_SIZES;
use crate::widgets::spectrum::Band;
use egui::Ui;

/// Why Scan and Identify are off.
const STOPPED: &str = "Start the receiver first: Scan and Identify look at the samples that come in.";
/// The colour of the sweep's note.
pub(super) const SWEEP_COLOUR: egui::Color32 = egui::Color32::from_rgb(230, 170, 60);
/// The colour of the signal selected in the identifier's results.
const ID_MARK: egui::Color32 = egui::Color32::from_rgb(90, 200, 255);

impl RustyAirSdrApp {
    /// The second row of the spectrum's header (desktop): Labels, Scan,
    /// Identify, Pick, the Spectrum button, Whole span, Follow calls and
    /// Panorama, wrapped when the spectrum is narrow.
    pub(super) fn spectrum_tool_row(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.toggle_value(&mut self.s.show_labels, "Labels").on_hover_text("The channel label on the spectrum");
            ui.separator();
            self.scan_identify_buttons(ui);
            ui.separator();
            self.spectrum_settings_button(ui, "Spectrum");
            self.whole_span_buttons(ui);
            if ui
                .add_enabled(self.s.zoom > 1.0, egui::Button::new("Panorama"))
                .on_hover_text("Show the whole band (zoom 1)")
                .on_disabled_hover_text("The whole band is shown. Ctrl + wheel zooms.")
                .clicked()
            {
                self.s.zoom = 1.0;
            }
        });
    }

    /// Scan and Identify beside the spectrum, as the C++ app's scan and
    /// identify bar: Scan lists every signal of the capture once, Identify
    /// names the selected one (the channel the receiver is tuned to). Both
    /// look at the samples that come in, so they wait for the receiver.
    /// Pick: while it is on, a click on a signal identifies it. Each button
    /// on its own (no child scope), so the phone's wrapped header wraps them.
    pub(super) fn scan_identify_buttons(&mut self, ui: &mut Ui) {
        let run = self.snap.running;
        let scan = ui
            .add_enabled(run, egui::Button::new("Scan"))
            .on_hover_text("Scan the visible signals once: every signal of the capture is found and named, with how sure. The Signal identifier lists them.")
            .on_disabled_hover_text(STOPPED);
        if scan.clicked() {
            self.ask_identify(IdentifyAsk::Scan);
        }
        let one = ui
            .add_enabled(run, egui::Button::new("Identify"))
            .on_hover_text("Identify the selected signal: the channel the receiver is tuned to. Pick, or the right-click menu, names another one.")
            .on_disabled_hover_text(STOPPED);
        if one.clicked() {
            self.ask_identify(IdentifyAsk::Tuned);
        }
        let text = if self.identify_tool { "Pick: on" } else { "Pick" };
        let pick = ui
            .add(egui::Button::selectable(self.identify_tool, text))
            .on_hover_text("Pick a signal to identify: turn it on, then click a signal (the click does not tune). Esc leaves it.");
        if pick.clicked() {
            self.identify_tool = !self.identify_tool;
        }
        if self.identify_tool && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.identify_tool = false;
        }
    }

    /// Running, stopped, or the sweep that retunes the radio and where it
    /// goes back to, beside the frequencies of the header: the header's
    /// frequencies move with each step of a sweep.
    pub(super) fn run_state_label(&self, ui: &mut Ui) {
        match self.extras.sweep {
            Some(sw) => {
                ui.colored_label(SWEEP_COLOUR, format!("sweeping, back to {:.4} MHz at Stop", (sw.back_center + sw.back_offset) / 1e6))
                    .on_hover_text(format!("The Sweep range of the Scan page retunes the radio step by step (now {:.4} MHz). Stop it on the Scan page.", sw.now_hz / 1e6));
            }
            None => {
                ui.weak(if self.snap.running { "running" } else { "stopped" });
            }
        }
    }

    /// Ask the identifier panel for `ask` and show it.
    pub(super) fn ask_identify(&mut self, ask: IdentifyAsk) {
        self.identify = Some(ask);
        self.open_panel(super::plot_mouse::IDENTIFY_PANEL);
    }

    /// What is drawn over the spectrum: the SimTX stations and the signal
    /// selected in the identifier's results.
    pub(super) fn plot_overlays(&self, painter: &egui::Painter, rect: egui::Rect, axis: Axis) {
        self.simtx_marks(painter, rect, axis);
        let Some((lo, hi)) = self.extras.id_mark else { return };
        if hi < axis.view.lo() || lo > axis.view.hi() {
            return;
        }
        let (x0, x1) = (axis.x(lo).max(rect.left()), axis.x(hi).min(rect.right()));
        // at least a few pixels: a narrow signal on a wide view
        let (x0, x1) = if x1 - x0 < 4.0 { ((x0 + x1) / 2.0 - 2.0, (x0 + x1) / 2.0 + 2.0) } else { (x0, x1) };
        let r = egui::Rect::from_x_y_ranges(x0..=x1, rect.y_range());
        painter.rect_filled(r, 0.0, ID_MARK.gamma_multiply(0.18));
        painter.rect_stroke(r, 0.0, egui::Stroke::new(1.5, ID_MARK), egui::StrokeKind::Inside);
    }

    /// The button of the settings of the picture, with its pop-up. The
    /// phone layout names it otherwise: its Spectrum tab is "Spectrum".
    pub(super) fn spectrum_settings_button(&mut self, ui: &mut Ui, label: &str) {
        let button = ui.button(label).on_hover_text("The settings of the spectrum and the waterfall");
        egui::Popup::from_toggle_button_response(&button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_min_width(190.0);
            ui.checkbox(&mut self.s.peak_hold, "Peak hold").on_hover_text("Keep the highest level of each frequency as a second line");
            if ui.add_enabled(self.s.peak_hold, egui::Button::new("Reset peak hold")).clicked() {
                self.spectrum.reset_peak();
            }
            ui.checkbox(&mut self.s.auto_range, "Automatic levels").on_hover_text("The levels follow the noise floor (also the auto button under the Min slider)");
            ui.checkbox(&mut self.s.show_labels, "Labels");
            ui.checkbox(&mut self.s.faint_marks, "Mark faint signals").on_hover_text(crate::widgets::faint_marks::SWITCH_HELP);
            ui.separator();
            crate::widgets::spectrum_avg::controls(ui, &mut self.s.spec_avg_s);
            self.s.waterfall.controls(ui, self.s.auto_range);
            ui.separator();
            // Lists in the pop-up, not combo boxes: egui keeps one pop-up
            // open, so a combo box here closed this pop-up.
            ui.set_max_width(260.0);
            ui.label("FFT size").on_hover_text("More bins: a finer picture and more processor time");
            ui.horizontal_wrapped(|ui| {
                let p = &mut self.s.prefs;
                if ui.selectable_label(p.fft_auto, "Automatic").on_hover_text("The engine selects the size from the sample rate").clicked() {
                    p.fft_auto = true;
                }
                for n in FFT_SIZES {
                    if ui.selectable_label(!p.fft_auto && self.s.fft_size == n, n.to_string()).clicked() {
                        (self.s.fft_size, p.fft_auto) = (n, false);
                    }
                }
            });
            ui.label("Colours");
            ui.horizontal_wrapped(|ui| {
                for m in ColorMap::ALL {
                    ui.selectable_value(&mut self.s.colormap, m, m.name());
                }
            });
        });
    }

    /// A click on the plot while the Identify tool is on: identify the
    /// signal there. True when the tool took the click.
    pub(super) fn identify_click(&mut self, band: Band, axis: Axis, x: f32) -> bool {
        if !self.identify_tool {
            return false;
        }
        let (lo, hi) = self.identify_region(band, axis, axis.freq(x));
        self.ask_identify(IdentifyAsk::Region(lo, hi));
        true
    }
}
