// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The controls of the Panorama tab: Start / Stop, Whole span, the range,
//! Around the tuned frequency, the options and the status line.

use super::{PanoPanel, Trace, auto_res_khz};
use crate::colormap::ColorMap;
use crate::panels::PanelCtx;
use crate::widgets::phone_bar::TOUCH_H;
use egui::{Color32, RichText, Ui, vec2};
use rusty_air_sdr_scan::fastscan::{FastScanCmd, NO_DB, ScanPhase};

const AMBER: Color32 = Color32::from_rgb(230, 170, 60);

/// Bin widths offered (kHz; 0: automatic).
const RESOLUTIONS: [f64; 10] = [0.0, 0.5, 1.0, 2.5, 5.0, 10.0, 25.0, 50.0, 100.0, 250.0];

const HELP: &[&str] = &[
    "The radio hops over the range step by step; each step is one capture of the radio's sample rate. The steps are put side by side into one spectrum and one waterfall line.",
    "A range narrower than one capture needs no hop: the panorama then shows it at the resolution you pick.",
    "Click or tap the spectrum or the waterfall to put a marker there: its frequency and level show, and Tune here stops the panorama and tunes the receiver to it. Wheel or pinch: zoom, drag: pan, Scan this view: start again on the part on the screen.",
    "Random order fills the whole range at once on every pass; low to high draws a moving edge, but each line is in time order.",
    "Kept part: the middle of each capture that is used. Less keeps only the flattest part of the radio's filter, but needs more steps. The radio's centre spike is smoothed over either way.",
    "The gain and the amplifier stay as the Radio tab sets them.",
];

/// A row of controls: one line that wraps on a desktop, one control a
/// line on a phone (a slider and its text do not wrap).
fn line(ui: &mut Ui, phone: bool, add: impl FnOnce(&mut Ui)) {
    if phone {
        ui.vertical(add);
    } else {
        ui.horizontal_wrapped(add);
    }
}

/// True in the phone layout (a sheet area exists).
pub(super) fn phone(ui: &Ui) -> bool {
    crate::widgets::sheet::area(ui.ctx()).is_some()
}

