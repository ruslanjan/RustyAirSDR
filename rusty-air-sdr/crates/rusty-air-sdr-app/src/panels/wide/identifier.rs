// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The signal identifier. The spectrum's Scan (every signal of the capture
//! once) and Identify (the selected, tuned signal) buttons and the Pick tool
//! ask it; the window has the same buttons. It shows what it is doing and on
//! which frequency, then one list of the signals found (frequency, width,
//! SNR, best candidate, how sure, what its decoder read) and one detail view
//! of the selected row: the candidates with Decode, the evidence, Tune and
//! Retry. A row is selected by a click; it is marked on the spectrum. Only
//! Tune, Decode and Add wide channel move the receiver. The list and the
//! detail are drawn by `identifier_ui`.

use super::identifier_ui::{Act, Row, rows_of};
use super::*;
use crate::panels::IdentifyAsk;
use rusty_air_sdr_wide::capture::CaptureResult;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long the spectrum keeps the mark of the selected row after the
/// window was last drawn (a closed window marks nothing).
const MARK_HOLD: Duration = Duration::from_millis(600);
/// Why the capture buttons are off.
const STOPPED: &str = "Start the receiver first: the identifier looks at the samples that come in.";

/// What the user asked for last: the operation line says it.
#[derive(Debug, Clone)]
pub(super) struct Asked {
    /// "Scanning every signal of the capture", "Identifying the tuned channel" ...
    pub what: String,
    /// Where the receiver listened when it was asked (RF Hz).
    pub rf_hz: f64,
    pub at: Instant,
}

pub(super) struct Identifier {
    wide: Rc<Wide>,
    pub(super) cap: Capture,
    seconds: f64,
    tps: Option<Vec<Transponder>>,
    tp_min_rs: f64,
    note: String,
    /// The note is an error (red), not a confirmation.
    note_bad: bool,
    pub(super) asked: Option<Asked>,
    /// The selected row of the result `shown_seq`.
    pub(super) selected: Option<usize>,
    shown_seq: Option<u64>,
    /// The window was drawn at (the spectrum marks the selected row meanwhile).
    shown_at: Option<Instant>,
    /// The selected row's edges (RF Hz), for the mark.
    mark: Option<(f64, f64)>,
}

impl Identifier {
    pub(super) fn new(wide: Rc<Wide>) -> Identifier {
        Identifier {
            wide,
            cap: Capture::new(),
            seconds: 0.0,
            tps: None,
            tp_min_rs: 1e6,
            note: String::new(),
            note_bad: false,
            asked: None,
            selected: None,
            shown_seq: None,
            shown_at: None,
            mark: None,
        }
    }

    /// Start `job` and say what it is.
    fn run(&mut self, job: Job, what: String, rf_hz: f64) {
        self.cap.start(job, self.seconds);
        self.asked = Some(Asked {
            what,
            rf_hz,
            at: Instant::now(),
        });
        self.note.clear();
    }

    /// What the spectrum's buttons and the window's buttons ask for.
    fn ask(&mut self, ask: IdentifyAsk, cx: &PanelCtx<'_>) {
        let tuned = cx.center + cx.offset;
        match ask {
            IdentifyAsk::Region(lo_hz, hi_hz) => {
                let rf = cx.center + (lo_hz + hi_hz) / 2.0;
                self.run(
                    Job::One { lo_hz, hi_hz },
                    format!("Identifying the signal at {} MHz", mhz(rf)),
                    rf,
                );
            }
            IdentifyAsk::Tuned => {
                let width_hz = registry::info(cx.mode).map_or(25e3, |i| i.bandwidth.abs().max(1e3));
                // the capture is centred on the radio's centre: the offset is the place
                self.run(
                    Job::At {
                        hz: cx.offset,
                        width_hz,
                    },
                    format!("Identifying the tuned channel, {} MHz", mhz(tuned)),
                    tuned,
                );
            }
            IdentifyAsk::Scan => self.run(
                Job::All { max_n: 12 },
                format!(
                    "Scanning the signals of the capture around {} MHz",
                    mhz(cx.center)
                ),
                cx.center,
            ),
        }
    }

    /// Identify the signal of a row again, where it is now.
    fn retry(&mut self, row: &Row, cx: &PanelCtx<'_>) {
        let job = Job::At {
            hz: row.rf - cx.center,
            width_hz: row.width_hz.max(1e3),
        };
        self.run(
            job,
            format!("Identifying {} MHz again", mhz(row.rf)),
            row.rf,
        );
    }

