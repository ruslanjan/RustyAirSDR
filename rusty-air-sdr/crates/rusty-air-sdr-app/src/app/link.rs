// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The app's side of the engine: start it, send it each setting once per
//! change, and read its latest state. The app never waits on the engine.

use super::{CENTER_PERIOD, DECODES_PER_FRAME, DEVICE_PERIOD, GRACE, RustyAirSdrApp, SPECTRUM_FPS, Sent, TEXT_PER_FRAME, central, sent::Begun};
use crate::engine_slot::EngineSlot;
use crate::settings::SourceType;
use rusty_air_sdr_core::SourceKind;
use rusty_air_sdr_engine::{Command, EngineConfig, Snapshot};
use std::sync::Arc;
use std::time::Instant;

/// Opening arguments take precedence over the last session's slider.
fn explicit_gain(kind: &SourceKind) -> bool {
    let SourceKind::Device { args, .. } = kind else { return false };
    let args = rusty_air_sdr_sdr::args::Args::parse(args);
    ["gain", "agc", "lna", "mixer", "vga"].iter().any(|k| args.get(k).is_some())
}

impl RustyAirSdrApp {
    pub(super) fn spawn_engine(&mut self, mut start_now: bool) {
        self.auto_tune = None;
        self.engine.shutdown();
        self.stop_asked = false;
        let source = match self.s.source.to_kind() {
            Ok(k) => k,
            Err(e) => {
                self.source_error = Some(e);
                // the engine needs some source, but it must not play one that the user did not choose
                start_now = false;
                SourceKind::TestSignal(self.s.mode)
            }
        };
        let cfg = EngineConfig {
            source: source.clone(),
            mode: self.s.mode,
            offset: self.s.offset,
            fft_size: self.s.fft_size,
            spectrum_fps: SPECTRUM_FPS,
            audio: true,
            // the chosen output opens first: no sound on the speakers before it
            audio_device: self.s.audio_device.clone(),
            unpaced: false,
        };
        if self.sent.source.as_ref().is_some_and(|old| *old != source) {
            // the source form changed while no engine ran
            self.forget_power_switches();
        }
        self.engine = EngineSlot::spawn(cfg, start_now);
        self.usable_fraction = None;
        self.tune_seq = 0;
        let range = self.s.gain_range();
        self.sent = Sent {
            // Automatic is the default of the form. Sending it here would
            // overwrite e.g. agc=high or a driver's manual opening gain.
            gain: (!self.s.gain_auto && (explicit_gain(&source) || range.max <= range.min))
                .then(|| self.s.gain()),
            source: Some(source),
            mode: Some(self.s.mode),
            offset: Some(self.s.offset),
            fft: Some(self.s.fft_size),
            server: super::sent::PendingServer::of(&self.s.source),
            begun: (start_now && self.engine.is_ok()).then(Begun::now),
            audio_device: Some(self.s.audio_device.clone()),
            ..Sent::default()
        };
        self.waterfall.clear();
        self.spectrum.reset_peak();
        self.send_saved_params();
        self.attach_panels();
        let tap = Box::new(central::RepaintTap(self.egui_ctx.clone()));
        self.repaint_tap = self.engine.is_ok() && self.engine.add_tap(tap).is_some();
        self.poke();
    }

    /// Send the settings the user changed earlier for the current mode.
    pub(super) fn send_saved_params(&mut self) {
        let saved = self.s.params.get(self.s.mode.0).cloned().unwrap_or_default();
        for (key, value) in saved {
            self.send(Command::SetParam { key, value });
        }
    }

    /// The Settings window changed a saved setting of the mode: send it.
    /// A setting that went back to the default (its key removed) puts the
    /// receiver back to the mode's default at once (review finding 13).
    fn sync_params(&mut self) {
        let now = self.s.params.get(self.s.mode.0).cloned().unwrap_or_default();
        let Some(old) = self.sent.params.replace(now.clone()) else { return };
        for key in old.keys().filter(|k| !now.contains_key(*k)) {
            self.send(Command::ResetParam { key: key.clone() });
        }
        for (key, value) in now {
            if old.get(&key) != Some(&value) {
                self.send(Command::SetParam { key, value });
            }
        }
    }

