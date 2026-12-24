// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The Record section of the left panel, with the rows of the C++ app:
//! Record IQ with its format and SigMF; Record audio with its format; Skip
//! silence, Split and Keep recording; Library.

use super::*;
use std::time::{Duration, Instant};

const TIP_FORMAT: &str = "WAV: 16-bit, large. MP3: small (needs the LAME library, libmp3lame: see Troubleshooting). FM stereo stays stereo.";
const TIP_CALLS: &str = "Digital voice modes (DMR, P25, NXDN, dPMR, TETRA ...): each call that is heard is saved as its own file (WAV, or MP3 when that is the audio format) with a JSON file of its details, in the folder Calls/<date> of the recordings folder. Calls at the same time (the two DMR time slots) each get their own file. The file name has the time (UTC), the mode, the frequency, the talkgroup and the source. Encrypted calls are not decoded, so not recorded. Without this, the Calls tab saves single calls: Record or Save on a row.";
/// Why the record buttons are grey, and what the Record key says, while the receiver is stopped.
pub(super) const STOPPED: &str = "Press Start first: a stopped receiver gives nothing to record.";
const TIP_KEEP: &str = "Audio recording continues when you change the mode or the frequency, or stop the receiver. Off: it stops by itself then. The Stop button always works.";

/// What the user is told when nothing was recorded for `seconds`, because the app did not run.
pub(crate) fn pause_text(seconds: f64) -> String {
    let who = if cfg!(target_os = "android") { "Android paused the app" } else { "The app or the computer was paused" };
    format!("{who} for {seconds:.0} s: nothing was recorded in that time.")
}

/// The error `e` of the IQ (0) or the audio (1) recording, with its name.
fn error_line(which: usize, e: &str) -> Option<String> {
    let what = ["The IQ recording", "The audio recording"][which];
    (!e.is_empty()).then(|| format!("{what}: {e}"))
}

/// The errors of the IQ and the audio recording that the user was told.
#[derive(Default)]
pub(super) struct ErrorsTold {
    /// Each with the time at which it came.
    last: [(String, Option<Instant>); 2],
}

impl ErrorsTold {
    /// The two end some moments apart when the storage is full, and a notice replaces the one before it: so a new
    /// error is told together with the other one of the last seconds.
    const TOGETHER: Duration = Duration::from_secs(5);

    fn next(&mut self, errors: [String; 2], at: Instant) -> Option<String> {
        let mut new = false;
        for (last, e) in self.last.iter_mut().zip(errors) {
            if last.0 != e {
                new |= !e.is_empty();
                *last = (e, Some(at));
            }
        }
        let lines = self.last.iter().enumerate().filter(|(_, (_, t))| t.is_some_and(|t| at.saturating_duration_since(t) < Self::TOGETHER));
        let lines: Vec<String> = lines.filter_map(|(i, (e, _))| error_line(i, e)).collect();
        new.then(|| lines.join("\n"))
    }
}

impl RecorderPanel {
    /// The seconds that miss in the last IQ and audio recording because the app was paused.
    fn paused(&self) -> [f64; 2] {
        [self.iq.stats().paused, self.audio.stats().paused]
    }

    /// A pause is told once when it is over; the Record section keeps the line.
    pub(super) fn tell_pause(&mut self) {
        let p = self.paused();
        let new = (0..p.len()).map(|i| p[i] - self.pause_told[i]).fold(0.0, f64::max);
        if new > 0.0 {
            log::warn!("a recording has a gap: the app was paused for {new:.1} s");
            crate::filedlg::set_notice(pause_text(new));
        }
        self.pause_told = p;
    }

    /// A recording that ended by itself is told once: the Record section can be out of sight.
    pub(super) fn tell_error(&mut self) {
        let now = [self.iq.stats().error, self.audio.stats().error];
        if let Some(text) = self.errors_told.next(now, Instant::now()) {
            crate::filedlg::set_notice(text);
        }
    }

    /// Without "Keep recording", the audio recording ends when the mode or
    /// the frequency changes or the receiver stops (as in the C++ app). When
    /// the receiver follows its signal, as the fine tuning (AFC) of FM
    /// broadcast does, it is the same station: the recording goes on.
    /// True when a change ended it: `ended` has the text for the user.
    pub(super) fn keep_or_stop(&mut self, cx: &PanelCtx<'_>) -> bool {
        self.take_record_iq(cx);
        self.end_iq_with_receiver(cx.snapshot.running);
        use_shared(&mut self.s.dir);
        let folder = self.folder();
        if let Ok(mut d) = self.dir_out.lock()
            && *d != folder
        {
            *d = folder;
        }
        let freq = cx.center + cx.offset;
        let snap = cx.snapshot;
        let followed = std::mem::replace(&mut self.follow_seq, snap.follow_seq) != snap.follow_seq;
        // not when the user tuned in the same moment
        if followed && (freq - snap.center - snap.offset).abs() <= 1.0 {
            self.started.1 = freq;
        }
        if !self.audio.active() || self.s.keep {
            return false;
        }
        let changed = if cx.mode.0 != self.started.0 {
            "mode"
        } else if (freq - self.started.1).abs() > 1.0 {
            "frequency"
        } else if cx.snapshot.running {
            return false;
        } else {
            "" // the user pressed Stop
        };
        self.stop_audio();
        let done = self.audio.stats(); // after the stop, which writes what was left
        if !changed.is_empty() {
            let file = Path::new(&done.path).file_name().unwrap_or_default().to_string_lossy();
            let what = if done.files == 0 { "It has no sound, so no file.".into() } else { format!("Saved {file}.") };
            self.ended = format!("The {changed} changed, so the audio recording ended. {what} To record on after a change, tick Keep recording.");
        }
        !changed.is_empty()
    }