    /// The buttons of the window: the same as beside the spectrum.
    fn buttons(&mut self, ui: &mut Ui, cx: &PanelCtx<'_>) {
        let run = cx.snapshot.running;
        ui.horizontal_wrapped(|ui| {
            let mut ask = None;
            if ui
                .add_enabled(run, egui::Button::new("Scan signals"))
                .on_hover_text("Every signal of the capture once, each with its name and how sure (the Scan button beside the spectrum)")
                .on_disabled_hover_text(STOPPED)
                .clicked()
            {
                ask = Some(IdentifyAsk::Scan);
            }
            if ui
                .add_enabled(run, egui::Button::new("Identify tuned"))
                .on_hover_text("The signal the main receiver is tuned to, whatever mode is set (the Identify button beside the spectrum)")
                .on_disabled_hover_text(STOPPED)
                .clicked()
            {
                ask = Some(IdentifyAsk::Tuned);
            }
            if ui
                .add_enabled(run, egui::Button::new("Strongest"))
                .on_hover_text("The strongest signal of the capture")
                .on_disabled_hover_text(STOPPED)
                .clicked()
            {
                self.run(
                    Job::One {
                        lo_hz: 0.0,
                        hi_hz: 0.0,
                    },
                    "Identifying the strongest signal".into(),
                    cx.center,
                );
            }
            if let Some(a) = ask {
                self.ask(a, cx);
            }
            ui.label("seconds");
            ui.add(
                egui::DragValue::new(&mut self.seconds)
                    .range(0.0..=4.0)
                    .speed(0.05)
                    .max_decimals(2)
                    .custom_formatter(|v, _| if v <= 0.0 { "auto".into() } else { format!("{v:.2}") }),
            )
            .on_hover_text("How long to collect samples; 0: automatic (the signal's own rule)");
        });
    }

    /// What the identifier does now, for which frequency, and since when.
    fn operation_ui(&mut self, ui: &mut Ui, cx: &PanelCtx<'_>) -> Option<Arc<CaptureResult>> {
        let what = self
            .asked
            .as_ref()
            .map_or_else(String::new, |a| a.what.clone());
        let since = self
            .asked
            .as_ref()
            .map_or(0.0, |a| a.at.elapsed().as_secs_f64());
        match self.cap.state() {
            CaptureState::Idle => {
                if !what.is_empty() {
                    // a job that went back to idle: the input stopped or ended first
                    ui.colored_label(
                        identifier_ui::AMBER,
                        format!("{what}: stopped. The input stopped or ended before enough samples came."),
                    );
                }
                ui.label("Scan lists every signal of the capture; Identify names the tuned one. Pick (beside the spectrum) names the signal you click.");
                if !cx.snapshot.running {
                    ui.weak(STOPPED);
                }
                None
            }
            CaptureState::Collecting(p) => {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(if what.is_empty() {
                        "Collecting samples".to_owned()
                    } else {
                        what
                    });
                    ui.weak(format!("{since:.1} s"));
                });
                ui.horizontal(|ui| {
                    ui.add(
                        egui::ProgressBar::new(p)
                            .desired_width(200.0)
                            .text("collecting samples"),
                    );
                    if ui.button("Cancel").clicked() {
                        self.cap.cancel();
                        self.asked = None;
                    }
                });
                if !cx.snapshot.running {
                    ui.colored_label(
                        egui::Color32::YELLOW,
                        "The receiver is stopped: no samples come in. Start it, or Cancel.",
                    );
                }
                None
            }
            CaptureState::Working => {
                ui.horizontal_wrapped(|ui| {
                    ui.spinner();
                    ui.strong(if what.is_empty() {
                        "Measuring".to_owned()
                    } else {
                        what
                    });
                    ui.label("measuring it and trying the decoders that fit");
                });
                None
            }
            CaptureState::Done(r) => {
                let n = r.found.len();
                ui.horizontal_wrapped(|ui| {
                    if !what.is_empty() {
                        ui.weak(format!("{what}:"));
                    }
                    ui.strong(match n {
                        0 => "no signal found".to_owned(),
                        1 => "1 signal".to_owned(),
                        _ => format!("{n} signals"),
                    });
                    ui.weak(format!("captured at {} MHz", mhz(r.center)));
                });
                if (cx.snapshot.center - r.center).abs() > 1.0 && cx.snapshot.center > 0.0 {
                    ui.colored_label(
                        identifier_ui::AMBER,
                        format!(
                            "The radio moved since, to {} MHz: Tune goes to each signal's own frequency.",
                            mhz(cx.snapshot.center)
                        ),
                    );
                }
                Some(r)
            }
        }
    }
}

