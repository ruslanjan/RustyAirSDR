// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! `scan_panorama`: the Panorama tab of the Scan page. The radio hops over a
//! range wider than its sample rate (the scan tap of the Sweep,
//! `rusty_air_sdr_scan::fastscan::FastScanTap`, with a tap of its own) and
//! the page stitches the steps into one spectrum and a waterfall that
//! scrolls in time, so a band of tens or hundreds of MHz can be watched
//! almost live. Click: tune the receiver there.
//!
//! - `controls`: range, Start / Stop, the options and the status line.
//! - `draw`: the spectrum, the waterfall, the time labels and the mouse.
//!
//! The panorama never touches the gain or the amplifier: it uses the
//! radio as the Radio tab set it.

mod controls;
mod draw;
mod picture;
#[cfg(test)]
mod tests;

use super::super::{EngineHost, Panel, PanelCtx, PanelGroup};
use super::shared::Sh;
use crate::colormap::ColorMap;
use crate::widgets::waterfall::Waterfall;
use egui::Ui;
use rusty_air_sdr_core::SourceKind;
use rusty_air_sdr_scan::fastscan::{
    FastScanCmd, FastScanHandle, FastScanSnapshot, FastScanStart, NO_DB, ScanProfile, ScanSpeed, Traces, radio_for_source,
};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Which trace the spectrum and the waterfall show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(super) enum Trace {
    /// The newest look of each bin.
    #[default]
    Live,
    /// A running average of the looks.
    Average,
    /// The highest look since the start or the last Clear.
    Peak,
}

impl Trace {
    pub const ALL: [Trace; 3] = [Trace::Live, Trace::Average, Trace::Peak];
    pub fn name(self) -> &'static str {
        match self {
            Trace::Live => "Live",
            Trace::Average => "Average",
            Trace::Peak => "Peak hold",
        }
    }
    fn of(self, t: &Traces) -> &[f32] {
        match self {
            Trace::Live => &t.cur,
            Trace::Average => &t.avg,
            Trace::Peak => &t.max,
        }
    }
}

/// What the Panorama tab keeps between runs of the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Saved {
    /// MHz ranges ("430-440").
    pub bands: String,
    /// Width of a bin, kHz (0: from the width of the range).
    pub res_khz: f64,
    /// Samples per step, ms (0: the radio's shortest).
    pub dwell_ms: f64,
    /// Time after a retune before the samples count, ms (0: the radio's).
    pub settle_ms: f64,
    /// The middle part of each capture that is kept, % (0: the radio's).
    pub keep_pct: f64,
    /// Walk strategy: steps in a new random order each pass
    /// ("Stochastic"), else low to high ("Progressive").
    pub random: bool,
    /// Partitioning: each visit of a step at a new random tuning that
    /// still holds it ("Continuous"), else always at its centre
    /// ("Discrete").
    pub continuous: bool,
    /// Scan everything the radio can tune, not `bands`.
    pub full_range: bool,
    /// The band plan drawn over the spectrum (its id; empty: none).
    pub bandplan: String,
    /// Seconds between two waterfall lines (0: a quarter of a pass,
    /// 0.1 to 5 s).
    pub line_s: f64,
    pub colors: ColorMap,
    /// The colours start this far under the noise floor of a line ...
    pub below_db: f32,
    /// ... and span this many dB.
    pub span_db: f32,
    pub trace: Trace,
}

impl Default for Saved {
    fn default() -> Self {
        Saved {
            bands: "430-440".into(),
            res_khz: 0.0,
            dwell_ms: 0.0,
            settle_ms: 0.0,
            keep_pct: 0.0,
            random: true,
            continuous: true,
            full_range: false,
            bandplan: String::new(),
            line_s: 0.0,
            colors: ColorMap::Turbo,
            below_db: 0.0,
            span_db: 40.0,
            trace: Trace::Live,
        }
    }
}

impl Saved {
    /// The radio's own part of a capture (%) when the part set by hand is
    /// wider: the steps then reach the roll-off of the radio's filter.
    pub(super) fn keep_over_own(&self, source: Option<&SourceKind>, mode: rusty_air_sdr_core::ModeId) -> Option<f64> {
        let own = radio_for_source(source.unwrap_or(&SourceKind::TestSignal(mode))).usable_frac * 100.0;
        (self.keep_pct > own + 0.5).then_some(own)
    }
}

/// Bins across the range when the resolution is automatic.
const AUTO_BINS: f64 = 4000.0;
/// The time of a pass that the automatic dwell aims at: long enough for
/// several FFTs a step on a small range, so its waterfall is not speckle.
const AUTO_PASS_S: f64 = 0.25;
/// The longest automatic dwell of a step.
const AUTO_DWELL_MAX_S: f64 = 0.02;