    /// A setting changed in the Settings tab: remember it and send it.
    pub(super) fn set_param(&mut self, key: String, value: String) {
        // NFM presets and the continuous slider set the same receiver field.
        // Keep one value so a stale preset cannot win on mode reload.
        let (key, value) = if self.s.mode.0 == "nfm" && key == "width" {
            let Some(khz) = value.strip_suffix(" kHz") else { return }; // "custom" leaves the width alone
            ("bandwidth_khz".to_owned(), khz.to_owned())
        } else {
            (key, value)
        };
        if self.s.mode.0 == "nfm" && key == "bandwidth_khz" {
            if let Some(saved) = self.s.params.get_mut("nfm") {
                saved.remove("width");
            }
            if let Some(sent) = &mut self.sent.params {
                sent.remove("width");
            }
        }
        if crate::format::filter_control(&key) {
            self.filter_edit = value.parse::<f64>().ok().filter(|v| v.is_finite())
                .map(|v| (self.s.mode, key.clone(), v, Instant::now()));
            self.egui_ctx.request_repaint();
            self.egui_ctx.request_repaint_after(std::time::Duration::from_millis(310));
        }
        self.s.params.entry(self.s.mode.0.to_owned()).or_default().insert(key.clone(), value.clone());
        if self.send(Command::SetParam { key: key.clone(), value: value.clone() })
            && let Some(sent) = &mut self.sent.params
        {
            sent.insert(key, value);
        }
    }

    /// Poll the engine for a short while (after a command).
    pub(super) fn poke(&mut self) {
        self.poll_until = Some(Instant::now() + GRACE);
    }

    pub(super) fn send(&mut self, cmd: Command) -> bool {
        if let Some(request) = &self.auto_tune
            && matches!(cmd, Command::SetSource(_) | Command::Stop | Command::Start
                | Command::SetMode(_) | Command::SetCenter(_) | Command::SetOffset(_)
                | Command::SetParam { .. } | Command::ResetParam { .. } | Command::SetSampleRate(_))
        {
            request.cancel();
        }
        // here, because a panel and the remote control start and stop too
        match cmd {
            Command::Start => self.stop_asked = false,
            Command::Stop => self.stop_asked = true,
            _ => {}
        }
        self.poke();
        let gain = match cmd {
            Command::SetGain(g) => Some(g),
            _ => None,
        };
        let ok = self.engine.send(cmd);
        if let Some(g) = gain {
            self.follow_gain(g, ok);
        }
        ok
    }

    /// The gain stages of the open radio that the engine must still get:
    /// a value the user set, or None for one that follows the Gain again.
    /// Nothing while the gain is automatic (the engine keeps what it has).
    pub(super) fn pending_stages(&self) -> Vec<(String, Option<f32>)> {
        if self.s.gain_auto {
            return Vec::new();
        }
        let (want, sent) = (&self.s.stage_gains, &self.sent.stages);
        let keys = self.snap.gain_stages.iter().map(|st| &st.key);
        keys.filter(|k| want.get(*k) != sent.get(*k)).map(|k| (k.clone(), want.get(k).copied())).collect()
    }

    /// A gain from a panel (a preset, a memory, the scheduler) becomes the
    /// gain of the Gain controls, so that they show what the radio has (B5).
    fn follow_gain(&mut self, g: Option<f32>, sent: bool) {
        if g != self.s.gain() {
            // not from the Gain controls: the stages of this radio follow the new gain
            self.release_gain_stages();
        }
        self.s.gain_auto = g.is_none();
        if let Some(v) = g.filter(|v| v.is_finite()) {
            self.s.gain_db = v;
        }
        if sent {
            self.sent.gain = Some(self.s.gain());
            self.sent.gain_pending = Some(g);
        }
    }

