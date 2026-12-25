// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! `scan_fastscan`: the Sweep tab of the Scan page (C++
//! `app/scan/fast_scan_ui.cpp`). The radio is retuned step by step over a
//! range ("390-600" MHz, or the radio's whole span) by the engine tap
//! `rusty_air_sdr_scan::fastscan::FastScanTap`. The page shows the traces of the
//! whole range, the coverage of the pass and the channels found.
//!
//! - `controls`: the row of buttons, the Advanced section, the status line.
//! - `plot`: the trace plot and the coverage plot (click: tune, wheel:
//!   zoom, drag: pan, Ctrl+drag: pick a range).
//! - `table`: the channel list with Tune, Save, Lock, Prio and x.
//! - `fw`: the HackRF firmware sweep (the scan tap of its own thread).

mod controls;
mod extras;
mod fw;
mod hitmode;
pub(super) mod plot;
mod table;

use super::super::{EngineHost, NewMemory, Panel, PanelCtx, PanelGroup};
use super::shared::Sh;
use egui::Ui;
use rusty_air_sdr_core::SourceKind;
use rusty_air_sdr_wide::sigid::RadioInfo;
use rusty_air_sdr_scan::fastscan::{
    FastScanCmd, FastScanEvent, FastScanHandle, FastScanSnapshot, FastScanStart, Hit, ParkConfig, ScanProfile, ScanSpeed, radio_for_source,
};
use rusty_air_sdr_scan::hitlog::HitRecord;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// What the Sweep tab keeps between runs of the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Saved {
    pub profile: ScanProfile,
    /// The user's presets.
    pub presets: Vec<ScanProfile>,
    /// Wide spans get the step and dwell that suit the radio.
    pub auto_params: bool,
    /// Hide the rows that are not confirmed (spurs, images, one look).
    pub reliable_only: bool,
    /// Use the dwell of the profile (else the radio's shortest).
    pub normal_speed: bool,
    /// Settle time after a retune, ms (0: the radio's).
    pub settle_ms: f64,
    pub show_cur: bool,
    pub show_avg: bool,
    pub show_max: bool,
    pub show_min: bool,
    pub show_floor: bool,
    /// "name new signals": stay on a new signal for a moment and name it.
    pub identify: bool,
    /// "record hits": the channel of each hit to an IQ file.
    pub record_hits: bool,
    pub record_khz: f64,
    /// "HackRF firmware sweep": the firmware of a HackRF tunes.
    pub fw_sweep: bool,
    /// Start the sweep as soon as the receiver runs (`--sweep`; not saved).
    #[serde(skip_serializing)]
    pub start_on_load: bool,
}

impl Default for Saved {
    fn default() -> Self {
        Saved {
            profile: ScanProfile { name: "Custom".into(), bands: "390-600".into(), ..ScanProfile::default() },
            presets: Vec::new(),
            auto_params: true,
            reliable_only: true,
            normal_speed: false,
            settle_ms: 0.0,
            show_cur: false,
            show_avg: true,
            show_max: true,
            show_min: true,
            show_floor: false,
            identify: false,
            record_hits: false,
            record_khz: 25.0,
            fw_sweep: true,
            start_on_load: false,
        }
    }
}

/// How long a tune waits for the scan to tune back before it goes on.
const TUNE_WAIT: Duration = Duration::from_millis(1500);
/// How long a start waits for the receiver to run.
const START_WAIT: Duration = Duration::from_secs(10);

pub(super) struct FastPanel {
    sh: Sh,
    pub(super) saved: Saved,
    handle: Option<FastScanHandle>,
    /// The latest snapshot of the tap.
    pub(super) snap: FastScanSnapshot,
    /// The view of the plots (MHz); None: the whole range.
    pub(super) view: plot::View,
    /// The selected channel (hit id).
    pub(super) selected: Option<u64>,
    /// A message for the user (amber).
    pub(super) msg: String,
    /// A tune that waits for the scan to stop (Hz, mode, since).
    pending_tune: Option<(f64, String, Instant)>,
    /// A start that waits for the receiver.
    pending_start: Option<(FastScanStart, Instant)>,
    /// The name field of "Save preset".
    pub(super) preset_name: String,
    /// "name new signals" and "record hits".
    pub(super) extras: extras::Extras,
    /// The firmware sweep that runs.
    fw: Option<fw::FwRun>,
    /// The user's memories: a memory on a channel gives it its mode.
    memories: hitmode::Memories,
    /// The centre and offset when the sweep started: the radio goes back
    /// there at Stop (the banner and the status bar say it).
    pub(super) return_to: Option<(f64, f64)>,
}

