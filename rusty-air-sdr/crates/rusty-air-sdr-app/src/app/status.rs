// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The status bar, as in the C++ app: the state, the frequency, the mode,
//! the receiver, the CPU use and the clock.

use super::RustyAirSdrApp;
use crate::format::{format_freq, format_rate, time_of_day_utc};
use crate::widgets::tone::Tone;
use egui::{RichText, Ui};
use rusty_air_sdr_modes::registry;
use std::time::{Duration, Instant};

/// The CPU use of this process, read about once per second (Linux:
/// `/proc/self/stat`; Windows: `GetProcessTimes`). None on other systems or
/// before the second reading.
#[derive(Default)]
pub struct CpuMeter {
    last: Option<(Instant, f64)>,
    percent: Option<f32>,
}

/// Clock ticks per second of `/proc/self/stat` (USER_HZ, 100 on Linux).
const USER_HZ: f64 = 100.0;

impl CpuMeter {
    /// Take a new reading when a second has passed.
    pub fn sample(&mut self) {
        let now = Instant::now();
        if self.last.is_some_and(|(t, _)| now.duration_since(t) < Duration::from_secs(1)) {
            return;
        }
        let Some(cpu) = process_cpu_seconds() else {
            return;
        };
        if let Some((t, c)) = self.last {
            let wall = now.duration_since(t).as_secs_f64();
            if wall > 0.0 {
                self.percent = Some(((cpu - c) / wall * 100.0).max(0.0) as f32);
            }
        }
        self.last = Some((now, cpu));
    }

    /// Percent of one core (343: three and a half cores busy).
    pub fn percent(&self) -> Option<f32> {
        self.percent
    }
}

/// The status bar's CPU text: the share of all `cores` (so 100 % is the
/// whole computer, not one core) and its hover with the one-core figure.
pub fn cpu_text(percent_of_one_core: Option<f32>, cores: usize) -> (String, String) {
    let cores = cores.max(1);
    match percent_of_one_core {
        Some(p) => (
            format!("{:.0}%", p / cores as f32),
            format!("CPU use of RustyAirSDR: {:.0}% of all {cores} cores ({p:.0}% of one core)", p / cores as f32),
        ),
        None => ("--".to_owned(), format!("CPU use of RustyAirSDR, as a share of all {cores} cores")),
    }
}

/// User + system CPU seconds of this process.
fn process_cpu_seconds() -> Option<f64> {
    #[cfg(windows)]
    return crate::cpu_windows::process_cpu_seconds();
    #[cfg(not(windows))]
    {
        if !cfg!(target_os = "linux") {
            return None;
        }
        let text = std::fs::read_to_string("/proc/self/stat").ok()?;
        parse_stat_cpu(&text)
    }
}