/// How long a tune waits for the scan to tune back before it goes on.
const TUNE_WAIT: Duration = Duration::from_millis(1500);
/// How long a start waits for the receiver to run.
const START_WAIT: Duration = Duration::from_secs(10);

/// The bin width (kHz) for `span_hz` when `res_khz` is 0 (automatic):
/// about [`AUTO_BINS`] bins over the range, 0.5 to 500 kHz.
pub(super) fn auto_res_khz(res_khz: f64, span_hz: f64) -> f64 {
    if res_khz > 0.0 { res_khz } else { (span_hz / AUTO_BINS / 1e3).clamp(0.5, 500.0) }
}

/// The automatic dwell (s) of a step: about [`AUTO_PASS_S`] a pass over
/// `span_hz` with steps of `step_hz` and `settle_s` after each retune,
/// at most [`AUTO_DWELL_MAX_S`]; 0 when the radio's shortest is enough.
pub(super) fn auto_dwell_s(span_hz: f64, step_hz: f64, settle_s: f64) -> f64 {
    if step_hz <= 0.0 || span_hz <= 0.0 {
        return 0.0;
    }
    let hops = (span_hz / step_hz).ceil().max(1.0);
    (AUTO_PASS_S / hops - settle_s).clamp(0.0, AUTO_DWELL_MAX_S)
}

/// The automatic line time: a quarter of a pass, 0.1 to 5 s.
pub(super) fn auto_line_s(line_s: f64, pass_s: f64) -> f64 {
    if line_s > 0.0 { line_s } else { (pass_s / 4.0).clamp(0.1, 5.0) }
}

pub(super) struct PanoPanel {
    sh: Sh,
    pub(super) saved: Saved,
    handle: Option<FastScanHandle>,
    pub(super) snap: FastScanSnapshot,
    /// The MHz range shown; None: the whole range.
    pub(super) view: Option<(f64, f64)>,
    pub(super) wf: Waterfall,
    /// The wall time of each waterfall line, newest first.
    pub(super) times: VecDeque<f64>,
    /// When the last line was added, and the traces it came from.
    last_line: Option<(Instant, u64)>,
    /// The range of the lines in the waterfall (start, bins).
    wf_range: Option<(f64, usize)>,
    lines: u64,
    pub(super) msg: String,
    /// The frequency (Hz) that a click or a tap marked: its level shows,
    /// and Tune here tunes the receiver there.
    pub(super) marker: Option<f64>,
    /// Scan this view: start again once the stop is through.
    pub(super) restart: bool,
    pending_tune: Option<(f64, Instant)>,
    pending_start: Option<(FastScanStart, Instant)>,
    /// The LNB / converter as edited here, and the radio's as last seen.
    pub(super) conv: rusty_air_sdr_core::Converter,
    pub(super) conv_seen: Option<rusty_air_sdr_core::Converter>,
    /// The last gain by hand (for Radio AGC off), and the slider being
    /// dragged (stage key, "" for the one gain) with its value.
    pub(super) gain_manual: Option<f32>,
    pub(super) gain_drag: Option<(String, f32)>,
    /// The band plans (loaded when first needed).
    plans: Option<std::rc::Rc<Vec<rusty_air_sdr_store::bandplan::Plan>>>,
}

impl PanoPanel {
    pub(in crate::panels::scan) fn new(sh: Sh) -> Self {
        PanoPanel {
            sh,
            saved: Saved::default(),
            handle: None,
            snap: FastScanSnapshot::default(),
            view: None,
            wf: Waterfall::default(),
            times: VecDeque::new(),
            last_line: None,
            wf_range: None,
            lines: 0,
            msg: String::new(),
            marker: None,
            restart: false,
            pending_tune: None,
            pending_start: None,
            conv: Default::default(),
            conv_seen: None,
            gain_manual: None,
            gain_drag: None,
            plans: None,
        }
    }

    /// The built-in band plans and the user's (Data > Band plans).
    pub(super) fn plans(&mut self) -> std::rc::Rc<Vec<rusty_air_sdr_store::bandplan::Plan>> {
        self.plans
            .get_or_insert_with(|| {
                let dir = rusty_air_sdr_store::default_root().join("bandplans");
                std::rc::Rc::new(rusty_air_sdr_store::bandplan::Registry::with_user_dir(&dir).plans().to_vec())
            })
            .clone()
    }

    /// Tests: give the band plans in place of the files.
    #[cfg(test)]
    pub(super) fn set_plans(&mut self, plans: Vec<rusty_air_sdr_store::bandplan::Plan>) {
        self.plans = Some(std::rc::Rc::new(plans));
    }

