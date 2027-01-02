// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! One receiver while the window draws nothing (`crate::away`): what it
//! does, one run without the window, and the stop from outside.

use super::RustyAirSdrApp;
use super::ending::{ask_all, wait_all};
use crate::away::Work;
use rusty_air_sdr_core::SourceKind;
use std::time::{Duration, Instant};

/// Most time for the last files of all receivers when the process ends (`ReceiverService.java` waits 4 seconds).
const LAST_FILES: Duration = Duration::from_millis(3200);
/// The settings get at least this after them, also when a file took all of its time.
const LAST_SETTINGS: Duration = Duration::from_millis(300);

/// The process ends: all receivers are told to close their files, and then all get the same [`LAST_FILES`]. A file
/// or a radio that takes longer is left to its thread, which goes on until Android ends the process: what a
/// recording wrote until its last save (each second) is good then. Gives the time that the
/// settings may still take, at least [`LAST_SETTINGS`].
/// Only the small files of [`ask_all`] have no limit.
pub(crate) fn finish_all(apps: &mut [RustyAirSdrApp]) -> Duration {
    let end = Instant::now() + LAST_FILES;
    ask_all(apps);
    wait_all(apps, end);
    apps.iter_mut().for_each(|a| a.engine.shutdown_by(end));
    end.saturating_duration_since(Instant::now()) + LAST_SETTINGS
}

impl RustyAirSdrApp {
    pub(crate) fn work(&self) -> Work {
        let alone = self.panels.iter().any(|p| p.uses_radio());
        let transmitting = self.panels.iter().find_map(|p| p.transmitting());
        let (_, what) = self.rx_summary();
        Work {
            receiving: self.running() || alone || self.sent.begun.is_some(),
            starting: !alone && (self.sent.begun.is_some() || self.snap.starting),
            waiting: !alone && self.snap.running && self.snap.failed,
            recording: self.recording(),
            transmitting: transmitting.is_some(),
            radio: transmitting.is_some() || !matches!(self.sent.source, None | Some(SourceKind::TestSignal(_) | SourceKind::File { .. })),
            what: transmitting.unwrap_or_else(|| if alone { "Sweep".to_owned() } else { what }),
        }
    }

    pub(crate) fn run_hidden(&mut self) {
        let ctx = self.egui_ctx.clone();
        self.background(&ctx);
    }

