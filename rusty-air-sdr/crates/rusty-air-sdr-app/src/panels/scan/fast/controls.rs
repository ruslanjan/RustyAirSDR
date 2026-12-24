// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The controls of the Sweep range tab: Start sweep / Stop sweep, Whole
//! span, the Channels menu, the help, the range, the presets, the Advanced
//! section (with the numbers of the sweep engine), and the banner of what
//! the sweep does now and where the radio goes back to. A narrow window (the
//! phone) stacks the buttons, the range and the preset.

use super::FastPanel;
use crate::panels::PanelCtx;
use egui::{Color32, RichText, Ui};
use rusty_air_sdr_scan::fastscan::{FastScanCmd, FastScanSnapshot, ScanPhase, builtin_profiles, ceiling_mhz_per_s, radio_profiles};

/// Below this width the controls are stacked (the phone).
const NARROW: f32 = 600.0;
const BANDS_HELP: &str = "Ranges in MHz, comma separated: 118-137, 156-162.025. A lone number is one channel.";

/// The amber of the messages.
pub(super) const AMBER: Color32 = Color32::from_rgb(230, 170, 60);

const HELP: &[&str] = &[
    "The sweep retunes the radio step by step over the range and shows the traces of the whole range.",
    "Whole span: one button sweeps everything this radio can tune, with an automatic step and dwell.",
    "A channel is listed as confirmed once it was seen in two sweeps. Images of strong signals, steady spurs and the radio's DC spike are flagged.",
    "Click a channel to select it (its detail is above the list); Tune stops the sweep and listens, Save puts it in the memories, Lock ignores it from now on, Prio visits it more often.",
    "A file or the test signal cannot retune: the sweep then looks only at the part of the range that is in the capture.",
    "Everything else (step, dwell, threshold) and the numbers of the sweep engine are under Advanced.",
    "The plot: click tunes (to the channel nearest the click), the wheel zooms, a drag pans, Ctrl+drag picks a range to sweep, a double click shows the whole range.",
    "Under it, the coverage: white where this pass has looked, grey where only an earlier pass has.",
];

