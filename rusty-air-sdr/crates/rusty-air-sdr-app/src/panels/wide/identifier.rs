// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The signal identifier.

use super::*;
use rusty_air_sdr_engine::Snapshot;
use std::time::SystemTime;

pub(super) struct Identifier {
    wide: Rc<Wide>,
    pub(super) cap: Capture,
    seconds: f64,
    tps: Option<Vec<Transponder>>,
    tp_min_rs: f64,
    note: String,
    /// The note is an error (red), not a confirmation.
    note_bad: bool,
    /// The last request (job and the RF centre it is from), for Try again.
    last: Option<(Job, Option<f64>)>,
}

/// Why the capture buttons are off.
const STOPPED: &str = "Start the radio or a recording first: the identifier needs live samples";

/// What a button of the results asks for.
enum Act {
    /// Tune the main receiver to this frequency (Hz); with a mode: set
    /// it and start decoding.
    Tune(f64, Option<ModeId>),
    /// A channel of the wide receivers.
    Wide(ChannelSpec),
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
            last: None,
        }
    }

    /// Start a capture of `job` (frequencies from `rf_ref`, the radio's
    /// centre of the samples).
    fn ask(&mut self, job: Job, rf_ref: Option<f64>) {
        self.last = Some((job, rf_ref));
        self.note.clear();
        self.cap.start(job, self.seconds, rf_ref);
    }
}