/// utime + stime (fields 14 and 15) of a `/proc/<pid>/stat` line, in seconds.
pub fn parse_stat_cpu(text: &str) -> Option<f64> {
    // the name (field 2) is in parentheses and may hold spaces
    let rest = &text[text.rfind(')')? + 1..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    // rest starts at field 3 (state): field n is f[n - 3]
    let utime: f64 = f.get(11)?.parse().ok()?;
    let stime: f64 = f.get(12)?.parse().ok()?;
    Some((utime + stime) / USER_HZ)
}

impl RustyAirSdrApp {
    /// The tuned frequency.
    pub(crate) fn rx_hz(&self) -> f64 {
        self.shown_channel()
    }

    /// For the receiver row: the state, and "FM broadcast 98.000 MHz".
    pub(crate) fn rx_summary(&self) -> (crate::widgets::rx_state::RxState, String) {
        let freq = self.rx_hz();
        // a transmitter goes on while its receiver is not the one on the screen
        let tx = match self.transmitting() {
            Some(t) if t.starts_with("ARMED") => "  TX armed",
            Some(_) => "  TX",
            None => "",
        };
        (self.rx_state(), format!("{}  {:.3} MHz{tx}", registry::name(self.s.mode), freq / 1e6))
    }

    /// A frame of a receiver that is not on the screen: the engine's data
    /// goes to the panels (recorders, logs) and the settings to the engine.
    pub(crate) fn background(&mut self, ctx: &egui::Context) {
        self.background = true;
        self.calls.replay.stop();
        self.poll();
        self.run_panels(ctx);
        self.sync();
        self.background = false;
    }

    pub(crate) fn running(&self) -> bool {
        // the end of a slow opening must show without a touch
        self.snap.running || self.snap.starting
    }

    /// A notice of a recording or a file, on the phone a line of its own (`mobile.rs`). A copy or a save that shows
    /// nothing else gets a note above the bottom bars.
    pub(super) fn notices(&self, ctx: &egui::Context) {
        if !self.mobile.on && let Some(t) = crate::filedlg::take_notice() {
            crate::notice::show(ctx, t);
        }
        crate::notice::ui(ctx, if self.mobile.on { 84.0 } else { 60.0 });
    }

    pub(super) fn status_bar(&self, ui: &mut Ui) {
        // the clock first, at the right; the rest wraps to a second line in
        // the room left of it, so a narrow window draws nothing over another
        // (each in a row of one line's height: a layout of the panel's
        // full height took the whole window)
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let p = &self.s.prefs;
                ui.monospace(format!("{} {}", time_of_day_utc(p.clock_time(std::time::SystemTime::now())), p.zone_text()))
                    .on_hover_text("The clock. View > Time selects UTC or local time.");
                // the clock moves once per second even when the receiver stops
                ui.ctx().request_repaint_after(Duration::from_secs(1));
                // left to right again: a wrapped row takes the direction of its parent
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true), |ui| self.status_items(ui));
            });
        });
    }

    /// The count of decodes, one for every place. A receiver that does not count its frames: the decodes it gave since
    /// the mode was chosen. A picture or a sound mode has none, and its count of lines or blocks is no count of decodes.
    pub(super) fn decodes_shown(&self) -> Option<u64> {
        let count = if self.decode_count.0 == self.s.mode { self.decode_count.1 } else { 0 };
        let any = count > 0 || rusty_air_sdr_modes::outputs::of(self.s.mode).decodes;
        any.then(|| self.snap.status.decodes.max(count))
    }

    /// Everything of the status bar but the clock.
    fn status_items(&self, ui: &mut Ui) {
        let snap = &self.snap;
        // a reading moves to the next line whole, not cut in two
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        let stopped = super::plugin_stop::now(snap).is_some();
        self.rx_state().label(ui);
        ui.separator();
        let freq = self.rx_hz();
        ui.monospace(format_freq(freq));
        if let Some(sw) = self.extras.sweep {
            // the frequency above moves with each step of the sweep
            ui.colored_label(super::plot_tools::SWEEP_COLOUR, format!("sweep step; back to {} at Stop", format_freq(sw.back_center + sw.back_offset)));
        }
        ui.separator();
        ui.weak("mode");
        ui.label(RichText::new(registry::name(self.s.mode)).monospace());
        ui.separator();
        ui.label(format!("RX {}", self.rx_id)).on_hover_text(match snap.source.as_str() {
            "" => "no source".to_owned(),
            _ if self.s.prefs.streamer => "hidden (streamer mode)".to_owned(),
            t => t.to_owned(),
        });
        ui.weak(format_rate(snap.sample_rate));
        ui.separator();
        ui.weak("cpu");
        // read once: on Linux it reads the cgroup files
        static CORES: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let cores = *CORES.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| n.get()));
        let (text, hover) = cpu_text(self.cpu.percent(), cores);
        ui.monospace(text).on_hover_text(hover);
        ui.separator();
        // the readings of the tuned channel, as the margin beside them; `status` can be of another channel of the span
        let st = &snap.receiver_status;
        if snap.running && !snap.starting && !snap.failed {
            let off = snap.radio.dbm_offset();
            if off != 0.0 {
                ui.monospace(format!("level {:.1} dBm", st.level_db + off))
                    .on_hover_text(format!("{:.1} dBFS with the dBm offset of the radio ({off:+.1} dB)", st.level_db));
            } else {
                ui.monospace(format!("level {:.1} dBFS", st.level_db));
            }
            ui.monospace(match st.snr_db {
                Some(s) => format!("SNR {s:.1} dB"),
                None => "SNR --".to_owned(),
            });
            crate::widgets::margin::label(ui, crate::widgets::margin::shown(snap), self.s.mode);
            ui.separator();
        }
        if let Some(n) = self.decodes_shown() {
            ui.label(format!("decodes {n}"));
        }
        // rows that leave the Decodes table are not lost (History keeps them): not counted here
        if snap.dropped > 0 {
            ui.separator();
            let audio = snap.audio_dropped;
            let other = snap.dropped.saturating_sub(audio);
            let label = if other == 0 { format!("audio drops {audio}") } else { format!("dropped {}", snap.dropped) };
            ui.colored_label(ui.visuals().warn_fg_color, label).on_hover_text(self.consumer_losses());
        }
        let err = self.reception_error();
        if let Some(e) = err {
            ui.separator();
            if !stopped {
                Tone::Error.label(ui, e);
                return;
            }
            // one line, because the right panel has all of it; egui shows the whole text under the pointer
            if ui.available_width() < 240.0 {
                ui.end_row();
            }
            ui.add(egui::Label::new(RichText::new(e).color(Tone::Error.color(ui))).truncate());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_line() {
        let line = "1234 (on air (rust)) S 1 2 3 4 5 6 7 8 9 10 250 50 0 0 20 0 9 0 100 0 0";
        assert_eq!(parse_stat_cpu(line), Some(3.0));
        assert_eq!(parse_stat_cpu("garbage"), None);
        assert_eq!(parse_stat_cpu("1 (x) S 1 2"), None);
    }

    #[test]
    fn cpu_is_a_share_of_all_cores() {
        assert_eq!(cpu_text(Some(343.0), 8).0, "43%");
        assert!(cpu_text(Some(343.0), 8).1.contains("343% of one core"));
        assert_eq!(cpu_text(Some(50.0), 0).0, "50%");
        assert_eq!(cpu_text(None, 4).0, "--");
    }

    #[test]
    fn meter_reads_on_linux() {
        let mut m = CpuMeter::default();
        m.sample();
        if cfg!(target_os = "linux") {
            assert!(m.last.is_some());
        }
    }
}