impl Panel for Identifier {
    fn id(&self) -> &'static str {
        "wide_identify"
    }
    fn title(&self) -> &str {
        "Signal identifier"
    }
    fn group(&self) -> PanelGroup {
        PanelGroup::Radio
    }
    fn window_size(&self) -> [f32; 2] {
        // the list's seven columns
        [640.0, 560.0]
    }

    fn attach(&mut self, engine: &mut EngineHost<'_>) {
        if engine.add_tap(Box::new(self.cap.tap())).is_none() {
            self.note = "the engine refused the identifier tap".into();
            self.note_bad = true;
        }
    }

    fn tick(&mut self, cx: &mut PanelCtx<'_>) {
        // Scan, Identify and Pick beside the spectrum, and its right-click menu
        if let Some(ask) = cx.identify {
            self.ask(ask, cx);
        }
        if self.shown_at.is_some_and(|t| t.elapsed() < MARK_HOLD) {
            cx.requests.id_mark = self.mark;
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        self.shown_at = Some(Instant::now());
        self.buttons(ui, cx);
        if !self.note.is_empty() {
            let colour = if self.note_bad {
                egui::Color32::LIGHT_RED
            } else {
                egui::Color32::LIGHT_GREEN
            };
            ui.colored_label(colour, &self.note);
        }
        let result = self.operation_ui(ui, cx);
        let mut act = None;
        self.mark = None;
        if let Some(r) = result {
            let rows = rows_of(&r);
            if self.shown_seq != Some(r.seq) {
                // a new result: the best signal is selected
                self.shown_seq = Some(r.seq);
                self.selected = identifier_ui::best_row(&rows);
            }
            act = identifier_ui::list_ui(ui, &rows, &mut self.selected);
            if let Some(row) = self.selected.and_then(|i| rows.get(i)) {
                self.mark = Some((row.rf - row.width_hz / 2.0, row.rf + row.width_hz / 2.0));
                ui.separator();
                let running = cx.snapshot.running;
                if let Some(a) = identifier_ui::detail_ui(ui, row, rows.len() == 1, running) {
                    act = Some(a);
                }
            }
            if let Some(Act::Retry(i)) = act {
                if let Some(row) = rows.get(i) {
                    self.retry(row, cx);
                }
                act = None;
            }
        }
        self.apply(act, cx);
        ui.separator();
        self.transponders_ui(ui, cx);
    }

    fn save(&self) -> Option<String> {
        Some(format!("{} {}", self.seconds, self.tp_min_rs))
    }

    fn load(&mut self, saved: &str) {
        let mut it = saved.split_whitespace().map(|s| s.parse::<f64>().ok());
        if let Some(Some(s)) = it.next()
            && (0.0..=4.0).contains(&s)
        {
            self.seconds = s;
        }
        if let Some(Some(r)) = it.next()
            && (10e3..=50e6).contains(&r)
        {
            self.tp_min_rs = r;
        }
    }
}

impl Identifier {
    /// Do what a button of the results asked for.
    fn apply(&mut self, act: Option<Act>, cx: &mut PanelCtx<'_>) {
        match act {
            Some(Act::Tune(rf, mode)) => {
                // the frequency itself, not the offset in the capture: the
                // radio may have been retuned since
                let off = rf - cx.center;
                if off.abs() <= 0.45 * cx.snapshot.sample_rate.max(1.0) {
                    cx.tune(None, Some(off));
                } else {
                    cx.tune(Some(rf), Some(0.0));
                }
                self.note_bad = false;
                self.note = match mode {
                    Some(m) => {
                        cx.set_mode(m);
                        cx.start_receiver();
                        format!("Decoding {} MHz as {}.", mhz(rf), registry::name(m))
                    }
                    None => format!("Tuned to {} MHz.", mhz(rf)),
                };
            }
            Some(Act::Wide(spec)) => {
                let text = format!("{} MHz as {}", mhz(spec.freq_hz), registry::name(spec.mode));
                match self.wide.add(spec) {
                    Ok(_) => {
                        self.note_bad = false;
                        self.note = format!("Added {text} to the wide receivers.");
                        cx.open_panel("wide_receivers");
                    }
                    Err(e) => {
                        self.note_bad = true;
                        self.note = format!("Could not add {text}: {e}");
                    }
                }
            }
            Some(Act::Retry(_)) | None => {}
        }
    }

    /// The transponders (from the engine's spectrum: cheap, on the UI thread).
    fn transponders_ui(&mut self, ui: &mut Ui, cx: &PanelCtx<'_>) {
        let snap = cx.snapshot;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Find transponders").clicked() {
                let p = TransponderParams {
                    min_rs_hz: self.tp_min_rs,
                    ..TransponderParams::default()
                };
                self.tps = Some(detect_transponders(&snap.spectrum, snap.sample_rate, &p));
            }
            ui.label("narrowest");
            ui.add(
                egui::DragValue::new(&mut self.tp_min_rs)
                    .range(10e3..=50e6)
                    .speed(1e4)
                    .suffix(" Bd"),
            );
        });
        if let Some(t) = &self.tps {
            if t.is_empty() {
                ui.label("No transponder in the spectrum.");
            }
            egui::Grid::new("wide-tp-grid")
                .striped(true)
                .show(ui, |ui| {
                    for h in ["MHz", "Symbol rate", "Width", "Roll-off", "SNR"] {
                        ui.strong(h);
                    }
                    ui.end_row();
                    for x in t {
                        ui.monospace(mhz(snap.center + x.center_hz));
                        ui.monospace(sigid::rate_text(x.rs_hz));
                        ui.monospace(sigid::hz_text(x.bw_hz));
                        ui.monospace(if x.roll_off > 0.0 {
                            format!("{:.2}", x.roll_off)
                        } else {
                            "-".into()
                        });
                        ui.monospace(format!(
                            "{:.1} dB{}",
                            x.snr_db,
                            if x.clipped { " (edge)" } else { "" }
                        ));
                        ui.end_row();
                    }
                });
        }
    }
}