/// The radio's centre of the engine's samples (none: not known yet).
fn engine_center(snap: &Snapshot) -> Option<f64> {
    (snap.center.is_finite() && snap.center > 0.0).then_some(snap.center)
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

    fn attach(&mut self, engine: &mut EngineHost<'_>) {
        if engine.add_tap(Box::new(self.cap.tap())).is_none() {
            self.note = "the engine refused the identifier tap".into();
            self.note_bad = true;
        }
    }

    fn tick(&mut self, cx: &mut PanelCtx<'_>) {
        // a request that gets no samples ends (timed out) even with the window closed
        let _ = self.cap.state();
        // "Identify signal" of the spectrum's right-click menu (radio frequencies)
        if let Some((lo, hi)) = cx.identify {
            match engine_center(cx.snapshot).filter(|_| cx.snapshot.running) {
                Some(c) => self.ask(
                    Job::One {
                        lo_hz: lo - c,
                        hi_hz: hi - c,
                    },
                    Some(c),
                ),
                None => {
                    self.note = format!("{STOPPED}.");
                    self.note_bad = true;
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        let snap = cx.snapshot;
        if let Some(area) = crate::widgets::sheet::area(ui.ctx()) {
            // the phone's sheet: finger-sized buttons, text wrapped at the screen
            ui.spacing_mut().interact_size.y = crate::widgets::phone_bar::TOUCH_H;
            ui.spacing_mut().button_padding.y = 12.0;
            ui.set_max_width(crate::widgets::sheet::content_size(area).x - 34.0);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        }
        let running = snap.running;
        let center = engine_center(snap);
        let mode_width = registry::info(cx.mode).map_or(25e3, |i| i.bandwidth.abs().max(1e3));
        ui.horizontal_wrapped(|ui| {
            let button = |ui: &mut Ui, text: &str, tip: &str| {
                ui.add_enabled(running, egui::Button::new(text))
                    .on_hover_text(tip)
                    .on_disabled_hover_text(STOPPED)
                    .clicked()
            };
            if button(ui, "Strongest signal", "The strongest signal of the span") {
                self.ask(
                    Job::One {
                        lo_hz: 0.0,
                        hi_hz: 0.0,
                    },
                    center,
                );
            }
            if button(
                ui,
                "Tuned channel",
                "The signal the main receiver is tuned to, whatever mode is set",
            ) {
                // the offset is from the centre of the engine's samples
                self.ask(
                    Job::At {
                        hz: snap.offset,
                        width_hz: mode_width,
                    },
                    center,
                );
            }
            if button(ui, "All signals", "Every signal of the span, at most 12") {
                self.ask(Job::All { max_n: 12 }, center);
            }
            ui.label("seconds");
            ui.add(
                egui::DragValue::new(&mut self.seconds)
                    .range(0.0..=4.0)
                    .speed(0.05)
                    .max_decimals(2)
                    .custom_formatter(|v, _| {
                        if v <= 0.0 {
                            "auto".into()
                        } else {
                            format!("{v:.2}")
                        }
                    }),
            )
            .on_hover_text("auto: 2 s at low rates, less at high rates");
        });
        if snap.sample_rate > 0.0 {
            ui.weak(duration_text(self.seconds, snap.sample_rate, mode_width));
        }
        if !self.note.is_empty() {
            let colour = if self.note_bad {
                egui::Color32::LIGHT_RED
            } else {
                egui::Color32::LIGHT_GREEN
            };
            ui.colored_label(colour, &self.note);
        }
        let mut act = None;
        match self.cap.state() {
            CaptureState::Idle if !running => {
                ui.label(format!("{STOPPED}."));
            }
            CaptureState::Idle => {
                ui.label("Pick what to identify, or switch Identify on over the spectrum and click a signal.");
            }
            CaptureState::Collecting(p) => {
                ui.add(egui::ProgressBar::new(p).text("collecting samples"));
                if ui.button("Cancel").clicked() {
                    self.cap.cancel();
                }
            }
            CaptureState::Working => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("measuring it and trying the decoders that fit");
                });
                if ui.button("Cancel").clicked() {
                    self.cap.cancel();
                }
            }
            CaptureState::Failed(f) => {
                ui.colored_label(egui::Color32::LIGHT_RED, f.text());
                if let Some((job, rf)) = self.last
                    && ui
                        .add_enabled(running, egui::Button::new("Try again"))
                        .on_disabled_hover_text(STOPPED)
                        .clicked()
                {
                    self.ask(job, rf);
                }
            }
            CaptureState::Done(r) => {
                ui.weak(capture_text(&r));
                if r.found.is_empty() {
                    ui.label("No signal above the noise floor.");
                }
                let single = r.found.len() == 1;
                egui::ScrollArea::vertical()
                    .id_salt("wide-id-results")
                    .max_height(420.0)
                    .show(ui, |ui| {
                        for (i, (reg, res)) in r.found.iter().enumerate() {
                            if i > 0 {
                                ui.separator();
                            }
                            // a rejected measurement has no centre of its own: the region's
                            let at = if res.f.valid {
                                res.f.centre_hz
                            } else {
                                0.5 * (reg.lo_hz + reg.hi_hz)
                            };
                            if let Some(a) = result_ui(ui, i, r.center + at, reg, res, single) {
                                act = Some(a);
                            }
                        }
                    });
            }
        }
        match act {
            Some(Act::Tune(rf, mode)) => {
                // the frequency itself, not the offset in the capture: the
                // radio may have been retuned since
                let off = rf - cx.center;
                if off.abs() <= 0.45 * snap.sample_rate.max(1.0) {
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
            None => {}
        }
        ui.separator();
        // ---- transponders (from the engine's spectrum: cheap, on the UI thread)
        ui.horizontal(|ui| {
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

/// How long a capture will be at `rate`: one signal (cut out of the span
/// while collecting) and every signal (the whole span, held to the memory
/// budget).
fn duration_text(seconds: f64, rate: f64, width_hz: f64) -> String {
    let (want, one, _) = plan_seconds(&Job::At { hz: 0.0, width_hz }, seconds, rate);
    let (_, all, _) = plan_seconds(&Job::All { max_n: 12 }, seconds, rate);
    let asked = if seconds > 0.0 {
        format!("{want:.2} s")
    } else {
        format!("auto = {want:.2} s")
    };
    let mut t = format!("{asked}: one signal gets {one:.2} s");
    if all + 1e-3 < want {
        t += &format!(
            ", all signals only {all:.2} s at {} (memory limit)",
            sigid::rate_text(rate).replace("Bd", "S/s")
        );
    }
    t
}

/// What was captured, where and when.
fn capture_text(r: &CaptureResult) -> String {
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

/// How sure, as a bar with the percentage in it.
fn confidence_bar(ui: &mut Ui, p: f64) {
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
            .desired_width(70.0)
            .fill(colour)
            .text(format!("{:.0} %", p * 100.0)),
    )
    .on_hover_text("How sure the identifier is that this is the signal");
}

/// One identified signal: the answer, how sure, the candidates with their
/// buttons, and the reasons.
fn result_ui(
    ui: &mut Ui,
    i: usize,
    rf: f64,
    reg: &sigid::Region,
    res: &sigid::IdResult,
    open: bool,
) -> Option<Act> {
    let mut act = None;
    let colour = match res.verdict {
        Verdict::Likely => egui::Color32::LIGHT_GREEN,
        Verdict::Ambiguous => egui::Color32::YELLOW,
        Verdict::Unknown => ui.visuals().text_color(),
    };
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(colour, format!("{} MHz: {}", mhz(rf), res.headline));
        if res.f.valid
            && ui
                .small_button("Tune")
                .on_hover_text("Tune the main receiver to this signal; the mode stays")
                .clicked()
        {
            act = Some(Act::Tune(rf, None));
        }
    });
    if !res.f.valid {
        return act;
    }
    if res.cands.is_empty() {
        ui.weak("No signal of the list has this modulation, rate and width.");
    }
    for (n, c) in res.cands.iter().take(3).enumerate() {
        ui.push_id((i, n), |ui| {
            ui.horizontal_wrapped(|ui| {
                confidence_bar(ui, c.confidence);
                ui.strong(&c.name);
                if c.decodes.is_some_and(|d| d > 0) {
                    ui.colored_label(egui::Color32::LIGHT_GREEN, "decoder reads it")
                        .on_hover_text("Its decoder read frames from the captured samples");
                }
                match c.mode {
                    Some(m) => {
                        if ui
                            .small_button("Decode")
                            .on_hover_text("Tune the main receiver to the signal, set this mode and start")
                            .clicked()
                        {
                            act = Some(Act::Tune(rf, Some(m)));
                        }
                        if ui
                            .small_button("Add wide channel")
                            .on_hover_text("Decode it beside the main receiver (the Wide receivers window)")
                            .clicked()
                        {
                            act = Some(Act::Wide(ChannelSpec::new(m, rf).named(&c.name)));
                        }
                    }
                    None => {
                        ui.weak("no decoder for it")
                            .on_hover_text("The identifier knows this signal, but the program has no mode that decodes it");
                    }
                }
            });
        });
    }
    egui::CollapsingHeader::new("Why")
        .id_salt(("wide-id-why", i))
        .default_open(open)
        .show(ui, |ui| {
            ui.label(format!(
                "region {:.1} .. {:.1} kHz, SNR {:.1} dB, {:.0} ms",
                reg.lo_hz / 1e3,
                reg.hi_hz / 1e3,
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
            if ui.small_button("Copy as text").clicked() {
                ui.ctx().copy_text(sigid::to_text(res));
            }
        });
    act
}
