// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! One receiver while the window draws nothing (`crate::away`): what it
//! does, one run without the window, and the stop from outside.

use super::RustyAirSdrApp;
use crate::away::Work;
use rusty_air_sdr_core::SourceKind;
use std::time::{Duration, Instant};

/// Most time for the last files when the process ends (Android waits some seconds).
const LAST_FILES: Duration = Duration::from_secs(2);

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

    /// The process ends: every file is closed.
    pub(crate) fn finish(&mut self) {
        eframe::App::on_exit(self, None);
        let end = Instant::now() + LAST_FILES;
        while self.recording() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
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