    pub(super) fn release_gain_stages(&mut self) {
        for st in &self.snap.gain_stages {
            self.s.stage_gains.remove(&st.key);
        }
    }

    /// Only follow a fresh result for the last command. Older snapshots
    /// must not undo a click or an unsent, rate-limited drag.
    pub(super) fn follow_radio_gain(&mut self, snap: &Snapshot) {
        self.s.gain_control.clone_from(&snap.gain_control);
        if snap.controls.is_none() && snap.gain_control.is_none() {
            return;
        }
        if self.sent.gain.unwrap_or(None) != self.s.gain() {
            return;
        }
        if let Some(wanted) = self.sent.gain_pending {
            if snap.gain_request != Some(wanted) {
                return;
            }
            self.sent.gain_pending = None;
        } else if self.snap.gain_control == snap.gain_control && self.snap.gain_request == snap.gain_request {
            return;
        }
        if snap.gain_request.is_none() && self.sent.stages.is_empty() && self.sent.source.as_ref().is_some_and(explicit_gain) {
            // The opening arguments also win over saved per-stage overrides.
            for st in &snap.gain_stages {
                self.s.stage_gains.remove(&st.key);
            }
        }
        let manual = snap.gain_control.as_ref().is_some_and(|c| c.manual_stages || (!c.auto && c.max > c.min));
        self.s.gain_auto = !manual && snap.gain.is_none();
        if let Some(v) = snap.gain {
            self.s.gain_db = v;
        }
        self.sent.gain = Some(self.s.gain());
    }

    /// Another radio: the switches of the amp and of the antenna power were for
    /// the old one.
    fn forget_power_switches(&mut self) {
        // Nothing is sent: the new radio opens with its own default (off unless
        // its arguments say on), and the switch shows it from the snapshot.
        self.s.rf_amp = false;
        self.sent.rf_amp = None;
        // the same for antenna power: DC on another radio's antenna
        // socket only when the user turns it on there
        self.s.bias_tee = false;
        self.s.bias_tee_radio = None;
        self.sent.bias_tee = None;
    }

    /// Send the source form to the engine (or show what is wrong with it).
    pub(super) fn apply_source(&mut self) {
        match self.s.source.to_kind() {
            Ok(k) => {
                self.source_error = None;
                if matches!(k, SourceKind::File { .. }) && self.sent.source.as_ref().is_some_and(|old| *old != k) {
                    // another IQ file: the channel offset of the old one has no meaning in it
                    self.s.offset = 0.0;
                    self.followed_offset = None;
                }
                let file = |k: &SourceKind| matches!(k, SourceKind::File { .. });
                if self.sent.source.as_ref().is_some_and(file) && !file(&k) {
                    // the engine still has the centre of the file: it gets the one of the settings again
                    self.sent.center = None;
                }
                if self.sent.source.as_ref().is_some_and(|old| *old != k) {
                    self.s.gain_control = None;
                    self.s.gain_auto = true;
                    self.sent.gain = None;
                    self.sent.gain_pending = None;
                    self.sent.stages.clear();
                    self.forget_power_switches();
                }
                if self.engine.is_ok() && self.send(Command::SetSource(k.clone())) {
                    // a KiwiSDR, OpenWebRX ... server goes to the top of the saved
                    // servers once it sends samples (poll)
                    self.sent.server = super::sent::PendingServer::of(&self.s.source);
                    self.usable_fraction = None;
                    self.sent.source = Some(k);
                    self.waterfall.clear();
                    self.spectrum.reset_peak();
                    self.spectrum.new_source();
                }
            }
            Err(e) => self.source_error = Some(e),
        }
    }

    pub(super) fn start(&mut self) {
        if !self.engine.is_ok() {
            self.spawn_engine(true);
            return;
        }
        self.apply_source();
        if self.source_error.is_none() {
            self.sync();
            self.sent.begun = self.send(Command::Start).then(Begun::now);
        }
    }