    /// "… paused …" until the next recording starts.
    pub(super) fn pause_line(&self, ui: &mut Ui) {
        let ([iq, audio], [iq_on, audio_on]) = (self.paused(), [self.iq.active(), self.audio.active()]);
        // the end of an older recording is not about the one that runs
        let p = if iq_on == audio_on { iq.max(audio) } else if iq_on { iq } else { audio };
        if p > 0.0 {
            ui.add(egui::Label::new(egui::RichText::new(pause_text(p)).color(ui.visuals().warn_fg_color)).wrap());
        }
    }

    /// A stopped receiver gives no more samples: end the IQ recording, so that
    /// its file and SigMF metadata are complete. A recording that a panel asked
    /// for just before the start of the receiver waits for that start.
    pub(super) fn end_iq_with_receiver(&mut self, running: bool) {
        if !self.iq.active() {
            self.iq_ran = false;
        } else if running {
            self.iq_ran = true;
        } else if self.iq_ran {
            self.iq.stop();
            self.iq_ran = false;
        }
    }

    /// Why a record button is grey, as text: a touch screen shows no hover text.
    pub(super) fn stopped_line(&self, ui: &mut Ui, running: bool) {
        if !running && !(self.iq.active() && self.audio.active()) {
            ui.weak(STOPPED);
        }
    }

    /// The folder the next recording goes to; an empty field means the default one.
    pub(super) fn folder(&self) -> String {
        folder_or(&self.s.dir, "Recordings")
    }