    /// The waterfall as a picture: one pixel a column of the history, one
    /// row a line (newest on top), in the colours and levels on the screen.
    pub(super) fn waterfall_image(&self) -> Option<egui::ColorImage> {
        let rows = self.times.len();
        let w = self.wf.width();
        if rows == 0 || w < 2 {
            return None;
        }
        let levels = crate::widgets::waterfall::WfLevels::PerRow { below: self.saved.below_db, span: self.saved.span_db };
        let lut: [egui::Color32; 256] = self.saved.colors.lut();
        let mut px = Vec::with_capacity(rows * w);
        for row in self.wf.history(rows) {
            let (lo, hi) = levels.for_row(row);
            px.extend(row.iter().map(|&db| lut[(crate::colormap::level(db, lo, hi) * 255.0) as usize]));
        }
        let h = px.len() / w;
        px.truncate(h * w);
        (h > 0).then(|| egui::ColorImage::new([w, h], px))
    }

    pub(super) fn running(&self) -> bool {
        self.snap.running || self.pending_start.is_some()
    }

    /// The scan settings of the panorama: no hit naming or recording, the
    /// resolution from the width of the range, the order and the kept part
    /// of each capture as set. `rate`: the source's sample rate now (0:
    /// not known, the radio family's).
    pub(super) fn start_of(&self, source: Option<&SourceKind>, mode: rusty_air_sdr_core::ModeId, rate: f64, whole: bool) -> FastScanStart {
        let fallback = SourceKind::TestSignal(mode);
        let radio = radio_for_source(source.unwrap_or(&fallback));
        let keep = if self.saved.keep_pct > 0.0 { self.saved.keep_pct / 100.0 } else { radio.usable_frac };
        let step_hz = if rate > 0.0 { rate } else { radio.rate_hz } * keep;
        let settle = if self.saved.settle_ms > 0.0 { self.saved.settle_ms / 1e3 } else { radio.settle_s };
        let mut s = if whole {
            FastScanStart::whole_span(radio)
        } else {
            FastScanStart::new(ScanProfile { name: "Panorama".into(), bands: self.saved.bands.clone(), ..ScanProfile::default() }, radio)
        };
        let span = rusty_air_sdr_scan::fastscan::span_of(&rusty_air_sdr_scan::fastscan::parse_ranges(&s.profile.bands, 6.25))
            .map_or(0.0, |r| r.width());
        s.profile.step_khz = auto_res_khz(self.saved.res_khz, span);
        let dwell_ms = if self.saved.dwell_ms > 0.0 { self.saved.dwell_ms } else { auto_dwell_s(span, step_hz, settle) * 1e3 };
        s.profile.dwell_ms = dwell_ms.max(0.5);
        s.auto_params = false;
        s.speed = if dwell_ms > 0.0 { ScanSpeed::Normal } else { ScanSpeed::Fast };
        s.settle_s = (self.saved.settle_ms > 0.0).then_some(self.saved.settle_ms / 1e3);
        s.keep_frac = (self.saved.keep_pct > 0.0).then_some(self.saved.keep_pct / 100.0);
        s.shuffle = self.saved.random;
        s.continuous = self.saved.continuous;
        s
    }

    pub(super) fn start(&mut self, cx: &mut PanelCtx<'_>, whole: bool) {
        if self.sh.get().sweeping {
            self.msg = "The Sweep range tab is sweeping: stop it first (both would retune the radio).".into();
            return;
        }
        let whole = whole || self.saved.full_range;
        let s = self.start_of(cx.source, cx.mode, cx.snapshot.sample_rate, whole);
        if rusty_air_sdr_scan::fastscan::parse_ranges(&s.profile.bands, 6.25).is_empty() {
            self.msg = "No range: type one in MHz, for example 430-440.".into();
            return;
        }
        if whole {
            // the range of the radio shows in the range box
            self.saved.bands = s.profile.bands.clone();
        }
        self.msg.clear();
        self.view = None;
        self.marker = None;
        self.clear_waterfall();
        match &self.handle {
            Some(h) if cx.snapshot.running => {
                if !h.start(s) {
                    self.msg = "The panorama is busy: try again.".into();
                }
            }
            _ => {
                cx.start_receiver();
                self.pending_start = Some((s, Instant::now()));
            }
        }
    }

    pub(super) fn stop(&mut self) {
        self.pending_start = None;
        self.send(FastScanCmd::Stop);
    }

    pub(super) fn send(&mut self, c: FastScanCmd) {
        match &self.handle {
            Some(h) if h.send(c) => {}
            Some(_) => self.msg = "The panorama is busy: try again.".into(),
            None => self.msg = "The engine is not running: start it first.".into(),
        }
    }