impl FastPanel {
    pub(in crate::panels::scan) fn new(sh: Sh) -> Self {
        FastPanel {
            sh,
            saved: Saved::default(),
            handle: None,
            snap: FastScanSnapshot::default(),
            view: plot::View::default(),
            selected: None,
            msg: String::new(),
            pending_tune: None,
            pending_start: None,
            preset_name: String::new(),
            extras: extras::Extras::default(),
            fw: None,
            memories: hitmode::Memories::default(),
            return_to: None,
        }
    }

    pub(super) fn running(&self) -> bool {
        self.snap.running || self.pending_start.is_some() || self.fw.is_some()
    }

    /// The handle of the scan that runs: the firmware sweep, else the tap
    /// of the engine.
    fn active(&self) -> Option<&FastScanHandle> {
        self.fw.as_ref().map(|f| &f.handle).or(self.handle.as_ref())
    }

    fn send(&mut self, c: FastScanCmd) {
        match self.active() {
            Some(h) => {
                if !h.send(c) {
                    self.msg = "The sweep is busy: try again.".into();
                }
            }
            None => self.msg = "The engine is not running: start it first.".into(),
        }
    }

    /// The settings of a scan of the profile (or of the radio's whole span).
    pub(super) fn start_of(&self, cx: &PanelCtx<'_>, whole: bool) -> FastScanStart {
        let fallback = SourceKind::TestSignal(cx.mode);
        let radio = radio_for_source(cx.source.unwrap_or(&fallback));
        let mut s = if whole { FastScanStart::whole_span(radio) } else { FastScanStart::new(self.saved.profile.clone(), radio) };
        s.auto_params = self.saved.auto_params;
        s.speed = if self.saved.normal_speed { ScanSpeed::Normal } else { ScanSpeed::Fast };
        s.settle_s = (self.saved.settle_ms > 0.0).then_some(self.saved.settle_ms / 1e3);
        s.park = ParkConfig { identify: self.saved.identify, record: self.saved.record_hits, record_khz: self.saved.record_khz, ..ParkConfig::default() };
        s
    }

    /// Start a scan: at once when the receiver runs, else start it first.
    pub(super) fn start(&mut self, cx: &mut PanelCtx<'_>, s: FastScanStart) {
        if rusty_air_sdr_scan::fastscan::parse_ranges(&s.profile.bands, 12.5).is_empty() {
            self.msg = "No band: type ranges in MHz, for example 118-137.".into();
            return;
        }
        if self.sh.get().panorama {
            self.msg = "The Panorama tab is running: stop it first (both would retune the radio).".into();
            return;
        }
        self.msg.clear();
        self.view = plot::View::default();
        self.selected = None;
        // which clock spurs the radio can show
        self.extras.radio = cx.source.map(RadioInfo::of_source).unwrap_or_default();
        if !self.running() {
            self.return_to = Some((cx.center, cx.offset));
        }
        if self.fw.is_some() {
            self.msg = "The firmware sweep runs: stop it first.".into();
            return;
        }
        self.extras.reset_identification();
        if self.start_fw(cx, &s) {
            return;
        }
        if cx.snapshot.running && self.handle.is_some() {
            if let Some(h) = &self.handle {
                h.start(s);
            }
        } else {
            cx.start_receiver();
            self.pending_start = Some((s, Instant::now()));
        }
    }

    pub(super) fn stop(&mut self) {
        self.pending_start = None;
        if let Some(f) = &self.fw {
            f.cancel();
        }
        self.send(FastScanCmd::Stop);
    }

    /// The one mode of the channel `hit` at `hz` (Type column `hint`), for
    /// every action on it: the user's memory there, else the mode the
    /// identifier found for this hit, else a guess ([`hitmode::decide`]).
    pub(super) fn mode_at(&self, hit: Option<u64>, hz: f64, hint: &str) -> hitmode::HitMode {
        hitmode::decide(hz, hint, hit.and_then(|h| self.extras.label(h)), self.memories.list())
    }

