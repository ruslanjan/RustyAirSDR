// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The Record section of the left panel, with the rows of the C++ app:
//! Record IQ with its format and SigMF; Record audio with its format; Skip
//! silence, Split and Keep recording; Library.

use super::*;

const TIP_FORMAT: &str = "WAV: 16-bit, large. MP3: small (needs the LAME library, libmp3lame: see Troubleshooting). FM stereo stays stereo.";
const TIP_CALLS: &str = "Digital voice modes (DMR, P25, NXDN, dPMR, TETRA ...): each call that is heard is saved as its own file (WAV, or MP3 when that is the audio format) with a JSON file of its details, in the folder Calls/<date> of the recordings folder. Calls at the same time (the two DMR time slots) each get their own file. The file name has the time (UTC), the mode, the frequency, the talkgroup and the source. Encrypted calls are not decoded, so not recorded. Without this, the Calls tab saves single calls: Record or Save on a row.";
/// Why the record buttons are grey, and what the Record key says, while the receiver is stopped.
pub(super) const STOPPED: &str = "Press Start first: a stopped receiver gives nothing to record.";
pub(super) const TIP_SIGMF: &str = "Write a SigMF metadata file beside the IQ file";
const TIP_KEEP: &str = "Audio recording continues when you change the mode, the frequency or the second mode, or stop the receiver. Off: it stops by itself then. The Stop button always works.";

/// What became of a recording that ended; `failed`: the error is shown beside it. None: nothing to add to the error.
fn saved_text(what: &str, files: u32, seconds: f64, name: &str, failed: bool, gated: bool) -> Option<String> {
    let saved = if failed { "Saved until the error" } else { "Saved" };
    Some(match files {
        0 if failed => return None,
        0 if gated => format!("No {what} was saved: with Skip silence on, only a signal is, and none came."),
        0 => format!("No {what} was saved: nothing came while it recorded."),
        1 => format!("{saved}: {what}, {seconds:.1} s, {name}"),
        n => format!("{saved}: {what}, {seconds:.1} s in {n} files, the last is {name}"),
    })
}