    /// Stop the panorama (it tunes back), then tune the receiver to `hz`.
    pub(super) fn tune(&mut self, cx: &mut PanelCtx<'_>, hz: f64) {
        self.msg = format!("Tuned to {:.4} MHz: the RX tab plays it.", hz / 1e6);
        self.marker = None;
        if self.snap.running {
            self.stop();
            self.pending_tune = Some((hz, Instant::now()));
        } else {
            cx.tune(Some(hz), Some(0.0));
        }
    }

    pub(super) fn clear_waterfall(&mut self) {
        self.wf.clear();
        self.times.clear();
        self.last_line = None;
        self.wf_range = None;
    }

    /// A new waterfall line from the traces when the line time has passed
    /// and the scan measured something since the last one.
    fn feed_waterfall(&mut self, now_wall: f64) {
        let Some(t) = self.snap.traces.clone().filter(|t| t.bins() > 1) else { return };
        // the first line once the first pass is done: before, most of the
        // range has no value yet
        if !self.snap.running || (self.snap.pass < 2 && self.snap.stats.pass_s <= 0.0) {
            return;
        }
        let range = (t.start_hz, t.bins());
        if self.wf_range != Some(range) {
            self.clear_waterfall();
            self.wf_range = Some(range);
        }
        let due = match self.last_line {
            Some((at, seq)) => seq != t.seq && at.elapsed().as_secs_f64() >= auto_line_s(self.saved.line_s, self.snap.stats.pass_s),
            None => true,
        };
        if !due {
            return;
        }
        let row: Vec<f32> =
            self.saved.trace.of(&t).iter().zip(&t.mask).map(|(&v, &m)| if v <= NO_DB || m { f32::NAN } else { v }).collect();
        self.lines += 1;
        if self.wf.feed(&row, self.lines, None) {
            self.times.push_front(now_wall);
            self.times.truncate(crate::widgets::waterfall::MAX_ROWS);
        }
        self.last_line = Some((Instant::now(), t.seq));
    }
}

impl Panel for PanoPanel {
    fn id(&self) -> &'static str {
        "scan_panorama"
    }
    fn title(&self) -> &str {
        "Panorama"
    }
    fn group(&self) -> PanelGroup {
        PanelGroup::Scan
    }
    fn attach(&mut self, engine: &mut EngineHost<'_>) {
        let (tap, h) = rusty_air_sdr_scan::fastscan::FastScanTap::new();
        self.handle = engine.add_tap(Box::new(tap)).map(|_| h);
        self.snap = FastScanSnapshot::default();
    }
    fn stop_all(&mut self) {
        if self.running() {
            self.stop();
        }
    }
    fn tick(&mut self, cx: &mut PanelCtx<'_>) {
        if let Some(h) = &self.handle {
            self.snap = h.snapshot();
            // the events (hits) are the Sweep's business: drop them
            let _ = h.take_events(4096);
        }
        self.sh.get().panorama = self.running();
        self.feed_waterfall(rusty_air_sdr_scan::util::wall_now());
        if let Some((_, since)) = &self.pending_start {
            if self.sh.get().sweeping {
                // the Sweep started while the receiver came up
                self.pending_start = None;
                self.msg = "The Sweep range tab is sweeping: stop it first (both would retune the radio).".into();
            } else if cx.snapshot.running && self.handle.is_some() {
                if let (Some((s, _)), Some(h)) = (self.pending_start.take(), &self.handle)
                    && !h.start(s)
                {
                    self.msg = "The panorama is busy: try again.".into();
                }
            } else if since.elapsed() > START_WAIT {
                self.pending_start = None;
                self.msg = "The receiver did not start: check the radio on the RX tab.".into();
            }
        }
        if self.restart && !self.snap.running {
            self.restart = false;
            self.start(cx, false);
        }
        // a tune waits until the scan has tuned back, so the tune is the last
        if let Some((hz, since)) = self.pending_tune {
            let back = self.snap.restored_center.is_none_or(|c| (cx.snapshot.center - c).abs() < 1.0);
            if (!self.snap.running && back) || since.elapsed() > TUNE_WAIT {
                self.pending_tune = None;
                cx.tune(Some(hz), Some(0.0));
            }
        }
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        if controls::phone(ui) {
            // a phone: the page scrolls, so the options never push the
            // plots (or themselves) under the bottom tabs
            egui::ScrollArea::vertical().id_salt("pano-phone").auto_shrink([false, false]).show(ui, |ui| {
                self.controls_ui(ui, cx);
                self.draw_ui(ui, cx);
            });
        } else {
            self.controls_ui(ui, cx);
            self.draw_ui(ui, cx);
        }
    }
    fn save(&self) -> Option<String> {
        serde_json::to_string(&self.saved).ok()
    }
    fn load(&mut self, saved: &str) {
        if let Ok(s) = serde_json::from_str::<Saved>(saved) {
            self.saved = s;
        }
    }
}
