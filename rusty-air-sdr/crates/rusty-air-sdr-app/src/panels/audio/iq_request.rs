// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The recorder does the IQ requests of other panels
//! (`Requests::record_iq`, see `panels::iq_request`) and the Record key.

use super::*;

impl RecorderPanel {
    /// Start or stop the IQ recording when a panel asked for it.
    pub(super) fn take_record_iq(&mut self, cx: &PanelCtx<'_>) {
        match crate::panels::iq_request::take() {
            Some(true) if !self.iq.active() => self.start_iq(cx),
            Some(false) if self.iq.active() => self.iq.stop(),
            _ => {}
        }
        if crate::panels::iq_request::take_audio_toggle() {
            if self.audio.active() {
                self.stop_audio();
            } else if !cx.snapshot.running {
                (self.error, self.error_iq) = (record_slot::STOPPED.to_owned(), true);
            } else {
                self.start_audio(cx.mode.0, cx.center + cx.offset, &cx.snapshot.cleanup.settings);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_air_sdr_core::{ModeId, Station};

    #[test]
    fn the_record_key_of_a_stopped_receiver_says_why_it_records_nothing() {
        let mut p = RecorderPanel::default();
        let (snap, st) = (rusty_air_sdr_engine::Snapshot::default(), Station::default());
        let mut req = crate::panels::Requests::default();
        let cx = PanelCtx {
            snapshot: &snap,
            new_decodes: &[],
            new_text: &[],
            mode: ModeId("nfm"),
            center: 446e6,
            offset: 0.0,
            station: &st,
            identify: None,
            identify_all: None,
            whole_span: false,
            follow_calls: false,
            muted: false,
            source: None,
            new_memories: &[],
            requests: &mut req,
        };
        crate::panels::iq_request::post_audio_toggle();
        p.take_record_iq(&cx);
        assert!(!p.audio.active() && p.error == record_slot::STOPPED);
    }

    #[test]
    fn a_request_of_a_panel_starts_and_stops_the_iq_recording() {
        let dir = std::env::temp_dir().join(format!("iq-request-test-{}", std::process::id()));
        let mut p = RecorderPanel::default();
        p.s.dir = dir.to_string_lossy().into_owned();
        p.s.sigmf = false;
        let snap = rusty_air_sdr_engine::Snapshot { sample_rate: 2.4e6, ..Default::default() };
        let st = Station::default();
        let mut req = crate::panels::Requests::default();
        let cx = PanelCtx {
            snapshot: &snap,
            new_decodes: &[],
            new_text: &[],
            mode: ModeId("nfm"),
            center: 446e6,
            offset: 0.0,
            station: &st,
            identify: None,
            identify_all: None,
            whole_span: false,
            follow_calls: false,
            muted: false,
            source: None,
            new_memories: &[],
            requests: &mut req,
        };
        crate::panels::iq_request::post(Some(true));
        p.take_record_iq(&cx);
        assert!(p.iq.active(), "{}", p.error);
        p.take_record_iq(&cx);
        assert!(p.iq.active());
        crate::panels::iq_request::post(Some(false));
        p.take_record_iq(&cx);
        assert!(!p.iq.active());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_iq_recording_ends_with_the_receiver_but_waits_for_its_start() {
        let dir = std::env::temp_dir().join(format!("iq-stop-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("folder");
        let mut p = RecorderPanel::default();
        let start = |p: &mut RecorderPanel, name: &str| p.iq.start(&dir.join(name), IqRecOptions::default()).expect("starts");
        start(&mut p, "a.sigmf-data");
        p.end_iq_with_receiver(false);
        assert!(p.iq.active(), "asked for before the start");
        p.end_iq_with_receiver(true);
        assert!(p.iq.active());
        p.end_iq_with_receiver(false);
        assert!(!p.iq.active(), "the receiver stopped");
        // the next one waits for a start again
        start(&mut p, "b.sigmf-data");
        p.end_iq_with_receiver(false);
        assert!(p.iq.active());
        p.iq.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_empty_folder_field_shows_the_default_folder() {
        let mut p = RecorderPanel::default();
        p.s.dir = " ".into();
        assert_eq!(p.folder(), default_dir("Recordings"));
        p.s.dir = "/tmp/x".into();
        assert_eq!(p.folder(), "/tmp/x");
    }
}