    /// Start, also while a source that failed waits to be opened again: it opens now.
    pub(super) fn start_again(&mut self) {
        if self.snap.running {
            self.stop();
        }
        self.start();
    }

    pub(super) fn stop(&mut self) {
        self.sent.begun = None;
        self.send(Command::Stop);
    }

    /// The test signal "of the mode" is that of the mode, also when the source form is not on the screen (another tab
    /// of the phone, a closed left panel).
    fn follow_test_signal(&mut self) {
        let src = &self.s.source;
        if src.kind == SourceType::TestSignal && src.test_follows_mode && src.test_mode != self.s.mode {
            self.s.source.test_mode = self.s.mode;
            self.apply_source();
        }
    }

    /// Send every setting that changed since it was last sent.
    pub(super) fn sync(&mut self) {
        self.follow_test_signal();
        if !self.engine.is_ok() {
            return;
        }
        let s = self.s.clone();
        macro_rules! push {
            ($field:ident, $value:expr, $cmd:expr) => {
                if self.sent.$field != Some($value) {
                    if self.send($cmd) {
                        self.sent.$field = Some($value);
                    }
                }
            };
        }
        if self.sent.mode != Some(s.mode) && self.send(Command::SetMode(s.mode)) {
            self.sent.mode = Some(s.mode);
            self.send_saved_params();
            self.sent.params = None; // the new mode's settings are the base
        }
        // a drag sends many centres: the radio gets at most one per CENTER_PERIOD
        if self.sent.center != Some(s.center) {
            if self.last_center_send.is_none_or(|t| t.elapsed() >= CENTER_PERIOD) {
                push!(center, s.center, Command::SetCenter(s.center));
                self.last_center_send = Some(Instant::now());
            } else {
                self.poke();
            }
        }
        push!(offset, s.offset, Command::SetOffset(s.offset));
        // gain and ppm go to the device: at most 5 per second while a slider moves
        let device_ready = self.last_device_send.is_none_or(|t| t.elapsed() >= DEVICE_PERIOD);
        let stages = self.pending_stages();
        // automatic gain is sent only after a gain by hand: a radio opens with it by itself, unless its arguments say
        // another gain, which must stay
        let gain_pending = self.sent.gain != Some(s.gain()) && (s.gain().is_some() || self.sent.gain.is_some());
        let device_pending = gain_pending || self.sent.ppm != Some(s.ppm) || !stages.is_empty();
        if device_pending && device_ready {
            if gain_pending {
                push!(gain, s.gain(), Command::SetGain(s.gain()));
            }
            for (key, value) in stages {
                if self.send(Command::SetGainStage { key: key.clone(), value }) {
                    match value {
                        Some(v) => self.sent.stages.insert(key, v),
                        None => self.sent.stages.remove(&key),
                    };
                }
            }
            push!(ppm, s.ppm, Command::SetPpm(s.ppm));
            self.last_device_send = Some(Instant::now());
        } else if device_pending {
            self.poke();
        }
        let dc = s.prefs.dc_mode(s.dc_removal);
        push!(dc_mode, dc, Command::SetDcMode(dc));
        push!(station_search, !s.prefs.no_station_search, Command::SetStationSearch(!s.prefs.no_station_search));
        push!(iq_correction, s.iq_correction, Command::SetIqCorrection(s.iq_correction));
        if self.sent.bias_tee != Some(s.bias_tee) && (s.bias_tee || self.sent.bias_tee.is_some()) {
            // the bias-tee is sent once the user turned it on (off is the radio's own default)
            if self.send(Command::SetBiasTee(s.bias_tee)) {
                self.sent.bias_tee = Some(s.bias_tee);
                // remembered with the radio it is for (Settings::sanitized)
                self.s.bias_tee_radio = s.bias_tee.then(|| self.sent.source.clone().or_else(|| s.source.to_kind().ok())).flatten();
            }
        }
        if self.sent.rf_amp != Some(s.rf_amp) && (s.rf_amp || self.sent.rf_amp.is_some()) {
            // the amplifier follows only the user's own switch
            if self.send(Command::SetAmp(s.rf_amp)) {
                self.sent.rf_amp = Some(s.rf_amp);
            }
        }
        push!(radio, s.radio.clone(), Command::SetRadioSettings(s.radio.clone()));
        push!(rate, s.sample_rate, Command::SetSampleRate(s.sample_rate));
        if self.sent.second != Some(s.second.spec()) && (s.second.on || self.sent.second.is_some()) {
            // the second mode is sent once the user ran it (off is the engine's own default)
            if self.send(Command::SetSecondMode(s.second.spec())) {
                self.sent.second = Some(s.second.spec());
            }
        }
        push!(volume, s.volume, Command::SetVolume(s.volume));
        push!(audio_device, s.audio_device.clone(), Command::SetAudioDevice(s.audio_device.clone()));
        // only one receiver plays its sound
        let mute = s.muted || self.silenced;
        push!(muted, mute, Command::SetMute(mute));
        if self.sent.cleanup.as_ref() != Some(&s.cleanup) && self.send(Command::SetCleanupBank(s.cleanup.clone())) {
            self.sent.cleanup = Some(s.cleanup.clone());
        }
        push!(station, s.station.clone(), Command::SetStation(s.station.clone()));
        let fft = s.prefs.fft_for_engine(s.fft_size);
        if self.sent.fft != Some(fft) && self.send(Command::SetFftSize(fft)) {
            self.sent.fft = Some(fft);
            self.waterfall.clear();
            self.spectrum.reset_peak();
        }
        if self.sent.view != Some(self.spectrum_view) && self.send(Command::SetSpectrumView(self.spectrum_view)) {
            self.sent.view = Some(self.spectrum_view);
        }
        self.sync_params();
    }

