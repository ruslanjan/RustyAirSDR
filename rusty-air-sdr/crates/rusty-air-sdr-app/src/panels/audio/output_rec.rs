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
    pub(super) iq_format: String,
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
            iq_format: "cs8".into(),
            iq_channel: false,
            sigmf: true,
            pattern: String::new(),
            format: AudioFormat::Wav,
            keep: false,
            calls: false,
        }
    }
}

pub(super) const IQ_FORMATS: &[(&str, IqFormat)] = &[
    ("cu8", IqFormat::Cu8),
    ("cs8", IqFormat::Cs8),
    ("cs16", IqFormat::CI16),
    ("cf32", IqFormat::CF32),
];

pub(super) fn iq_format(s: &str) -> IqFormat {
    IQ_FORMATS
        .iter()
        .find(|f| f.0 == s)
        .map_or(IqFormat::Cs8, |f| f.1)
}

#[derive(Default)]
pub(super) struct RecorderPanel {
    pub(super) audio: AudioRecorder,
    pub(super) iq: IqRecorder,
    pub(super) s: RecSaved,
    cleanup: CleanupSettings,
    pub(super) error: String,
    /// `error` is about the IQ recording, not about the audio.
    pub(super) error_iq: bool,
    /// The mode and the frequency the audio recording started in.
    pub(super) started: (String, f64),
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
}

impl RecorderPanel {
    /// `live`: the Audio cleanup settings of the mode ("Record the cleaned
    /// sound" of the pop-up); the recorder's own clean-up goes first.
    pub(super) fn start_audio(&mut self, mode: &str, freq: f64, live: &CleanupSettings) {
        self.error_iq = false;
        let moved = match ready_dir(&mut self.s.dir, "Recordings") {
            Ok(m) => m,
            Err(e) => {
                self.error = e;
                return;
            }
        };
        let p = Path::new(&self.s.dir).join(audio_file_name(mode, freq, Utc::now()));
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
            o = o.with_cleanup(live);
        }
        self.error = self.audio.start(&p, o).inspect_err(|e| log::warn!("audio recording: {e}")).err().or(moved).unwrap_or_default();
        self.started = (mode.to_owned(), freq);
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
        let f = iq_format(&self.s.iq_format);
        let rate = cx.snapshot.sample_rate;
        let st = cx.station;
        let p = Path::new(&self.s.dir).join(iq_file_name(
            cx.mode.0,
            cx.center,
            rate,
            f,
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
    fn share_calls(&mut self, desk: &crate::widgets::calls::desk::CallDesk) {
        self.calls.set_desk(desk.clone());
    }
    fn stop_all(&mut self) {
        self.stop_audio();
        self.iq.stop();
    }
    fn exit(&mut self) {
        self.stop_all();
        self.calls.finish();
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
                self.start_audio(mode, freq, &cx.snapshot.cleanup.settings);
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
            egui::ComboBox::from_id_salt("audio_iq_fmt")
                .selected_text(self.s.iq_format.clone())
                .show_ui(ui, |ui| {
                    for (n, _) in IQ_FORMATS {
                        ui.selectable_value(&mut self.s.iq_format, (*n).to_owned(), *n);
                    }
                });
            ui.checkbox(&mut self.s.iq_channel, "Channel only (small files)");
            ui.checkbox(&mut self.s.sigmf, "SigMF").on_hover_text(TIP_SIGMF);
        });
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
                ui.label(format!(
                    "{:.1} s, {}{}{}",
                    q.seconds,
                    mb(q.bytes),
                    if q.dropped > 0 {
                        format!(", lost {}", q.dropped)
                    } else {
                        String::new()
                    },
                    if q.cap_reached { ", size limit" } else { "" }
                ));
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
        self.pause_line(ui);
    }
    fn save(&self) -> Option<String> {
        serde_json::to_string(&(&self.s, &self.cleanup)).ok()
    }
    fn load(&mut self, saved: &str) {
        if let Ok((s, c)) = serde_json::from_str::<(RecSaved, CleanupSettings)>(saved) {
            self.s = s;
            self.cleanup = c.clamped();
        }
    }
}