impl PanoPanel {
    pub(super) fn controls_ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        let run = self.running();
        let phone = phone(ui);
        let h = if phone { TOUCH_H } else { 0.0 };
        ui.horizontal_wrapped(|ui| {
            let label = if run { "Stop" } else { "Start panorama" };
            if ui.add(egui::Button::new(label).min_size(vec2(0.0, h))).clicked() {
                if run {
                    self.stop();
                } else {
                    self.start(cx, false);
                }
            }
            if ui
                .add_enabled(!run, egui::Button::new("Whole span").min_size(vec2(0.0, h)))
                .on_hover_text("Everything this radio can tune (RTL-SDR 24-1766 MHz, HackRF 1-6000 MHz ...)")
                .clicked()
            {
                self.start(cx, true);
            }
            if ui
                .add_enabled(!run, egui::Button::new("Around tuned").min_size(vec2(0.0, h)))
                .on_hover_text("Start on 5 MHz each side of the frequency the receiver is on")
                .clicked()
            {
                let c = (cx.center + cx.offset) / 1e6;
                self.saved.bands = format!("{:.3}-{:.3}", (c - 5.0).max(0.001), c + 5.0);
                self.start(cx, false);
            }
            let name = ui.label("Range MHz");
            ui.add_enabled(
                !run,
                egui::TextEdit::singleline(&mut self.saved.bands).desired_width(if phone { 150.0 } else { 180.0 }).min_size(vec2(0.0, h)),
            )
            .on_hover_text("From-to in MHz: 430-440. Several ranges are joined into one view: 144-146, 430-440.")
            .labelled_by(name.id);
            ui.menu_button("?", |ui| {
                ui.set_max_width(440.0);
                for l in HELP {
                    ui.label(format!("- {l}"));
                }
            });
        });
        if phone {
            ui.spacing_mut().interact_size.y = TOUCH_H;
        }
        egui::CollapsingHeader::new("Options").id_salt("pano-options").show(ui, |ui| self.options_ui(ui, run, phone));
        if !self.msg.is_empty() {
            ui.colored_label(AMBER, &self.msg);
        }
        if !self.snap.note.is_empty() {
            ui.colored_label(AMBER, &self.snap.note);
        }
        self.status_ui(ui);
    }

    fn options_ui(&mut self, ui: &mut Ui, run: bool, phone: bool) {
        let s = &mut self.saved;
        let slider_w = if phone { 170.0 } else { 160.0 };
        ui.spacing_mut().slider_width = slider_w;
        if phone {
            ui.spacing_mut().interact_size.y = TOUCH_H;
        }
        ui.label(RichText::new("Scan (applies at the next start)").strong());
        ui.add_enabled_ui(!run, |ui| {
            ui.horizontal_wrapped(|ui| {
                let res = |k: f64| if k > 0.0 { format!("{k} kHz") } else { "Automatic".to_owned() };
                let name = ui.label("Resolution");
                egui::ComboBox::from_id_salt("pano-res")
                    .selected_text(res(s.res_khz))
                    .show_ui(ui, |ui| {
                        for k in RESOLUTIONS {
                            ui.selectable_value(&mut s.res_khz, k, res(k));
                        }
                    })
                    .response
                    .on_hover_text(
                        "The width of one bin. Automatic: about 4000 bins over the range, so a 3 MHz range gets bins under 1 kHz.",
                    )
                    .labelled_by(name.id);
                ui.radio_value(&mut s.random, true, "Random order").on_hover_text("A new random order of the steps on every pass");
                ui.radio_value(&mut s.random, false, "Low to high");
            });
            line(ui, phone, |ui| {
                // 25 on the slider is "the radio's own", 30 to 90 % a part of one's own
                let mut keep = if s.keep_pct > 0.0 { s.keep_pct } else { 25.0 };
                ui.add(
                    egui::Slider::new(&mut keep, 25.0..=90.0)
                        .step_by(5.0)
                        .text("kept part %")
                        .custom_formatter(|v, _| if v < 30.0 { "radio".into() } else { format!("{v:.0}") }),
                )
                .on_hover_text("The middle part of each capture that is used. Leftmost: the radio's own (75-85 %). Over the radio's own shows its filter edges.");
                s.keep_pct = if keep < 30.0 { 0.0 } else { keep };
                ui.add(
                    egui::Slider::new(&mut s.dwell_ms, 0.0..=100.0)
                        .text("dwell ms")
                        .custom_formatter(|v, _| if v <= 0.0 { "auto".into() } else { format!("{v:.0}") }),
                )
                .on_hover_text(
                    "Samples per step: longer averages more and shows weaker signals, but a pass takes longer. Auto: about a quarter second a pass, so small ranges average several FFTs a step.",
                );
                ui.add(
                    egui::Slider::new(&mut s.settle_ms, 0.0..=100.0)
                        .text("settle ms")
                        .custom_formatter(|v, _| if v <= 0.0 { "radio".into() } else { format!("{v:.0}") }),
                )
                .on_hover_text(
                    "Samples dropped after each retune. Raise it if steps show the signals of the step before. 0: the radio's own.",
                );
            });
        });
        ui.label(RichText::new("Picture").strong());
        ui.horizontal_wrapped(|ui| {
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
            let name = ui.label("Colours");
            egui::ComboBox::from_id_salt("pano-colors")
                .selected_text(s.colors.name())
                .show_ui(ui, |ui| {
                    for m in ColorMap::ALL {
                        ui.selectable_value(&mut s.colors, m, m.name());
                    }
                })
                .response
                .labelled_by(name.id);
        });
        line(ui, phone, |ui| {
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
            .on_hover_text(
                "Time between two waterfall lines. Auto: a quarter of a pass (0.1 to 5 s). A line never repeats a pass with nothing new.",
            );
        });
        ui.horizontal_wrapped(|ui| {
            let h = if phone { TOUCH_H } else { 0.0 };
            if ui
                .add(egui::Button::new("Clear").min_size(vec2(0.0, h)))
                .on_hover_text("Clear the waterfall, the average and the peak hold")
                .clicked()
            {
                self.clear_waterfall();
                self.send(FastScanCmd::ResetTraces);
            }
            if ui
                .add(egui::Button::new("Save CSV…").min_size(vec2(0.0, h)))
                .on_hover_text("The spectrum of the range: MHz, live, average and peak dBFS")
                .clicked()
            {
                self.save_csv();
            }
        });
    }

    fn status_ui(&self, ui: &mut Ui) {
        let s = &self.snap;
        let Some(p) = s.plan else {
            if !self.running() {
                let span = rusty_air_sdr_scan::fastscan::span_of(&rusty_air_sdr_scan::fastscan::parse_ranges(&self.saved.bands, 6.25))
                    .map_or(0.0, |r| r.width());
                ui.label(RichText::new(format!("Stopped. Bins will be {:.2} kHz wide.", auto_res_khz(self.saved.res_khz, span))).weak());
            }
            return;
        };
        let state = match (s.running, s.phase) {
            (false, _) => "Stopped",
            (true, ScanPhase::WaitingForSource) => "Waiting for the radio",
            (true, _) => "Running",
        };
        let pass = if s.stats.pass_s > 0.0 {
            format!("{:.2} s a pass ({:.0} MHz/s)", s.stats.pass_s, s.stats.mhz_per_s)
        } else {
            format!("about {:.2} s a pass", p.est_pass_s)
        };
        ui.label(
            RichText::new(format!(
                "{state}: {} | {:.3}-{:.3} MHz | {} steps of {:.2} MHz | {:.2} kHz bins | {pass}",
                s.radio,
                p.start_hz / 1e6,
                p.stop_hz / 1e6,
                p.hops,
                p.step_hz / 1e6,
                p.bin_hz / 1e3,
            ))
            .weak(),
        );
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
        self.msg = match std::fs::write(&p, csv) {
            Ok(()) => format!("Saved {}", p.display()),
            Err(e) => format!("Cannot write {}: {e}", p.display()),
        };
    }
}
