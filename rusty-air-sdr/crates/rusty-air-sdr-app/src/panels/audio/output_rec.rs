// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The recorder (audio and IQ).

use super::record_slot::TIP_SIGMF;
use super::*;

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(super) struct RecSaved {
    pub(super) dir: String,
    pub(super) gated: bool,
    pub(super) split: bool,
    pub(super) gate_db: f64,
    pub(super) hang_sec: f64,
    pub(super) clean: bool,
    /// [`iq_format::AUTO`] or a name of [`iq_format::IQ_FORMATS`].
    #[serde(rename = "iq_file_format")]
    pub(super) iq_format: String,
    /// The format as older versions saved it (read only, see [`RecSaved::take_old`]).
    #[serde(rename = "iq_format", skip_serializing)]
    pub(super) old_iq_format: Option<String>,
    pub(super) iq_channel: bool,
    pub(super) sigmf: bool,
    pub(super) pattern: String,
    pub(super) format: AudioFormat,
    /// Go on when the mode or the frequency changes, or the receiver stops.
    pub(super) keep: bool,
    /// Record each voice call to its own file (as the C++ "Record calls").
    pub(super) calls: bool,
}

impl Default for RecSaved {
    fn default() -> Self {
        let a = AudioRecOptions::default();
        RecSaved {
            dir: default_dir("Recordings"),
            gated: a.gated,
            split: a.split,
            gate_db: a.gate_db,
            hang_sec: a.hang_sec,
            clean: false,
            iq_format: iq_format::AUTO.into(),
            old_iq_format: None,
            iq_channel: false,
            sigmf: true,
            pattern: String::new(),
            format: AudioFormat::Wav,
            keep: false,
            calls: false,
        }
    }
}

#[derive(Default)]
pub(super) struct RecorderPanel {
    pub(super) audio: AudioRecorder,
    pub(super) iq: IqRecorder,
    pub(super) s: RecSaved,
    cleanup: CleanupSettings,
    pub(super) error: String,
    /// The file of the sound that ends with the app: its captions are written when it is closed.
    last_audio: Option<PathBuf>,
    /// `error` is about the IQ recording, not about the audio.
    pub(super) error_iq: bool,
    /// The mode and the frequency the audio recording started in.
    pub(super) started: (String, f64),
    /// The second mode whose sound is in the audio recording.
    pub(super) sound: rec_scope::Sound,
    /// `Snapshot::follow_seq` of the last look: the moves of the receiver itself.
    pub(super) follow_seq: u64,
    /// Why the last audio recording ended by itself.
    pub(super) ended: String,
    /// The receiver has run during this IQ recording.
    pub(super) iq_ran: bool,
    /// The recordings folder, for the Recording library panel.
    pub(super) dir_out: Arc<std::sync::Mutex<String>>,
    /// Saves the captions beside an audio recording (None in tests).
    pub(super) captions: Option<Arc<super::stt_hub::SttHub>>,
    /// "Record each call".
    pub(super) calls: super::call_rec::CallRecorder,
    /// The seconds of [`Self::paused`] that the user was told.
    pub(super) pause_told: [f64; 2],
    /// The errors of the IQ and the audio recording that the user was told.
    pub(super) errors_told: super::record_slot::ErrorsTold,
    /// Why the last IQ recording is empty, when the user was told.
    pub(super) empty_told: Option<rusty_air_sdr_audio::Empty>,
    /// The user was told that the last IQ recording came to its size limit.
    pub(super) limit_told: bool,
}

impl RecorderPanel {
    /// `mode` and `freq` are the tuned ones. The Audio cleanup settings of
    /// the mode count ("Record the cleaned sound" of the pop-up); the
    /// recorder's own clean-up goes first.
    pub(super) fn start_audio(&mut self, mode: &str, freq: f64, snap: &rusty_air_sdr_engine::Snapshot) {
        self.error_iq = false;
        let moved = match ready_dir(&mut self.s.dir, "Recordings") {
            Ok(m) => m,
            Err(e) => {
                self.error = e;
                return;
            }
        };
        let p = Path::new(&self.s.dir).join({
            let (mode, freq) = rec_scope::recorded(snap, mode, freq);
            audio_file_name(mode, freq, Utc::now())
        });
        let mut o = AudioRecOptions {
            gated: self.s.gated,
            split: self.s.split,
            gate_db: self.s.gate_db,
            hang_sec: self.s.hang_sec,
            cleanup: self.s.clean.then(|| self.cleanup.clone()),
            format: if mp3_available() { self.s.format } else { AudioFormat::Wav },
            ..Default::default()
        };
        if o.cleanup.is_none() {
            o = o.with_cleanup(&snap.cleanup.settings);
        }
        self.error = self.audio.start(&p, o).inspect_err(|e| log::warn!("audio recording: {e}")).err().or(moved).unwrap_or_default();
        // the tuned channel and the second mode: `keep_or_stop` looks for a change of them
        self.started = (mode.to_owned(), freq);
        self.sound = rec_scope::Sound::of(snap);
        if self.audio.active() && !self.ended.is_empty() {
            crate::filedlg::end_notice(std::mem::take(&mut self.ended));
        }
        if let Some(c) = &self.captions {
            c.record_start();
        }
    }