    /// The Stop button of the notification: the transmissions and the recordings first, then the receiver.
    pub(crate) fn stop_all(&mut self) {
        for p in &mut self.panels {
            p.stop_all();
        }
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use crate::app::Options;
    use crate::away::Workers;
    use crate::receivers::Receivers;
    use std::time::{Duration, Instant};

    /// Runs the receivers without a window until `f` holds.
    fn until(rx: &mut Receivers, what: &str, f: impl Fn(&mut Receivers) -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        while !f(rx) {
            assert!(Instant::now() < end, "{what}: {:?}", rx.work());
            rx.run_hidden();
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn receivers() -> Receivers {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        Receivers::new(&cc, Options { autostart: true, ..Options::default() })
    }

    #[test]
    fn the_receivers_work_and_stop_without_the_window() {
        let dir = std::env::temp_dir().join(format!("rusty-air-sdr-leave-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut rx = receivers();
        let to = serde_json::json!([{ "dir": dir }, {}]).to_string();
        for p in rx.first().panels.iter_mut().filter(|p| p.id() == "audio_recorder") {
            p.load(&to);
        }
        until(&mut rx, "it receives", |r| r.first().snap.running);
        let w = rx.work();
        assert_eq!(w.title(), "Receiving");
        assert!(!w.recording && !w.radio && w.what.contains("MHz"), "{w:?}");
        crate::panels::iq_request::post(Some(true));
        until(&mut rx, "it records", |r| r.work().recording);
        assert_eq!(rx.work().title(), "Receiving and recording");
        // The recorder advertises "active" before its worker receives the
        // first sample. Exercise Stop with actual IQ in the file.
        until(&mut rx, "first recorded samples", |_| {
            std::fs::read_dir(&dir).unwrap().flatten().any(|entry| {
                entry.path().extension().is_some_and(|ext| ext == "sigmf-data")
                    && entry.path().metadata().is_ok_and(|m| m.len() > 0)
            })
        });
        // the Stop button of the notification
        rx.stop_all();
        assert!(!rx.work().recording, "the recording ends at once");
        until(&mut rx, "it stopped", |r| !r.work().any());
        // the user swipes the app away: the WAV header has the length at once
        rx.first().start();
        assert!(rx.work().receiving, "at once: no frame can come after the tap on Start");
        assert_eq!(rx.work().title(), "Starting");
        until(&mut rx, "it receives again", |r| r.first().snap.running);
        crate::panels::iq_request::post_audio_toggle();
        until(&mut rx, "it records the sound", |r| r.work().recording);
        let end = Instant::now() + Duration::from_millis(500);
        until(&mut rx, "some sound", |_| Instant::now() > end);
        rx.finish();
        assert!(!rx.work().recording);
        let files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
        let with = |ext: &str| files.iter().find(|p| p.extension().is_some_and(|e| e == ext)).unwrap_or_else(|| panic!("{ext}: {files:?}"));
        assert!(with("sigmf-data").metadata().unwrap().len() > 0 && with("sigmf-meta").metadata().unwrap().len() > 0);
        let wav = std::fs::read(with("wav")).unwrap();
        let riff = u32::from_le_bytes(wav[4..8].try_into().unwrap());
        assert!(wav.len() > 44 && riff as usize == wav.len() - 8, "{riff} {}", wav.len());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The first step of the end: the files of all receivers are closed with no wait for one of them.
    #[test]
    fn the_files_close_when_the_receivers_are_only_told() {
        let dir = std::env::temp_dir().join(format!("rusty-air-sdr-told-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut rx = receivers();
        until(&mut rx, "it receives", |r| r.first().snap.running);
        // a recorder that only its engine can end
        let mut iq = rusty_air_sdr_audio::IqRecorder::new();
        rx.first().engine.add_tap(iq.tap()).unwrap();
        iq.start(&dir.join("x.cs8"), rusty_air_sdr_audio::IqRecOptions::default()).unwrap();
        until(&mut rx, "it records", |_| iq.stats().seconds > 0.1);
        super::ask_all(std::slice::from_mut(rx.first()));
        let end = Instant::now() + Duration::from_secs(20);
        while iq.stats().active {
            assert!(Instant::now() < end, "the recording goes on");
            std::thread::sleep(Duration::from_millis(5));
        }
        let meta = std::fs::read_to_string(dir.join("x.sigmf-meta")).unwrap();
        assert!(meta.contains("core:sample_count") && iq.stats().error.is_empty(), "{meta}");
        rx.finish();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A panel whose file takes very long.
    struct Slow(std::sync::Arc<std::sync::Mutex<Vec<(&'static str, Instant)>>>);

    impl crate::panels::Panel for Slow {
        fn id(&self) -> &'static str {
            "slow"
        }
        fn title(&self) -> &str {
            "Slow"
        }
        fn group(&self) -> crate::panels::PanelGroup {
            crate::panels::PanelGroup::Tools
        }
        fn ui(&mut self, _ui: &mut egui::Ui, _cx: &mut crate::panels::PanelCtx<'_>) {}
        fn exit(&mut self) {
            self.0.lock().unwrap().push(("told", Instant::now()));
        }
        fn exit_wait(&mut self, end: Instant) {
            self.0.lock().unwrap().push(("waits", end));
            std::thread::sleep(end.saturating_duration_since(Instant::now()));
        }
    }

    /// Files that are not closed in time, of two receivers: they have one deadline, not one each.
    #[test]
    fn all_receivers_have_the_same_time_for_their_last_files() {
        let mut rx = receivers();
        let apps = rx.two();
        let seen = std::sync::Arc::default();
        for app in apps.iter_mut() {
            app.panels.push(Box::new(Slow(std::sync::Arc::clone(&seen))));
        }
        let t0 = Instant::now();
        let left = super::finish_all(apps);
        // 3.2 s, and some for a slow test machine; two waits one after the other are 6.4 s
        assert!(t0.elapsed() < Duration::from_secs(6), "{:?}", t0.elapsed());
        assert_eq!(left, super::LAST_SETTINGS, "the settings still have time");
        let seen = seen.lock().unwrap();
        let what: Vec<_> = seen.iter().map(|s| s.0).collect();
        assert_eq!(what, ["told", "told", "waits", "waits"]);
        assert_eq!(seen[2].1, seen[3].1);
    }

    #[test]
    fn a_start_that_fails_is_not_work_for_long() {
        let mut rx = receivers();
        until(&mut rx, "it receives", |r| r.first().snap.running);
        rx.stop_all();
        until(&mut rx, "it stopped", |r| !r.work().any());
        rx.first().s.source.kind = crate::settings::SourceType::File;
        rx.first().s.source.file_path = "/no/such/file.wav".into();
        rx.first().start();
        assert!(rx.work().receiving);
        until(&mut rx, "it gave up", |r| !r.work().any());
    }

    /// The engine tries again until Stop, so this is work, but nothing is received.
    #[test]
    fn a_radio_that_does_not_answer_is_waited_for() {
        let mut rx = receivers();
        until(&mut rx, "it receives", |r| r.first().snap.running);
        rx.stop_all();
        until(&mut rx, "it stopped", |r| !r.work().any());
        // a port where nobody listens
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let source = &mut rx.first().s.source;
        (source.kind, source.rtl_host, source.rtl_port) = (crate::settings::SourceType::RtlTcp, "127.0.0.1".into(), port);
        rx.first().start();
        assert_eq!(rx.work().title(), "Starting");
        until(&mut rx, "it waits", |r| r.work().title() == "Waiting for the radio");
        rx.stop_all();
        until(&mut rx, "it stopped again", |r| !r.work().any());
    }
}