fn saved_line(ui: &mut Ui, what: &str, path: &Path, files: u32, seconds: f64, failed: bool, gated: bool) {
    if path.as_os_str().is_empty() {
        return;
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if let Some(line) = saved_text(what, files, seconds, &name, failed, gated) {
        ui.add(egui::Label::new(egui::RichText::new(line).weak()).wrap()).on_hover_text(path.to_string_lossy());
    }
}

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
pub(super) struct ErrorsTold([String; 2]);

impl ErrorsTold {
    /// The lines of the errors that are new.
    fn next(&mut self, errors: [String; 2]) -> Vec<String> {
        let old = std::mem::replace(&mut self.0, errors);
        (0..2).filter(|i| old[*i] != self.0[*i]).filter_map(|i| error_line(i, &self.0[i])).collect()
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
        for line in self.errors_told.next(now) {
            // in one notice with the other recordings that a full storage ends
            crate::panels::late::failed(&line);
        }
    }

    /// Without "Keep recording", the audio recording ends when the mode or
    /// the frequency changes, when the second mode starts or stops to play or
    /// changes while it plays, or when the receiver stops. When
    /// the receiver follows its signal, as the fine tuning (AFC) of FM
    /// broadcast does, it is the same station: the recording goes on. It also
    /// goes on when a follower of calls moves the receiver or the second mode.
    /// True when a change ended it: `ended` has the text for the user.
    pub(super) fn keep_or_stop(&mut self, cx: &PanelCtx<'_>) -> bool {
        self.take_record_iq(cx);
        self.end_iq_with_receiver(cx.snapshot.running);
        // a recording that runs stays in its folder, also when the user allows the shared one now
        if !self.audio.active() && !self.iq.active() {
            use_shared(&mut self.s.dir);
        }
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
        let swapped = if snap.running { self.sound.change(snap, std::time::Instant::now()) } else { None };
        if !self.audio.active() || self.s.keep {
            return false;
        }
        let changed = if cx.mode.0 != self.started.0 {
            "The mode changed"
        } else if (freq - self.started.1).abs() > 1.0 {
            "The frequency changed"
        } else if let Some(why) = swapped {
            why
        } else if snap.running {
            return false;
        } else {
            "" // the user pressed Stop
        };
        self.stop_audio();
        let done = self.audio.stats(); // after the stop, which writes what was left
        if !changed.is_empty() {
            let file = Path::new(&done.path).file_name().unwrap_or_default().to_string_lossy();
            let what = if done.files == 0 { "It has no sound, so no file.".into() } else { format!("Saved {file}.") };
            self.ended = format!("{changed}, so the audio recording ended. {what} To record on after a change, tick Keep recording.");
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

    /// The same two switches, with the same names, in the left panel and in the Recorder window.
    pub(super) fn silence_switches(&mut self, ui: &mut Ui) {
        ui.checkbox(&mut self.s.gated, "Skip silence").on_hover_text("Save only while there is signal");
        ui.add_enabled(self.s.gated, egui::Checkbox::new(&mut self.s.split, "Split"))
            .on_hover_text("One file for each transmission")
            .on_disabled_hover_text("Turn Skip silence on first: without it there is one file");
    }

    /// Where the last recording went, until the next one starts.
    pub(super) fn saved_audio(&self, ui: &mut Ui) {
        let a = self.audio.stats();
        if !a.active && (self.error.is_empty() || self.error_iq) {
            saved_line(ui, "audio", &a.path, a.files, a.seconds, !a.error.is_empty(), self.s.gated);
        }
    }

    /// See [`Self::saved_audio`]. With an error of the start there is no line: it would read as the result of that start.
    pub(super) fn saved_iq(&self, ui: &mut Ui) {
        let q = self.iq.stats();
        if !q.active && (self.error.is_empty() || !self.error_iq) {
            saved_line(ui, "IQ", &q.path, u32::from(q.bytes > 0), q.seconds, !q.error.is_empty(), false);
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
        ui.horizontal_wrapped(|ui| {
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
                self.format_list(ui, "side-iq-fmt", cx);
            });
            ui.checkbox(&mut self.s.sigmf, "SigMF").on_hover_text(TIP_SIGMF);
        });
        self.iq_format_advice(ui, cx);
        ui.horizontal(|ui| {
            let on = self.audio.active();
            let label = if on { egui::RichText::new("Stop audio").color(red) } else { egui::RichText::new("Record audio") };
            if ui.add_enabled(on || running, egui::Button::new(label).selected(on)).on_disabled_hover_text(STOPPED).on_hover_text(rec_scope::TIP).clicked() {
                if on {
                    self.stop_audio();
                } else {
                    self.start_audio(cx.mode.0, cx.center + cx.offset, cx.snapshot);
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
            self.silence_switches(ui);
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
        self.saved_iq(ui);
        self.iq_warnings(ui);
        self.saved_audio(ui);
        // a touch screen shows no hover text, so the phone app tells the folder here
        if crate::filedlg::files_dir().is_some() {
            let calls = if self.s.calls { ", each call in its folder Calls" } else { "" };
            ui.weak(format!("Saved in {}{calls}", crate::filedlg::folder_text(&self.folder())));
            // it began before the user allowed the storage access
            for (what, on, path) in [("IQ", q.active, &q.path), ("audio", a.active, &a.path)] {
                if let Some(d) = path.parent().filter(|d| on && !d.as_os_str().is_empty() && *d != Path::new(&self.folder())) {
                    ui.weak(format!("The {what} recording that runs is saved in {}", crate::filedlg::folder_text(&d.to_string_lossy())));
                }
            }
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
    use rusty_air_sdr_engine::{SecondSpec, Snapshot};

    /// One tick of the recorder with the receiver on `freq` in `mode`, after `follow_seq` moves by the receiver.
    fn tick(p: &mut RecorderPanel, mode: &'static str, freq: f64, follow_seq: u64) {
        tick_on(p, mode, freq, &Snapshot { running: true, sample_rate: 2.4e6, center: 89.604e6, follow_seq, ..Default::default() });
    }

    /// One tick of the recorder; true when a change ended the recording.
    fn tick_on(p: &mut RecorderPanel, mode: &'static str, freq: f64, snap: &Snapshot) -> bool {
        let mut req = crate::panels::Requests::default();
        p.keep_or_stop(&PanelCtx {
            snapshot: snap,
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
        })
    }

    /// The fine tuning of FM broadcast moved the frequency some seconds after the start, and the recording ended.
    #[test]
    fn fine_tuning_does_not_end_the_recording_but_a_change_does_and_says_so() {
        let dir = std::env::temp_dir().join(format!("rec-afc-test-{}", std::process::id()));
        let mut p = RecorderPanel::default();
        p.s.dir = dir.to_string_lossy().into_owned();
        for (mode, freq, word) in [("wfm", 90.0e6, "The frequency changed"), ("nfm", 89.604e6, "The mode changed")] {
            tick(&mut p, "wfm", 89.6e6, 7);
            p.start_audio("wfm", 89.6e6, &rusty_air_sdr_engine::Snapshot::default());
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

    /// A second mode on `freq` that runs.
    fn second(mode: &'static str, freq: f64, audio: bool, call: bool) -> Snapshot {
        let mut s = Snapshot { running: true, sample_rate: 2.4e6, center: 89.6e6, ..Default::default() };
        s.second.spec = Some(SecondSpec { mode: ModeId(mode), freq, audio, call });
        s.second.active = true;
        s
    }

    /// The file went on with the sound of another station, under the name of the first one.
    #[test]
    fn a_change_of_the_second_mode_that_is_heard_ends_the_recording_and_says_so() {
        let dir = std::env::temp_dir().join(format!("rec-second-test-{}", std::process::id()));
        let first = Snapshot { running: true, sample_rate: 2.4e6, center: 89.6e6, ..Default::default() };
        let plays = second("wfm", 88.9e6, true, false);
        let starts = Snapshot { second: rusty_air_sdr_engine::SecondState { active: false, ..plays.second.clone() }, ..plays.clone() };
        let gone = "The second mode does not play any more";
        let cases = [
            (&plays, first.clone(), Some(gone)),
            (&plays, second("wfm", 88.9e6, false, false), Some(gone)),
            (&plays, second("wfm", 90.1e6, true, false), Some("The frequency of the second mode changed")),
            (&plays, second("nfm", 88.9e6, true, false), Some("The second mode changed")),
            (&first, plays.clone(), Some("The second mode plays now")),
            // it may not fit in the band: that shows only with the first samples
            (&first, starts.clone(), None),
            (&plays, second("dmr", 90.0e6, true, true), Some("The second mode changed")),
            // it is not heard
            (&first, second("wfm", 88.9e6, false, false), None),
            // the recording began just after Start
            (&starts, plays.clone(), None),
            // a follower goes from call to call
            (&first, second("dmr", 90.0e6, true, true), None),
        ];
        for keep in [false, true] {
            for (before, after, why) in &cases {
                let mut p = RecorderPanel::default();
                (p.s.dir, p.s.keep) = (dir.to_string_lossy().into_owned(), keep);
                p.start_audio("wfm", 89.6e6, before);
                assert!(!tick_on(&mut p, "wfm", 89.6e6, before) && p.audio.active(), "{}", p.error);
                let ends = why.is_some() && !keep;
                assert_eq!(tick_on(&mut p, "wfm", 89.6e6, after), ends, "{why:?}");
                assert_eq!(p.audio.active(), !ends);
                assert!(p.ended.starts_with(why.filter(|_| ends).unwrap_or_default()), "{}", p.ended);
                p.stop_audio();
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn following_calls_is_one_recording_until_the_user_changes_something() {
        let dir = std::env::temp_dir().join(format!("rec-follow-test-{}", std::process::id()));
        let first = Snapshot { running: true, sample_rate: 2.4e6, center: 425e6, ..Default::default() };
        let mut p = RecorderPanel::default();
        p.s.dir = dir.to_string_lossy().into_owned();
        p.start_audio("dmr", 425e6, &first);
        // calls in the capture, then one outside it: the follower tunes the radio there and back
        for (freq, snap) in [(425e6, second("dmr", 425.5e6, true, true)), (425e6, first.clone()), (425e6, second("dmr", 424.5e6, true, true)), (428e6, second("dmr", 428e6, true, true)), (425e6, first.clone())] {
            if (freq - p.started.1).abs() > 1.0 {
                p.follower_moved(freq);
            }
            assert!(!tick_on(&mut p, "dmr", freq, &snap) && p.audio.active(), "{}", p.ended);
        }
        // the second mode of the user, and a retune by the user
        assert!(tick_on(&mut p, "dmr", 425e6, &second("nfm", 425.5e6, true, false)));
        p.start_audio("dmr", 425e6, &first);
        assert!(tick_on(&mut p, "dmr", 425.1e6, &second("dmr", 425.5e6, true, true)));
        assert!(p.ended.starts_with("The frequency changed"), "{}", p.ended);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_ended_recording_says_what_was_saved() {
        let ok = |files, gated| saved_text("audio", files, 2.25, "a.wav", false, gated).unwrap();
        assert_eq!(ok(1, false), "Saved: audio, 2.2 s, a.wav");
        assert_eq!(ok(3, true), "Saved: audio, 2.2 s in 3 files, the last is a.wav");
        assert!(ok(0, false).contains("nothing came") && ok(0, true).contains("Skip silence"), "no name of a file that is not there");
        assert_eq!(saved_text("IQ", 0, 0.0, "x.cs8", true, false), None, "the error says it");
        assert!(saved_text("IQ", 1, 3.0, "x.cs8", true, false).unwrap().starts_with("Saved until the error"));
    }

    #[test]
    fn each_new_error_is_told_once() {
        let mut t = ErrorsTold::default();
        let mut next = |iq: &str, audio: &str| t.next([iq.into(), audio.into()]);
        assert!(next("", "").is_empty());
        assert_eq!(next("full", ""), ["The IQ recording: full"]);
        assert!(next("full", "").is_empty());
        assert_eq!(next("full", "full"), ["The audio recording: full"]);
        assert!(next("", "full").is_empty(), "a new recording");
        assert_eq!(next("full", "full"), ["The IQ recording: full"], "the same error of the next recording");
    }
}