    pub(super) fn record_slot(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        let red = egui::Color32::from_rgb(220, 60, 50);
        let running = cx.snapshot.running;
        ui.horizontal(|ui| {
            let on = self.iq.active();
            let label = if on { egui::RichText::new("Stop IQ").color(red) } else { egui::RichText::new("Record IQ") };
            if ui.add_enabled(on || running, egui::Button::new(label).selected(on)).on_disabled_hover_text(STOPPED).on_hover_text("Record the radio's IQ samples to a file").clicked() {
                if on {
                    self.iq.stop();
                } else {
                    self.start_iq(cx);
                }
            }
            ui.add_enabled_ui(!on, |ui| {
                egui::ComboBox::from_id_salt("side-iq-fmt").selected_text(self.s.iq_format.clone()).width(64.0).show_ui(ui, |ui| {
                    for (n, _) in IQ_FORMATS {
                        ui.selectable_value(&mut self.s.iq_format, (*n).to_owned(), *n);
                    }
                });
            });
            ui.checkbox(&mut self.s.sigmf, "SigMF").on_hover_text("Write a SigMF metadata file beside the IQ file");
        });
        ui.horizontal(|ui| {
            let on = self.audio.active();
            let label = if on { egui::RichText::new("Stop audio").color(red) } else { egui::RichText::new("Record audio") };
            if ui.add_enabled(on || running, egui::Button::new(label).selected(on)).on_disabled_hover_text(STOPPED).on_hover_text(rec_scope::TIP).clicked() {
                if on {
                    self.stop_audio();
                } else {
                    self.start_audio(cx.mode.0, cx.center + cx.offset, &cx.snapshot.cleanup.settings);
                }
            }
            let mp3 = mp3_available();
            if !mp3 {
                self.s.format = AudioFormat::Wav;
            }
            ui.add_enabled_ui(!on, |ui| {
                egui::ComboBox::from_id_salt("side-audio-fmt")
                    .selected_text(self.s.format.name())
                    .width(64.0)
                    .show_ui(ui, |ui| {
                        for f in AudioFormat::ALL {
                            let off = f == AudioFormat::Mp3 && !mp3;
                            let r = ui.add_enabled(!off, egui::Button::selectable(self.s.format == f, f.name()));
                            if r.clicked() {
                                self.s.format = f;
                            }
                            r.on_disabled_hover_text("MP3 needs the LAME library (libmp3lame), which is not installed");
                        }
                    })
                    .response
                    .on_hover_text(TIP_FORMAT);
            });
        });
        self.stopped_line(ui, running);
        rec_scope::line(ui, cx.snapshot, rec_scope::RECORD);
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.s.gated, "Skip silence").on_hover_text("Save only while there is signal");
            ui.add_enabled(self.s.gated, egui::Checkbox::new(&mut self.s.split, "Split")).on_hover_text("One file for each transmission");
            ui.checkbox(&mut self.s.keep, "Keep recording").on_hover_text(TIP_KEEP);
        });
        ui.checkbox(&mut self.s.calls, "Record each call").on_hover_text(TIP_CALLS);
        if self.s.calls {
            let (files, now, last, err) = self.calls.status();
            let mut t = format!("calls: {files} saved");
            if !now.is_empty() {
                t += &format!(", recording {}", now.join(", "));
            } else if !last.is_empty() {
                t += &format!(", last {last}");
            }
            ui.weak(t);
            if !err.is_empty() {
                ui.colored_label(egui::Color32::LIGHT_RED, err);
            }
        }
        let (q, a) = (self.iq.stats(), self.audio.stats());
        if q.active {
            ui.weak(format!("IQ {:.1} s, {}", q.seconds, mb(q.bytes)));
        }
        if a.active {
            ui.weak(format!("audio {:.1} s, {} files", a.seconds, a.files));
        } else if !self.ended.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(&self.ended).weak()).wrap());
        }
        self.pause_line(ui);
        let own = Some(self.error.clone()).filter(|e| !e.is_empty());
        for e in [error_line(0, &q.error), error_line(1, &a.error), own].into_iter().flatten() {
            ui.colored_label(egui::Color32::LIGHT_RED, e);
        }
        // a touch screen shows no hover text, so the phone app tells the folder here
        if crate::filedlg::files_dir().is_some() {
            let calls = if self.s.calls { ", each call in its folder Calls" } else { "" };
            ui.weak(format!("Saved in {}{calls}", self.folder()));
        }
        ui.horizontal_wrapped(|ui| {
            use crate::widgets::phone_bar::small_button;
            if small_button(ui, "Library").on_hover_text("The recordings in the recordings folder: open one as the source").clicked() {
                cx.open_panel(LIBRARY_PANEL);
            }
            if small_button(ui, "Open folder").on_hover_text(format!("Open the recordings folder: {}", self.folder())).clicked() {
                crate::widgets::codecs::reveal(ui.ctx(), Path::new(&self.folder()));
            }
            if small_button(ui, "Recorder…").on_hover_text("Folder, names and the other recorder settings").clicked() {
                cx.open_panel("audio_recorder");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_air_sdr_core::ModeId;

    /// One tick of the recorder with the receiver on `freq` in `mode`, after `follow_seq` moves by the receiver.
    fn tick(p: &mut RecorderPanel, mode: &'static str, freq: f64, follow_seq: u64) {
        let snap = rusty_air_sdr_engine::Snapshot { running: true, sample_rate: 2.4e6, center: 89.604e6, follow_seq, ..Default::default() };
        let mut req = crate::panels::Requests::default();
        p.keep_or_stop(&PanelCtx {
            snapshot: &snap,
            new_decodes: &[],
            new_text: &[],
            mode: ModeId(mode),
            center: freq,
            offset: 0.0,
            station: &rusty_air_sdr_core::Station::default(),
            identify: None,
            identify_all: None,
            whole_span: false,
            follow_calls: false,
            muted: false,
            source: None,
            new_memories: &[],
            requests: &mut req,
        });
    }

    /// The fine tuning of FM broadcast moved the frequency some seconds after the start, and the recording ended.
    #[test]
    fn fine_tuning_does_not_end_the_recording_but_a_change_does_and_says_so() {
        let dir = std::env::temp_dir().join(format!("rec-afc-test-{}", std::process::id()));
        let mut p = RecorderPanel::default();
        p.s.dir = dir.to_string_lossy().into_owned();
        for (mode, freq, word) in [("wfm", 90.0e6, "The frequency changed"), ("nfm", 89.604e6, "The mode changed")] {
            tick(&mut p, "wfm", 89.6e6, 7);
            p.start_audio("wfm", 89.6e6, &CleanupSettings::default());
            assert!(p.audio.active() && p.ended.is_empty(), "{}", p.error);
            tick(&mut p, "wfm", 89.604e6, 8);
            tick(&mut p, "wfm", 89.604e6, 8);
            assert!(p.audio.active(), "the receiver moved by itself");
            tick(&mut p, mode, freq, 9); // also when the receiver moved in the same moment
            assert!(!p.audio.active());
            assert!(p.ended.starts_with(word), "{}", p.ended);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn two_recordings_that_fail_moments_apart_are_both_told() {
        let mut t = ErrorsTold::default();
        let t0 = Instant::now();
        let e = |iq: &str, audio: &str| [iq.to_owned(), audio.to_owned()];
        assert_eq!(t.next(e("", ""), t0), None);
        assert_eq!(t.next(e("full", ""), t0).unwrap(), "The IQ recording: full");
        assert_eq!(t.next(e("full", ""), t0), None, "told once");
        let both = t.next(e("full", "full"), t0 + Duration::from_millis(700)).unwrap();
        assert_eq!(both, "The IQ recording: full\nThe audio recording: full");
        // a new audio recording fails a minute later: the old IQ error is not repeated
        let later = t0 + Duration::from_secs(60);
        assert_eq!(t.next(e("full", ""), later), None);
        assert_eq!(t.next(e("full", "gone"), later).unwrap(), "The audio recording: gone");
    }
}
