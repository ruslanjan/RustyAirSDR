// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Scan, Identify and Pick, and the Spectrum button of the plot, as in the
//! C++ app's scan and identify bar. Scan: every signal of the capture once.
//! Identify: the selected (tuned) signal. Pick: while it is on, a click on a
//! signal asks the Signal identifier what it is (the click does not tune).
//! Spectrum: the settings of the picture.

use super::RustyAirSdrApp;
use super::central::Axis;
use crate::panels::IdentifyAsk;
use crate::widgets::spectrum::Band;
use egui::Ui;

/// Why Scan and Identify are off.
const STOPPED: &str = "Start the receiver first: Identify all and Identify look at the samples that come in.";
/// The colour of the sweep's note.
pub(super) const SWEEP_COLOUR: egui::Color32 = egui::Color32::from_rgb(230, 170, 60);
/// The colour of the signal selected in the identifier's results.
const ID_MARK: egui::Color32 = egui::Color32::from_rgb(90, 200, 255);

impl RustyAirSdrApp {
    /// Set the visible bandwidth independently of the hardware and audio filter.
    /// Keep the station in place as the edges move.
    fn display_bandwidth(&mut self, ui: &mut Ui) {
        let band = self.band();
        let max = self.max_zoom();
        let view = crate::widgets::view::FreqView { zoom: self.s.zoom, pan: self.view_pan };
        let current = view.visible(band);
        let mut khz = current.rate / 1000.0;
        let full = band.rate / 1000.0;
        ui.horizontal(|ui| {
            let label = ui.label("Display bandwidth");
            let fit = egui::Button::new("Fit").min_size(if self.mobile.on { egui::vec2(44.0, 44.0) } else { egui::Vec2::ZERO });
            if ui.add(fit).on_hover_text("Track the radio's usable passband").clicked() {
                self.auto_view = Some(Default::default());
                self.set_view(Default::default());
                self.followed_offset = None;
            }
            label.on_hover_text("Zoom the spectrum and waterfall. The radio sample rate and receiver filter stay unchanged.");
        });
        let slider = egui::Slider::new(&mut khz, (full / f64::from(max))..=full)
            .logarithmic(true).suffix(" kHz").max_decimals(3);
        let response = ui.scope(|ui| {
            if self.mobile.on {
                ui.spacing_mut().interact_size.y = 44.0;
            }
            ui.add_enabled(max > 1.0, slider)
        }).inner;
        if response.changed() && khz > 0.0 {
            let station = band.center + self.s.offset;
            let anchor = if (current.lo()..=current.hi()).contains(&station) { station } else { current.center };
            self.auto_view = None;
            self.set_view(view.zoom_at(band, (current.rate / (khz * 1000.0)) as f32, anchor, max));
        }
    }

    /// The second row of the spectrum's header (desktop): Labels, Identify all,
    /// Identify, Pick, the Spectrum button, Whole span, Follow calls and
    /// Full view, wrapped when the spectrum is narrow.
    pub(super) fn spectrum_tool_row(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            // a button moves to the next line whole ("Whole s" was cut)
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            ui.toggle_value(&mut self.s.show_labels, "Labels").on_hover_text("The channel label on the spectrum");
            ui.separator();
            self.scan_identify_buttons(ui);
            ui.separator();
            self.spectrum_settings_button(ui, "Spectrum");
            self.whole_span_buttons(ui);
            if ui
                .add_enabled(self.s.zoom > 1.0, egui::Button::new("Full view"))
                .on_hover_text("Show the whole band (zoom 1). The Panorama of the Scan page is something else: a range wider than the radio, hop by hop.")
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
            .add_enabled(run, egui::Button::new("Identify all"))
            .on_hover_text("Identify every signal of the capture once: each one is found and named, with how sure. The Signal identifier lists them.")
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

    /// The frequency of the big readout at the top: the tuned frequency, or
    /// while a sweep retunes the radio the frequency it goes back to at Stop,
    /// so the readout does not jump with each step (the status bar and the
    /// spectrum header say where the radio is now).
    pub(super) fn readout_hz(&self) -> f64 {
        match self.extras.sweep {
            Some(sw) => sw.back_center + sw.back_offset,
            None => self.band().center + self.s.offset,
        }
    }

    /// The sweep that retunes the radio and where it goes back to, beside the frequencies of the header: the header's
    /// frequencies move with each step of a sweep.
    pub(super) fn run_state_label(&self, ui: &mut Ui) {
        if let Some(sw) = self.extras.sweep {
                ui.colored_label(SWEEP_COLOUR, format!("sweeping, back to {:.4} MHz at Stop", (sw.back_center + sw.back_offset) / 1e6))
                    .on_hover_text(format!("The Sweep range tab of the Scan page retunes the radio step by step (now {:.4} MHz). Stop it on the Scan page.", sw.now_hz / 1e6));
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
    /// phone layout names it otherwise: its Spectrum tab is "Spectrum". The
    /// pop-up keeps what is changed while looking at a signal; the rest is
    /// in Settings > Spectrum and waterfall (its last button), and the
    /// levels, auto and the noise floor are in the slider strip.
    pub(super) fn spectrum_settings_button(&mut self, ui: &mut Ui, label: &str) {
        use crate::widgets::display_settings::{self as ds, Place::Popup};
        let button = ui.button(label).on_hover_text("The settings of the spectrum and the waterfall");
        egui::Popup::from_toggle_button_response(&button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_min_width(190.0);
            ui.set_max_width(260.0);
            self.display_bandwidth(ui);
            ui.horizontal_wrapped(|ui| {
                ds::peak_hold(ui, Popup, &mut self.s);
                if ui.add_enabled(self.s.peak_hold, egui::Button::new("Reset peak hold")).clicked() {
                    self.spectrum.reset_peak();
                }
            });
            ds::labels(ui, Popup, &mut self.s);
            ui.separator();
            ds::averaging(ui, Popup, &mut self.s);
            ds::contrast(ui, Popup, &mut self.s);
            ds::speed(ui, Popup, &mut self.s);
            ds::colours(ui, Popup, &mut self.s);
            ui.separator();
            if ui.button("All display settings…").on_hover_text("FFT size, levels, noise floor, smoothing, faint signals: Settings > Spectrum and waterfall").clicked() {
                ui.close();
                self.open_display_settings();
            }
        });
    }

    /// The Settings window at its Spectrum and waterfall page: the one
    /// place of every display setting.
    pub(super) fn open_display_settings(&mut self) {
        let w = &mut self.settings_window;
        (w.open, w.cat) = (true, super::settings_window::Category::Spectrum);
        w.search.clear();
    }

    /// A click on the plot while the Identify tool is on: identify the
    /// signal there. True when the tool took the click.
    pub(super) fn identify_click(&mut self, band: Band, axis: Axis, x: f32) -> bool {
        if !self.identify_tool {
            return false;
        }
        let (lo, hi) = self.identify_rf(band, axis, axis.freq(x));
        self.ask_identify(IdentifyAsk::Region(lo, hi));
        true
    }
}
