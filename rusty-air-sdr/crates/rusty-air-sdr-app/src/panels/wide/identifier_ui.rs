// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The results of the signal identifier: one list of the signals found
//! (frequency, width, SNR, best candidate, how sure, what its decoder read)
//! and the detail view of the selected row (the candidates with their
//! buttons, the evidence, Tune and Retry). A narrow window (the phone) gets
//! a compact list of finger-sized rows; a tap selects, the detail has the
//! buttons.

use super::*;
use rusty_air_sdr_wide::capture::CaptureResult;
use rusty_air_sdr_wide::sigid::{IdResult, Region};
use std::time::{Instant, SystemTime};

/// The amber of the remarks.
pub(super) const AMBER: egui::Color32 = egui::Color32::from_rgb(230, 170, 60);
/// Below this width the list is compact (the phone).
const NARROW: f32 = 420.0;
/// The height of a row of the compact list (a finger).
const ROW_H: f32 = 40.0;

/// What a button of the results asks for.
pub(super) enum Act {
    /// Tune the main receiver to this frequency (Hz); with a mode: set
    /// it and start decoding.
    Tune(f64, Option<ModeId>),
    /// A channel of the wide receivers.
    Wide(ChannelSpec),
    /// Identify the signal of this row again.
    Retry(usize),
}

/// A signal of the result, as the list shows it.
pub(super) struct Row<'a> {
    pub i: usize,
    /// Its frequency (RF Hz).
    pub rf: f64,
    pub width_hz: f64,
    pub snr_db: f64,
    pub reg: &'a Region,
    pub res: &'a IdResult,
}

impl Row<'_> {
    /// The best candidate's name, or what the identifier says instead.
    fn name(&self) -> &str {
        if !self.res.f.valid {
            return "not measured";
        }
        match (self.res.verdict, self.res.cands.first()) {
            (_, None) => "nothing fits",
            (Verdict::Unknown, Some(_)) => "unknown",
            (_, Some(c)) => &c.name,
        }
    }

    fn confidence(&self) -> Option<f64> {
        self.res
            .cands
            .first()
            .filter(|_| self.res.f.valid)
            .map(|c| c.confidence)
    }

    /// What the best candidate's decoder read from the capture.
    fn decoder(&self) -> String {
        match self.res.cands.first().and_then(|c| c.decodes) {
            Some(0) => "none read".into(),
            Some(n) => format!("{n} frames"),
            None => "-".into(),
        }
    }

    fn colour(&self, ui: &Ui) -> egui::Color32 {
        match self.res.verdict {
            Verdict::Likely => egui::Color32::LIGHT_GREEN,
            Verdict::Ambiguous => egui::Color32::YELLOW,
            Verdict::Unknown => ui.visuals().text_color(),
        }
    }
}

/// The rows of a result. A signal that could not be measured keeps the
/// frequency of its region (its measured centre is not valid).
pub(super) fn rows_of(r: &CaptureResult) -> Vec<Row<'_>> {
    r.found
        .iter()
        .enumerate()
        .map(|(i, (reg, res))| {
            let valid = res.f.valid;
            Row {
                i,
                rf: r.center
                    + if valid {
                        res.f.centre_hz
                    } else {
                        reg.centre_hz
                    },
                width_hz: if valid && res.f.obw_hz > 0.0 {
                    res.f.obw_hz
                } else {
                    reg.bw_hz
                },
                snr_db: if valid { res.f.snr_db } else { reg.snr_db },
                reg,
                res,
            }
        })
        .collect()
}

/// The row selected when a result comes: the surest answer.
pub(super) fn best_row(rows: &[Row<'_>]) -> Option<usize> {
    let rank = |r: &Row<'_>| {
        let v = match r.res.verdict {
            Verdict::Likely => 2.0,
            Verdict::Ambiguous => 1.0,
            Verdict::Unknown => 0.0,
        };
        v + r.confidence().unwrap_or(0.0)
    };
    rows.iter()
        .max_by(|a, b| rank(a).total_cmp(&rank(b)).then(b.i.cmp(&a.i)))
        .map(|r| r.i)
}

/// How sure, as a bar with the percentage in it.
fn confidence_bar(ui: &mut Ui, p: f64, width: f32) {
    let p = p.clamp(0.0, 1.0) as f32;
    let colour = if p >= 0.6 {
        egui::Color32::from_rgb(60, 140, 70)
    } else if p >= 0.3 {
        egui::Color32::from_rgb(160, 130, 40)
    } else {
        egui::Color32::from_gray(90)
    };
    ui.add(
        egui::ProgressBar::new(p)
            .desired_width(width)
            .fill(colour)
            .text(format!("{:.0} %", p * 100.0)),
    )
    .on_hover_text("How sure the identifier is that this is the signal");
}