    /// Ends the audio recording; the captions that ran go beside its file
    /// as .srt and .vtt (when that setting is on).
    pub(super) fn stop_audio(&mut self) {
        if !self.audio.active() {
            return;
        }
        let path = self.audio.stats().path;
        self.audio.stop();
        if let Some(c) = &self.captions {
            c.record_stop(&path);
        }
    }

    pub(super) fn start_iq(&mut self, cx: &PanelCtx<'_>) {
        self.error_iq = true;
        let moved = match ready_dir(&mut self.s.dir, "Recordings") {
            Ok(m) => m,
            Err(e) => {
                self.error = e;
                return;
            }
        };
        let f = iq_format::named(&self.s.iq_format);
        let rate = self.iq_rate(cx.snapshot, cx.mode);
        let center = if self.s.iq_channel { cx.center + cx.offset } else { cx.center };
        let st = cx.station;
        let p = Path::new(&self.s.dir).join(iq_file_name(
            cx.mode.0,
            center,
            rate,
            // the recorder corrects it when the first samples show another radio
            f.or(self.auto_now(cx.snapshot, cx.mode)).unwrap_or(IqFormat::CI16),
            &self.s.pattern,
            Utc::now(),
        ));
        let o = IqRecOptions {
            format: f,
            point: if self.s.iq_channel {
                IqTapPoint::Channel
            } else {
                IqTapPoint::Radio
            },
            sigmf: self.s.sigmf,
            hw: cx.snapshot.source.clone(),
            position: st.position,
            ..Default::default()
        };
        self.error = self.iq.start(&p, o).inspect_err(|e| log::warn!("IQ recording: {e}")).err().or(moved).unwrap_or_default();
    }
}