impl FastPanel {
    pub(super) fn controls_ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        let run = self.running();
        if ui.available_width() < NARROW {
            // the phone: the buttons, then the range and the preset, each on its own row
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().button_padding = egui::vec2(10.0, 8.0);
                ui.spacing_mut().interact_size.y = 34.0;
                self.run_buttons(ui, cx, run);
            });
            let w = ui.available_width();
            ui.label("Range, MHz");
            ui.add_enabled(!run, egui::TextEdit::singleline(&mut self.saved.profile.bands).desired_width(w).min_size(egui::vec2(w, 34.0)))
                .on_hover_text(BANDS_HELP);
            self.preset_combo(ui, run, w);
            self.identify_switch(ui, run);
        } else {
            ui.horizontal_wrapped(|ui| {
                self.run_buttons(ui, cx, run);
                ui.add_enabled(!run, egui::TextEdit::singleline(&mut self.saved.profile.bands).desired_width(220.0)).on_hover_text(BANDS_HELP);
                ui.label("range MHz");
                // on a line of its own when the rest of this one is too short (a phone held sideways)
                crate::widgets::phone_bar::keep_together(ui, 270.0);
                self.preset_combo(ui, run, 240.0);
                self.identify_switch(ui, run);
            });
        }
        egui::CollapsingHeader::new("Advanced").id_salt("fs-advanced").show(ui, |ui| {
            self.engine_ui(ui);
            self.advanced_ui(ui, run, super::fw::hackrf_args(cx.source).is_some());
        });
        if !self.msg.is_empty() {
            ui.colored_label(AMBER, &self.msg);
        }
        if !self.snap.note.is_empty() {
            ui.colored_label(AMBER, &self.snap.note);
        }
        self.status_ui(ui, cx);
    }

    /// "Identify modes": pause on new signals to estimate the mode.
    fn identify_switch(&mut self, ui: &mut Ui, run: bool) {
        ui.add_enabled(!run, egui::Checkbox::new(&mut self.saved.identify, "Identify modes"))
            .on_hover_text("Pause on new signals to estimate the mode. This slows the sweep. Without identification the list shows bandwidth hints.");
    }

    /// Start sweep / Stop sweep, Whole span, the Channels menu and the help.
    fn run_buttons(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>, run: bool) {
        let label = if run { "Stop sweep" } else { "Start sweep" };
        let tip = if run { "Stop the sweep: the radio goes back to the frequency it had before" } else { "Sweep the range once per pass, over and over, until Stop" };
        if ui.button(label).on_hover_text(tip).clicked() {
            if run {
                self.stop();
            } else {
                let s = self.start_of(cx, false);
                self.start(cx, s);
            }
        }
        let whole = ui.add_enabled(!run, egui::Button::new("Whole span")).on_hover_text(
            "Sweeps everything this radio can tune (RTL-SDR 25-1766 MHz, HackRF 1-6000 MHz ...) with an automatic step and dwell. Confirmed channels appear in the list below.",
        );
        if whole.clicked() {
            let s = self.start_of(cx, true);
            self.saved.profile = s.profile.clone();
            self.start(cx, s);
        }
        ui.add_enabled_ui(!self.snap.channels.is_empty(), |ui| self.channels_menu(ui))
            .response
            .on_disabled_hover_text("No channels yet: a sweep fills the list below");
        ui.menu_button("?", |ui| {
            ui.set_max_width(460.0);
            for l in HELP {
                ui.label(format!("- {l}"));
            }
        });
    }

    /// What to do with the channels that the sweep found.
    fn channels_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("Channels…", |ui| {
            if ui.button("Hunt the channels found").on_hover_text("The channels of the list become the hunt list, and the hunt starts").clicked() {
                self.send_to_hunt(true);
                ui.close();
            }
            if ui.button("Copy the channels to the hunt list").clicked() {
                self.send_to_hunt(false);
                ui.close();
            }
            if ui.button("Clear the channel list").clicked() {
                self.command(FastScanCmd::ClearChannels);
                ui.close();
            }
        });
    }

    fn preset_combo(&mut self, ui: &mut Ui, run: bool, width: f32) {
        let mut pick = None;
        ui.add_enabled_ui(!run, |ui| {
            egui::ComboBox::from_id_salt("fs-preset").selected_text("Profile preset...").width(width).show_ui(ui, |ui| {
                for p in builtin_profiles() {
                    if ui.selectable_label(false, &p.name).clicked() {
                        pick = Some(p);
                    }
                }
                if !self.saved.presets.is_empty() {
                    ui.separator();
                }
                for p in &self.saved.presets {
                    if ui.selectable_label(false, format!("{} (yours)", p.name)).clicked() {
                        pick = Some(p.clone());
                    }
                }
            });
        });
        if let Some(p) = pick {
            self.preset_name = p.name.clone();
            self.saved.profile = p;
        }
    }

    fn advanced_ui(&mut self, ui: &mut Ui, run: bool, hackrf: bool) {
        let p = &mut self.saved.profile;
        ui.add_enabled_ui(!run, |ui| {
            use egui::{DragValue, TextEdit};
            ui.horizontal_wrapped(|ui| {
                let w = 220.0_f32.min(ui.max_rect().width());
                named(ui, "exclude MHz", w, TextEdit::singleline(&mut p.exclusions).desired_width(w))
                    .on_hover_text("Known interferers and FM broadcast: steps wholly inside are skipped, bins inside never report.");
                named(ui, "priority MHz", 140.0, TextEdit::singleline(&mut p.priority_bands).desired_width(140.0)).on_hover_text("Ranges visited more often.");
            });
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.saved.auto_params, "automatic step and dwell")
                    .on_hover_text("Wide spans (over 150 MHz) get wider bins and a short dwell that suit the radio; narrow bands keep the values below.");
                ui.checkbox(&mut self.saved.normal_speed, "full dwell").on_hover_text("Use the dwell below (more averages: weak signals show). Off: the radio's shortest dwell.");
            });
            ui.horizontal_wrapped(|ui| {
                named(ui, "step kHz", NUM_W, DragValue::new(&mut p.step_khz).range(0.5..=1000.0).speed(0.1).max_decimals(2));
                named(ui, "dwell ms", NUM_W, DragValue::new(&mut p.dwell_ms).range(0.5..=1000.0).speed(0.1).max_decimals(1));
                named(ui, "channel kHz", NUM_W, DragValue::new(&mut p.channel_khz).range(0.0..=1000.0).speed(0.1).max_decimals(2))
                    .on_hover_text("0: hits are free frequencies. A channel width snaps hits to that raster (25, 12.5, 8.33 ...).");
                named(ui, "settle ms", NUM_W, DragValue::new(&mut self.saved.settle_ms).range(0.0..=500.0).speed(0.1).max_decimals(1))
                    .on_hover_text("Time after a retune before the samples count. 0: the radio's own value.");
            });
            ui.horizontal_wrapped(|ui| {
                named(ui, "floor + dB", ui.spacing().slider_width + NUM_W, egui::Slider::new(&mut p.threshold_db, 3.0..=30.0))
                    .on_hover_text("A hit starts this far above the noise floor of its own bin.");
                named(ui, "min s", NUM_W, DragValue::new(&mut p.min_dur_s).range(0.0..=60.0).speed(0.01).max_decimals(2)).on_hover_text("Shorter signals are no hit.");
                named(ui, "hang s", NUM_W, DragValue::new(&mut p.hang_s).range(0.0..=600.0).speed(0.1).max_decimals(1)).on_hover_text("A hit ends when its signal is away this long.");
            });
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.saved.reliable_only, "confirmed channels only")
                .on_hover_text("Hides signals seen in one sweep only, steady spurs and images of strong signals. Untick to see every raw hit, flagged.");
            ui.add_enabled(!run, egui::Checkbox::new(&mut self.saved.record_hits, "record hits")).on_hover_text(
                "Stay on the step of a new hit while it lasts (30 s at most) and save its channel as IQ (WAV, I left, Q right) in the scan recordings folder.",
            );
            if self.saved.record_hits {
                ui.add_enabled(!run, egui::DragValue::new(&mut self.saved.record_khz).range(2.0..=500.0).speed(0.5).suffix(" kHz"));
            }
            self.fw_sweep_ui(ui, run, hackrf);
        });
        if self.extras.recording() > 0 || !self.extras.saved.is_empty() || !self.extras.note.is_empty() {
            let last = self.extras.saved.last().map(|p| format!(", last: {}", p.display())).unwrap_or_default();
            let note = if self.extras.note.is_empty() { String::new() } else { format!("; {}", self.extras.note) };
            ui.label(RichText::new(format!("recording {} hits, {} saved{last}{note}", self.extras.recording(), self.extras.saved.len())).weak());
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.preset_name).desired_width(160.0).hint_text("preset name"));
            if ui.add_enabled(!self.preset_name.trim().is_empty(), egui::Button::new("Save preset")).clicked() {
                let mut q = self.saved.profile.clone();
                q.name = self.preset_name.trim().to_owned();
                match self.saved.presets.iter_mut().find(|x| x.name == q.name) {
                    Some(x) => *x = q,
                    None => self.saved.presets.push(q),
                }
            }
            let mine = self.saved.presets.iter().position(|x| x.name == self.preset_name.trim());
            if ui.add_enabled(mine.is_some(), egui::Button::new("Delete preset")).clicked()
                && let Some(i) = mine
            {
                self.saved.presets.remove(i);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.saved.show_cur, "current");
            ui.checkbox(&mut self.saved.show_avg, "average");
            ui.checkbox(&mut self.saved.show_max, "max-hold");
            ui.checkbox(&mut self.saved.show_min, "min-hold");
            ui.checkbox(&mut self.saved.show_floor, "floor");
            if ui.small_button("Reset traces").clicked() {
                self.command(FastScanCmd::ResetTraces);
            }
        });
    }

    /// What the sweep does now: a banner while it runs, the radio it went
    /// back to after a Stop.
    fn status_ui(&mut self, ui: &mut Ui, cx: &PanelCtx<'_>) {
        let s = &self.snap;
        if !s.running {
            if self.running() {
                ui.label(RichText::new("Starting the receiver for the sweep…").color(AMBER));
            } else if let Some(c) = s.restored_center {
                ui.label(RichText::new(format!("Stopped after pass {}; the radio is back on {:.6} MHz.", s.pass, c / 1e6)).weak());
            }
            return;
        }
        // one line that says what the sweep does now and where the radio goes back to: the
        // frequencies of the spectrum, the status bar and the receiver move with each step
        let (bc, bo) = self.return_to.unwrap_or((cx.center, cx.offset));
        let range = s.profile.as_ref().map_or_else(|| self.saved.profile.bands.clone(), |p| p.bands.clone());
        let banner = if s.fixed_source {
            format!("Sweeping {range} MHz in the capture (the source does not retune)")
        } else {
            format!("Sweeping {range} MHz: now {:.3} MHz, step {}/{}, pass {}. Stop sweep returns the radio to {:.4} MHz.", s.center_hz / 1e6, s.hop + 1, s.hops.max(1), s.pass, (bc + bo) / 1e6)
        };
        ui.label(RichText::new(banner).strong().color(AMBER));
    }

    /// The numbers of the sweep engine (speed, steps, phase, step and
    /// dwell), at the top of Advanced: they are for tuning the sweep, not
    /// for reading the band.
    fn engine_ui(&self, ui: &mut Ui) {
        for l in engine_lines(&self.snap, self.saved.auto_params) {
            ui.label(RichText::new(l).weak());
        }
    }
}