/// The list of the signals found. A click selects a row; Tune is a
/// button of its own.
pub(super) fn list_ui(ui: &mut Ui, rows: &[Row<'_>], selected: &mut Option<usize>) -> Option<Act> {
    if rows.is_empty() {
        ui.label("No signal above the noise floor.");
        return None;
    }
    let mut act = None;
    let narrow = ui.available_width() < NARROW;
    egui::ScrollArea::vertical()
        .id_salt("wide-id-results")
        .max_height(if narrow { 5.0 * (ROW_H + 4.0) } else { 240.0 })
        .show(ui, |ui| {
            if narrow {
                compact_list(ui, rows, selected);
                return;
            }
            egui::Grid::new("wide-id-list")
                .striped(true)
                .num_columns(7)
                .spacing([12.0, 3.0])
                .show(ui, |ui| {
                    for h in ["MHz", "Width", "SNR", "Signal", "Sure", "Decoder", ""] {
                        ui.strong(h);
                    }
                    ui.end_row();
                    for r in rows {
                        let sel = *selected == Some(r.i);
                        let hint = "Select: the detail is below and the spectrum marks it (it does not tune)";
                        if ui.selectable_label(sel, mhz(r.rf)).on_hover_text(hint).clicked() {
                            *selected = Some(r.i);
                        }
                        ui.monospace(sigid::hz_text(r.width_hz));
                        ui.monospace(format!("{:.1} dB", r.snr_db));
                        let name = egui::RichText::new(r.name()).color(r.colour(ui));
                        if ui.selectable_label(sel, name).on_hover_text(&r.res.headline).clicked() {
                            *selected = Some(r.i);
                        }
                        match r.confidence() {
                            Some(p) => confidence_bar(ui, p, 64.0),
                            None => {
                                ui.weak("-");
                            }
                        }
                        ui.label(r.decoder())
                            .on_hover_text("Frames that the best candidate's decoder read from the captured samples");
                        if r.res.f.valid
                            && ui
                                .small_button("Tune")
                                .on_hover_text("Tune the main receiver to this signal; the mode stays")
                                .clicked()
                        {
                            act = Some(Act::Tune(r.rf, None));
                        }
                        ui.end_row();
                    }
                });
        });
    act
}

/// The rows of a narrow window: one finger-sized button per signal.
fn compact_list(ui: &mut Ui, rows: &[Row<'_>], selected: &mut Option<usize>) {
    let w = ui.available_width();
    for r in rows {
        let sure = r
            .confidence()
            .map_or_else(String::new, |p| format!("  {:.0} %", p * 100.0));
        let read = if r
            .res
            .cands
            .first()
            .and_then(|c| c.decodes)
            .is_some_and(|n| n > 0)
        {
            "  read"
        } else {
            ""
        };
        let text = egui::RichText::new(format!("{}  {}{sure}{read}", mhz(r.rf), r.name()))
            .color(r.colour(ui));
        let b =
            egui::Button::selectable(*selected == Some(r.i), text).min_size(egui::vec2(w, ROW_H));
        if ui
            .add(b)
            .on_hover_text("Tap: the detail is below")
            .clicked()
        {
            *selected = Some(r.i);
        }
    }
}

/// The detail of the selected row: the answer, Tune, Retry, the
/// candidates with their buttons and the evidence. `running`: Retry can
/// collect samples.
pub(super) fn detail_ui(ui: &mut Ui, r: &Row<'_>, open: bool, running: bool) -> Option<Act> {
    let mut act = None;
    let res = r.res;
    let narrow = ui.available_width() < NARROW;
    // a candidate's buttons: small on a desktop, finger-sized on the phone
    let cand_button = |ui: &mut Ui, text: &str| {
        if narrow {
            ui.button(text)
        } else {
            ui.small_button(text)
        }
    };
    if narrow {
        // finger-sized buttons on the phone
        ui.spacing_mut().button_padding = egui::vec2(10.0, 8.0);
        ui.spacing_mut().interact_size.y = 34.0;
    }
    ui.colored_label(r.colour(ui), format!("{} MHz: {}", mhz(r.rf), res.headline));
    ui.horizontal_wrapped(|ui| {
        if res.f.valid
            && ui
                .button("Tune")
                .on_hover_text("Tune the main receiver to this signal; the mode stays")
                .clicked()
        {
            act = Some(Act::Tune(r.rf, None));
        }
        if ui
            .add_enabled(running, egui::Button::new("Retry"))
            .on_hover_text("Collect new samples of this signal and identify it again")
            .on_disabled_hover_text("Start the receiver first")
            .clicked()
        {
            act = Some(Act::Retry(r.i));
        }
        if ui.button("Copy as text").clicked() {
            ui.ctx().copy_text(sigid::to_text(res));
        }
    });
    if !res.f.valid {
        return act;
    }
    if res.cands.is_empty() {
        ui.weak("No signal of the list has this modulation, rate and width.");
    }
    for (n, c) in res.cands.iter().take(3).enumerate() {
        ui.push_id((r.i, n), |ui| {
            ui.horizontal_wrapped(|ui| {
                confidence_bar(ui, c.confidence, 70.0);
                ui.strong(&c.name);
                if c.decodes.is_some_and(|d| d > 0) {
                    ui.colored_label(egui::Color32::LIGHT_GREEN, "decoder reads it")
                        .on_hover_text("Its decoder read frames from the captured samples");
                }
                match c.mode {
                    Some(m) => {
                        if cand_button(ui, "Decode")
                            .on_hover_text("Tune the main receiver to the signal, set this mode and start")
                            .clicked()
                        {
                            act = Some(Act::Tune(r.rf, Some(m)));
                        }
                        if cand_button(ui, "Add wide channel")
                            .on_hover_text("Decode it beside the main receiver (the Wide receivers window)")
                            .clicked()
                        {
                            act = Some(Act::Wide(ChannelSpec::new(m, r.rf).named(&c.name)));
                        }
                    }
                    None => {
                        ui.weak("no decoder for it").on_hover_text(
                            "The identifier knows this signal, but the program has no mode that decodes it",
                        );
                    }
                }
            });
        });
    }
    egui::CollapsingHeader::new("Why")
        .id_salt(("wide-id-why", r.i))
        .default_open(open)
        .show(ui, |ui| {
            ui.label(format!(
                "region {:.1} .. {:.1} kHz, SNR {:.1} dB, {:.0} ms",
                r.reg.lo_hz / 1e3,
                r.reg.hi_hz / 1e3,
                res.f.snr_db,
                res.ms
            ));
            for c in res.cands.iter().take(6) {
                ui.strong(format!(
                    "{} ({:.0} %, score {:.0} of 100)",
                    c.name,
                    c.confidence * 100.0,
                    c.score
                ));
                for e in &c.evidence {
                    ui.label(format!("    {e}"));
                }
            }
        });
    act
}

/// How long a capture will be at `rate`: one signal (cut out of the span
/// while collecting) and every signal (the whole span, held to the memory
/// budget).
pub(super) fn duration_text(seconds: f64, rate: f64, width_hz: f64) -> String {
    let (want, one, _) = plan_seconds(&Job::At { hz: 0.0, width_hz }, seconds, rate);
    let (want_all, all, _) = plan_seconds(&Job::All { max_n: 12 }, seconds, rate);
    let mut t = format!("One signal {one:.2} s · All signals {all:.2} s");
    if all + 1e-3 < want_all || one + 1e-3 < want {
        t += " (memory limit)";
    }
    t
}

/// What was captured, where and when.
pub(super) fn capture_text(r: &CaptureResult) -> String {
    let mut t = format!("{:.2} s at {} MHz", r.secs, mhz(r.center));
    if let Some(rf) = r.requested_rf {
        t += &format!(", asked for {} MHz", mhz(rf));
    }
    let ago = SystemTime::now()
        .duration_since(r.at)
        .map_or(0, |d| d.as_secs());
    t += &if ago < 2 {
        ", just now".to_string()
    } else if ago < 120 {
        format!(", {ago} s ago")
    } else {
        format!(", {} min ago", ago / 60)
    };
    match r.cut {
        Some(Cut::Memory) => {
            t += &format!(
                " (of {:.2} s: the memory limit of a whole-span capture)",
                r.want_secs
            )
        }
        Some(Cut::EndOfInput) => t += &format!(" (of {:.2} s: the file ended)", r.want_secs),
        Some(Cut::TimedOut) => t += &format!(" (of {:.2} s: the input was slow)", r.want_secs),
        None => {}
    }
    t
}

/// What the user asked for last: the operation line says it.
#[derive(Debug, Clone)]
pub(super) struct Asked {
    /// "Identifying all signals of the capture", "Identifying the tuned channel" ...
    pub what: String,
    /// Where the receiver listened when it was asked (RF Hz).
    pub rf_hz: f64,
    pub at: Instant,
}

/// The radio's centre of the engine's samples (none: not known yet).
pub(super) fn engine_center(snap: &rusty_air_sdr_engine::Snapshot) -> Option<f64> {
    (snap.center.is_finite() && snap.center > 0.0).then_some(snap.center)
}