    /// The Type column of the channel nearest `hz` (within the memory reach).
    fn hint_at(&self, hz: f64) -> String {
        self.snap
            .channels
            .iter()
            .filter(|c| (c.hit.freq_hz - hz).abs() <= hitmode::MEMORY_REACH_HZ)
            .min_by(|a, b| (a.hit.freq_hz - hz).abs().total_cmp(&(b.hit.freq_hz - hz).abs()))
            .map(|c| c.hint.clone())
            .unwrap_or_default()
    }

    /// Stop the scan, then tune to `hz` in the channel's mode.
    /// `hint`: the Type column of the channel ("digital", "NFM"...), or
    /// empty when there is none. `hit`: the channel, whose mode the
    /// identifier may have found.
    pub(super) fn tune(&mut self, cx: &mut PanelCtx<'_>, hz: f64, hint: &str, hit: Option<u64>) {
        let mode = self.mode_at(hit, hz, hint).id.to_owned();
        if self.snap.running {
            self.stop();
            self.pending_tune = Some((hz, mode, Instant::now()));
        } else {
            self.msg = tune_now(cx, hz, &mode);
        }
    }

    /// Put a channel in the memories (group "Sweep"), in the mode that Tune uses.
    pub(super) fn save_hit(&mut self, cx: &mut PanelCtx<'_>, h: &Hit, hint: &str) {
        let m = self.mode_at(Some(h.id), h.freq_hz, hint);
        let name = rusty_air_sdr_modes::registry::lookup(m.id).map_or(m.id, |d| d.info.name);
        cx.add_memory(NewMemory {
            toggle: false,
            freq_hz: h.freq_hz,
            mode: m.id.into(),
            name: format!("{name} {:.4}", h.freq_hz / 1e6),
            group: "Sweep".into(),
            bandwidth_hz: h.bw_hz,
        });
        self.msg = format!("{:.4} MHz goes to the memories (group Sweep) as {name}.", h.freq_hz / 1e6);
    }

    pub(super) fn command(&mut self, c: FastScanCmd) {
        if matches!(c, FastScanCmd::ClearChannels) {
            self.extras.reset_identification();
        }
        self.send(c);
    }

    /// The channels of the list as a hunt list (CSV), and start the hunt.
    pub(super) fn send_to_hunt(&mut self, start: bool) {
        let mut csv = String::from("freq_mhz,mode,name\n");
        let mut n = 0;
        for c in self.snap.channels.iter().filter(|c| !self.saved.reliable_only || c.reliable()) {
            let f = c.hit.freq_hz;
            let mode = self.mode_at(Some(c.hit.id), f, &c.hint).id;
            csv.push_str(&format!("{:.5},{mode},{}\n", f / 1e6, c.hint.replace(',', " ")));
            n += 1;
        }
        if n == 0 {
            self.msg = "No channels to hunt yet.".into();
            return;
        }
        let mut sh = self.sh.get();
        sh.list_csv = csv;
        if start {
            sh.hunt_request = Some(String::new());
        }
        self.msg = format!("{n} channels are now the hunt list.");
    }

    fn take_events(&mut self) {
        let Some(h) = self.active() else { return };
        let events = h.take_events(512);
        let radio = self.snap.radio.clone();
        // the names first: a hit that ends now is logged in the mode they give
        self.extras.poll();
        let mut rows = Vec::new();
        for e in events {
            match e {
                FastScanEvent::HitEnd(hit) => {
                    let mode = self.mode_at(Some(hit.id), hit.freq_hz, &self.hint_at(hit.freq_hz)).id;
                    rows.push(log_row(&hit, &radio, mode));
                }
                FastScanEvent::Capture(c) => self.extras.take(*c),
                _ => {}
            }
        }
        let mut sh = self.sh.get();
        for r in rows {
            sh.push_log(r);
        }
    }
}

/// A row of the Log tab for a hit of the sweep.
fn log_row(h: &Hit, radio: &str, mode: &str) -> HitRecord {
    let start = if h.started_at > 0.0 { h.started_at } else { h.first_seen };
    HitRecord {
        at_ms: (start * 1000.0) as i64,
        freq_hz: h.freq_hz,
        mode: mode.into(),
        proof: format!("sweep: peak {:.1} dBFS, SNR {:.1} dB, {:.1} kHz wide", h.peak_db, h.snr_db, h.bw_hz / 1e3),
        duration_ms: ((h.last_seen - start).max(0.0) * 1000.0) as i64,
        radio: -1,
        level_db: f64::from(h.snr_db),
        tags: vec!["sweep".into(), radio.to_owned()],
        recording: String::new(),
    }
}