/// Width of a number that is dragged, points.
const NUM_W: f32 = 48.0;

/// In a wrapping row: a name and its control, on one line together.
fn named(ui: &mut Ui, name: &str, width: f32, w: impl egui::Widget) -> egui::Response {
    let text = egui::WidgetText::from(name).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::FontSelection::Default).size().x;
    crate::widgets::phone_bar::keep_together(ui, text + ui.spacing().item_spacing.x + width);
    let label = ui.label(name);
    ui.add(w).labelled_by(label.id)
}

/// The lines of [`FastPanel::engine_ui`]; none while no sweep runs.
pub(super) fn engine_lines(s: &FastScanSnapshot, auto_params: bool) -> Vec<String> {
    if !s.running {
        return Vec::new();
    }
    let phase = match s.phase {
        ScanPhase::Idle => "idle",
        ScanPhase::WaitingForSource => "waiting for the source",
        ScanPhase::Tuning => "tuning",
        ScanPhase::Settling => "settling",
        ScanPhase::Measuring => "measuring",
    };
    let dwell = s.profile.as_ref().map_or(0.0, |p| p.dwell_ms);
    let ceiling = radio_profiles().into_iter().find(|r| r.name == s.radio).map(|r| ceiling_mhz_per_s(&r, dwell / 1e3));
    let mut line = format!("Sweep engine, {}: {:.1} MHz/s measured", s.radio, s.stats.mhz_per_s);
    if let Some(c) = ceiling {
        line.push_str(&format!(" (ceiling {c:.0})"));
    }
    if let Some(p) = &s.plan {
        line.push_str(&format!(", {} steps per pass, pass {:.2} s, settle {:.1} ms", p.hops, s.stats.pass_s, p.settle_s * 1e3));
    }
    line.push_str(&format!(", {} active hits", s.stats.active_hits));
    let mut line2 = format!("pass {}, step {}/{} at {:.3} MHz, {phase}; {} confirmed of {} channels", s.pass, s.hop + 1, s.hops, s.center_hz / 1e6, s.stats.confirmed, s.channels.len());
    if let Some(p) = &s.profile {
        line2.push_str(&format!("; step {:.1} kHz, dwell {:.1} ms{}", p.step_khz, p.dwell_ms, if auto_params { " (automatic)" } else { "" }));
    }
    if s.fixed_source {
        line2.push_str("; the source does not retune");
    }
    vec![line, line2]
}