    /// Read the latest state of the engine.
    pub(super) fn poll(&mut self) {
        self.simtx_tick();
        let had_engine = self.engine.is_ok();
        if let Some(snap) = self.engine.snapshot() {
            if snap.tune_seq != self.tune_seq {
                // the engine tuned by itself (a receiver or a tap): follow it
                self.tune_seq = snap.tune_seq;
                if snap.center.is_finite() && snap.center > 0.0 {
                    self.s.center = snap.center;
                    self.sent.center = Some(snap.center);
                }
                self.s.offset = snap.offset;
                self.sent.offset = Some(snap.offset);
            }
            self.follow_amp(&snap);
            if snap.audio_fallback != self.snap.audio_fallback {
                // the chosen sound output went away, or is back: the picker says so from the list
                crate::widgets::sound_output::refresh(&self.egui_ctx, false);
            }
            // the text and the decodes of this frame can still be of the mode before
            let was = self.snap.mode;
            self.follow_radio_gain(&snap);
            self.snap = snap;
            if self.sent.begun.as_mut().is_some_and(|b| b.answered(&self.snap)) {
                self.sent.begun = None;
            }
            let mode = self.snap.mode.unwrap_or(self.s.mode);
            let switched = was.is_some_and(|m| m != mode);
            if self.sent.server.as_mut().is_some_and(|p| p.heard(&self.snap))
                && self.sent.server.take().is_some_and(|p| p.is_in(&self.s.source))
            {
                self.s.source.remember_server(crate::widgets::source::is_network);
            }
            self.keep_channel_in_band();
            // at a change of mode and at a stop the whole backlog: the rest would come as if from the new mode or run
            let (max_d, max_t) = if switched || !self.snap.running { (usize::MAX, usize::MAX) } else { (DECODES_PER_FRAME, TEXT_PER_FRAME) };
            let d = self.engine.take_decodes(max_d);
            let t = self.engine.take_text(max_t);
            self.frame_decodes.clear();
            self.frame_text.clear();
            if !self.panels.is_empty() {
                self.frame_decodes.extend_from_slice(&d);
                self.frame_text.extend_from_slice(&t);
            }
            // at a change of mode, what came in the old one (also from its second receiver) stays with it
            let (before, d): (Vec<_>, Vec<_>) = d.into_iter().partition(|d| switched && d.mode != mode);
            self.calls.push(&before);
            // a stop, another mode or another frequency: the calls of before are over
            self.calls.take(&d, self.snap.running, self.snap.mode, self.snap.center + self.snap.offset);
            self.calls.tick(std::time::SystemTime::now());
            self.calls.publish(std::time::SystemTime::now());
            self.aircraft.feed(&before);
            self.aircraft.feed(&d);
            self.band_scan_tick(&d);
            if self.decode_count.0 != self.s.mode {
                // also a profile or a memory changes the mode
                self.decode_count = (self.s.mode, 0);
            }
            self.decode_count.1 += d.len() as u64;
            self.decodes.log.set_cap(self.s.prefs.decode_rows());
            for x in before {
                self.decodes.log.push_in(x, was.unwrap_or(mode));
            }
            for x in d {
                self.decodes.log.push_in(x, mode);
            }
            if switched {
                self.text.clear();
            } else {
                self.text.push(t);
            }
        } else if had_engine {
            // the engine failed just now: show it as stopped
            self.snap = Arc::new(Snapshot::default());
            self.sent.begun = None;
        }
    }