/// Tune the receiver to `hz` in `mode`; a note for the user.
fn tune_now(cx: &mut PanelCtx<'_>, hz: f64, mode: &str) -> String {
    if let Some(def) = rusty_air_sdr_modes::registry::lookup(mode)
        && def.info.id != cx.mode
    {
        cx.set_mode(def.info.id);
    }
    crate::panels::tune_rf(cx, hz)
}

impl Panel for FastPanel {
    fn id(&self) -> &'static str {
        "scan_fastscan"
    }
    fn title(&self) -> &str {
        "Sweep range"
    }
    fn group(&self) -> PanelGroup {
        PanelGroup::Scan
    }
    fn attach(&mut self, engine: &mut EngineHost<'_>) {
        let (tap, h) = rusty_air_sdr_scan::fastscan::FastScanTap::new();
        // A new engine starts numbering sweeps from one again.
        self.extras.reset_identification();
        self.extras.session = 0;
        self.handle = engine.add_tap(Box::new(tap)).map(|_| h);
        self.snap = FastScanSnapshot::default();
    }
    fn uses_radio(&self) -> bool {
        self.fw.is_some() || self.pending_start.is_some()
    }
    fn recording(&self) -> bool {
        self.extras.recording() > 0
    }
    fn stop_all(&mut self) {
        self.pending_tune = None;
        if self.running() {
            self.stop();
        }
        if let Some(f) = &mut self.fw {
            f.stay_stopped = true;
        }
        self.extras.finish_all();
    }
    fn tick(&mut self, cx: &mut PanelCtx<'_>) {
        self.memories.refresh(cx.new_memories);
        if let Some(h) = self.active() {
            self.snap = h.snapshot();
        }
        self.take_events();
        self.poll_fw(cx);
        {
            // a start that waits for the receiver counts: the Panorama must not start then
            let running = self.running();
            let mut sh = self.sh.get();
            sh.sweeping = running;
            if !self.snap.radio.is_empty() {
                sh.sweep_radio = self.snap.radio.clone();
            }
        }
        // the spectrum header and the status bar say that the frequency moves, and where it goes back to
        if self.snap.running && !self.snap.fixed_source {
            let (back_center, back_offset) = self.return_to.unwrap_or((cx.center, cx.offset));
            cx.requests.sweep = Some(crate::panels::SweepState { now_hz: self.snap.center_hz, back_center, back_offset });
        }
        if std::mem::take(&mut self.saved.start_on_load) {
            let s = self.start_of(cx, false);
            self.start(cx, s);
        }
        if let Some((_, since)) = &self.pending_start {
            if cx.snapshot.running && self.handle.is_some() {
                if let Some((s, _)) = self.pending_start.take()
                    && let Some(h) = &self.handle
                {
                    h.start(s);
                }
            } else if since.elapsed() > START_WAIT {
                self.pending_start = None;
                self.msg = "The receiver did not start: check the radio on the RX tab.".into();
            }
        }
        // a tune waits until the scan has tuned back, so the tune is the last
        if let Some((hz, mode, since)) = &self.pending_tune {
            let back = self.snap.restored_center.is_none_or(|c| (cx.snapshot.center - c).abs() < 1.0);
            if (!self.snap.running && back) || since.elapsed() > TUNE_WAIT {
                let (hz, mode) = (*hz, mode.clone());
                self.pending_tune = None;
                self.msg = tune_now(cx, hz, &mode);
            }
        }
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        // the phone: the page scrolls, so the plots never push the channel list
        // off the screen; a narrow window folds the traces so the list is in reach
        let phone = table::phone(ui);
        let mut page = |ui: &mut Ui| {
            self.controls_ui(ui, cx);
            if ui.available_width() < 600.0 {
                egui::CollapsingHeader::new("Traces").id_salt("fs-traces").show(ui, |ui| self.plots_ui(ui, cx));
            } else {
                self.plots_ui(ui, cx);
            }
            self.table_ui(ui, cx);
        };
        if phone {
            egui::ScrollArea::vertical().id_salt("fs-phone").auto_shrink([false, false]).show(ui, page);
        } else {
            page(ui);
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

#[cfg(test)]
mod tests;