impl Panel for RecorderPanel {
    fn id(&self) -> &'static str {
        "audio_recorder"
    }
    fn title(&self) -> &str {
        "Recorder (audio and IQ)"
    }
    fn group(&self) -> PanelGroup {
        PanelGroup::Radio
    }
    fn attach(&mut self, engine: &mut EngineHost<'_>) {
        // a new engine: the old taps are gone, so the recordings end
        self.stop_audio();
        self.iq.stop();
        self.calls.reset();
        engine.add_tap(self.audio.tap());
        engine.add_tap(self.iq.tap());
        engine.add_tap(self.calls.tap());
    }
    fn tick(&mut self, cx: &mut PanelCtx<'_>) {
        self.tell_pause();
        self.tell_error();
        self.tell_end();
        crate::filedlg::end_access_text(&mut self.error);
        if self.keep_or_stop(cx) {
            crate::filedlg::set_notice(self.ended.clone()); // the Record section can be out of sight
        }
        crate::panels::busy::set_iq_recording(self.iq.active());
        crate::panels::busy::set_recording(self.iq.active() || self.audio.active());
        if let Some(on) = self.calls.desk().lock().want_auto.take() {
            self.s.calls = on;
        }
        let mp3 = self.s.format == AudioFormat::Mp3 && mp3_available();
        self.calls.tick(self.s.calls, &mut self.s.dir, mp3, cx.center + cx.offset);
    }
    fn slot_ui(&mut self, slot: Slot, ui: &mut Ui, cx: &mut PanelCtx<'_>) -> bool {
        if slot != Slot::Record {
            return false;
        }
        self.record_slot(ui, cx);
        true
    }
    fn recording(&self) -> bool {
        self.audio.active() || self.iq.active() || self.calls.busy()
    }
    fn follower_moved(&mut self, freq: rusty_air_sdr_core::Hz) {
        self.started.1 = freq; // the recording goes on from call to call
    }
    fn share_calls(&mut self, desk: &crate::widgets::calls::desk::CallDesk) {
        self.calls.set_desk(desk.clone());
    }
    fn stop_all(&mut self) {
        self.stop_audio();
        self.iq.stop();
    }
    fn exit(&mut self) {
        if self.audio.active() {
            self.last_audio = Some(self.audio.stats().path);
        }
        self.audio.ask_stop();
        self.iq.ask_stop();
        self.calls.ask_finish();
    }
    fn exit_wait(&mut self, end: std::time::Instant) {
        // first: a call that is not written yet is lost, but the files of the others are good up to their last second
        self.calls.finish_by(end);
        self.audio.finish_by(end);
        if let (Some(p), Some(c)) = (self.last_audio.take(), &self.captions) {
            c.record_stop(&p);
        }
        self.iq.finish_by(end);
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        crate::widgets::sheet::phone(ui);
        folder_row(ui, "Folder:", &mut self.s.dir, &default_dir("Recordings"));
        self.stopped_line(ui, cx.snapshot.running);
        let freq = cx.center + cx.offset;
        let mode = cx.mode.0;
        ui.heading("Audio");
        ui.horizontal_wrapped(|ui| {
            self.silence_switches(ui);
            ui.checkbox(
                &mut self.s.clean,
                "Own clean-up (below)",
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::DragValue::new(&mut self.s.gate_db)
                    .range(-90.0..=0.0)
                    .suffix(" dB gate"),
            );
            ui.add(
                egui::DragValue::new(&mut self.s.hang_sec)
                    .range(0.0..=30.0)
                    .speed(0.1)
                    .suffix(" s hang"),
            );
        });
        if self.s.clean {
            egui::CollapsingHeader::new("Recorder clean-up").show(ui, |ui| {
                cleanup_ui(ui, &mut self.cleanup);
            });
        }
        ui.horizontal_wrapped(|ui| {
            if self.audio.active() {
                if ui.button("Stop audio").clicked() {
                    self.stop_audio();
                }
            } else if crate::widgets::act_button(ui, "Record audio", cx.snapshot.running, record_slot::STOPPED).on_hover_text(rec_scope::TIP).clicked() {
                self.start_audio(mode, freq, cx.snapshot);
            }
            let a = self.audio.stats();
            if a.active || a.files > 0 {
                ui.label(format!(
                    "{} files, {:.1} s, {}, {} Hz {} ch{}{}",
                    a.files,
                    a.seconds,
                    mb(a.bytes),
                    a.rate,
                    a.channels,
                    if a.active && a.gate_open { ", sound present" } else { "" },
                    if a.dropped > 0 {
                        format!(", lost {}", a.dropped)
                    } else {
                        String::new()
                    }
                ));
            }
        });
        if !self.audio.active() && !self.ended.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(&self.ended).weak()).wrap());
        }
        rec_scope::line(ui, cx.snapshot, rec_scope::RECORD);
        let a = self.audio.stats();
        if !a.error.is_empty() {
            ui.colored_label(egui::Color32::LIGHT_RED, a.error);
        }
        // beside its own button: the end of the window is off the screen of a phone
        if !self.error_iq && !self.error.is_empty() {
            ui.colored_label(egui::Color32::LIGHT_RED, &self.error);
        }
        self.saved_audio(ui);
        ui.separator();
        ui.heading("IQ");
        ui.horizontal_wrapped(|ui| {
            self.format_list(ui, "audio_iq_fmt", cx);
            ui.checkbox(&mut self.s.iq_channel, "Channel only (small files)");
            ui.checkbox(&mut self.s.sigmf, "SigMF").on_hover_text(TIP_SIGMF);
        });
        self.iq_format_advice(ui, cx);
        ui.horizontal_wrapped(|ui| {
            ui.label("Name pattern:");
            ui.add(egui::TextEdit::singleline(&mut self.s.pattern).desired_width(280.0_f32.min(ui.max_rect().width()))).on_hover_text(
                "Empty: the default name. Tokens: {mode} {freq} {khz} {rate} {date} {time}",
            );
        });
        ui.horizontal_wrapped(|ui| {
            if self.iq.active() {
                if ui.button("Stop IQ").clicked() {
                    self.iq.stop();
                }
            } else if crate::widgets::act_button(ui, "Record IQ", cx.snapshot.running, record_slot::STOPPED).clicked() {
                self.start_iq(cx);
            }
            let q = self.iq.stats();
            if q.active || q.bytes > 0 {
                ui.label(format!("{:.1} s, {}", q.seconds, mb(q.bytes)));
            }
        });
        let q = self.iq.stats();
        if !q.error.is_empty() {
            ui.colored_label(egui::Color32::LIGHT_RED, q.error);
        }
        if self.error_iq && !self.error.is_empty() {
            ui.colored_label(egui::Color32::LIGHT_RED, &self.error);
        }
        self.saved_iq(ui);
        self.iq_warnings(ui);
        self.pause_line(ui);
    }
    fn save(&self) -> Option<String> {
        serde_json::to_string(&(&self.s, &self.cleanup)).ok()
    }
    fn load(&mut self, saved: &str) {
        if let Ok((s, c)) = serde_json::from_str::<(RecSaved, CleanupSettings)>(saved) {
            self.s = s.take_old();
            self.cleanup = c.clamped();
        }
    }
}