    /// The amp switch shows what the radio has: an amp that `amp=on` in the
    /// device arguments switched on, or one that is off on a newly opened radio.
    /// Only a change is followed, so the user's own click is never undone.
    pub(super) fn follow_amp(&mut self, snap: &Snapshot) {
        let on = |s: &Snapshot| s.controls.filter(|c| c.amp).map(|c| c.amp_on);
        if let Some(now) = on(snap)
            && on(&self.snap) != Some(now)
        {
            self.s.rf_amp = now;
            self.sent.rf_amp = Some(now);
        }
    }

    /// The radio changed its rate (a mode with another `source_rate`: 2.4
    /// MS/s to the 240 kS/s of MPT1327 or TETRA DMO) and the channel is now
    /// outside the band: the radio goes to the channel, so the channel, the
    /// signal and the view stay where they were.
    fn keep_channel_in_band(&mut self) {
        let rate = self.snap.sample_rate;
        if !(rate > 0.0 && rate.is_finite()) || rate == self.extras.seen_rate {
            return;
        }
        let first = self.extras.seen_rate == 0.0;
        self.extras.seen_rate = rate;
        if first || !self.snap.running || !self.can_retune() {
            return;
        }
        if let Some((center, offset)) = recenter_for_rate(self.s.center, self.s.offset, rate) {
            (self.s.center, self.s.offset) = (center, offset);
            self.followed_offset = None;
        }
    }
}

/// The centre and offset that keep the channel `center + offset` inside a
/// band of `rate` (inside [`INSIDE_FRAC`] of it, as a click on the
/// spectrum), or None when it is inside already.
pub(super) fn recenter_for_rate(center: f64, offset: f64, rate: f64) -> Option<(f64, f64)> {
    use crate::widgets::spectrum::INSIDE_FRAC;
    (offset.abs() >= rate * INSIDE_FRAC && center + offset > 0.0).then_some((center + offset, 0.0))
}

#[cfg(test)]
mod rate_tests {
    use super::recenter_for_rate;

    #[test]
    fn a_narrower_band_keeps_the_channel() {
        // 2.4 MS/s at 427.75 MHz, channel at 428.85; MPT1327 asks 240 kS/s
        assert_eq!(recenter_for_rate(427.75e6, 1.1e6, 240e3), Some((428.85e6, 0.0)));
        // a channel that still fits stays where it is
        assert_eq!(recenter_for_rate(428.829e6, 21e3, 240e3), None);
        assert_eq!(recenter_for_rate(427.75e6, -100e3, 2.4e6), None);
        assert_eq!(recenter_for_rate(427.75e6, -110e3, 240e3), Some((427.64e6, 0.0)));
    }
}
