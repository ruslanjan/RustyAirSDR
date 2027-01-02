// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the Transcripts window: headless frames, the settings of the
//! C++ app, and the captions that go beside a recording.

use super::stt_hub::*;
use super::stt_panel::TranscriptsPanel;
use super::*;
use crate::panels::Requests;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use rusty_air_sdr_core::{ModeId, Station};
use rusty_air_sdr_engine::Snapshot;
use rusty_air_sdr_voice::TranscriptEntry;
use rusty_air_sdr_voice::captions::CAPTION_STANDARDS;

fn with_cx<R>(mode: &'static str, running: bool, f: impl FnOnce(&mut PanelCtx<'_>) -> R) -> R {
    let snap = Snapshot { running, ..Snapshot::default() };
    let st = Station::default();
    let mut r = Requests::default();
    let mut cx = PanelCtx {
        snapshot: &snap,
        new_decodes: &[],
        new_text: &[],
        mode: ModeId(mode),
        center: 100e6,
        offset: 0.0,
        station: &st,
        identify: None,
        identify_all: None,
        whole_span: false,
        follow_calls: false,
        muted: false,
        source: None,
        new_memories: &[],
        requests: &mut r,
    };
    f(&mut cx)
}

fn entry(text: &str, channel: &str, freq: f64) -> TranscriptEntry {
    TranscriptEntry {
        wall: 1_800_000_000,
        freq_hz: freq,
        mode: "airband".into(),
        channel: channel.into(),
        text: text.into(),
        confidence: 0.91,
        ..Default::default()
    }
}

#[test]
fn defaults_are_those_of_the_cpp_app() {
    let s = SttSaved::default();
    assert!(s.enabled && s.airband && s.marine && s.other && s.cap && s.cap_save && !s.translate);
    assert_eq!((s.model.as_str(), s.lang.as_str(), s.threads, s.days, s.columns), ("tiny.en", "en", 2, 7, 0x75));
    assert_eq!(s.cap_modes.len(), 23);
    assert_eq!((s.cap_style.size_pct, s.cap_style.bg_alpha, s.cap_style.lines, s.cap_style.top), (100, 75, 2, false));
    let mut t: SttSaved = serde_json::from_str(r#"{"threads":99,"days":0,"columns":4095,"cap_modes":["fm","nope"]}"#).unwrap();
    t.clamp();
    assert_eq!((t.threads, t.days, t.columns, t.cap_modes.len()), (8, 1, 0x7f, 1));
    assert!(!SttRun::translation_supported(&s), "English, an English-only model");
    let multi = SttSaved { lang: "auto".into(), model: "base".into(), ..SttSaved::default() };
    assert!(SttRun::translation_supported(&multi));
    assert!(!SttRun::translation_supported(&SttSaved { model: "base.en".into(), ..multi }));
}

#[test]
fn window_shows_the_settings_and_the_rows() {
    let hub = SttHub::new();
    hub.store.add(entry("Speedbird 472 contact London", "118.700", 118.7e6));
    hub.store.add(entry("Securite securite", "Marine VHF", 156.8e6));
    let mut p = TranscriptsPanel::new(hub);
    p.s.privacy_accepted = true;
    p.s.show_settings = true;
    let mut h = Harness::builder().with_size(egui::vec2(1000.0, 900.0)).build_ui_state(
        |ui, p: &mut TranscriptsPanel| with_cx("fm", false, |cx| p.ui(ui, cx)),
        p,
    );
    h.run();
    for l in [
        "Hide settings", "Transcribe speech", "Airband channels", "Marine VHF", "Audio (transcribe what I am listening to)",
        "Time (local)", "Confidence", "Translate to English", "CPU threads", "Keep transcripts (days)", "2 of 2",
        "Copy all shown", "Export txt", "Export srt", "Export json", "Export csv", "Delete all ...",
        "Speedbird 472 contact London", "Securite securite", "91%",
    ] {
        assert!(h.query_all_by_label(l).next().is_some(), "{l} is not shown");
    }
    h.get_by_label("Subtitles and captions").click();
    h.run();
    for c in CAPTION_STANDARDS {
        h.get_by_label(c.name);
    }
    for l in ["Make captions", "Save .srt and .vtt next to audio recordings", "Caption size, percent", "Background, percent", "Lines", "At the top of the picture"] {
        assert!(h.query_all_by_label(l).next().is_some(), "{l} is not shown");
    }
    h.get_by_label("DMR").click();
    h.run();
    assert_eq!(h.state().s.cap_modes.len(), 22);
    h.get_by_label("Speech model").click();
    h.run();
    for l in ["tiny.en (75 MB)", "small (466 MB)", "English-only models", "Multilingual models", "Open folder"] {
        h.get_by_label(l);
    }
    // the search
    h.state_mut().s.show_settings = false;
    h.state_mut().query_set("securite");
    h.run();
    h.get_by_label("1 of 2");
    assert!(h.query_by_label("Speedbird 472 contact London").is_none());
}

#[test]
fn privacy_notice_comes_first() {
    let mut h = Harness::builder().with_size(egui::vec2(900.0, 600.0)).build_ui_state(
        |ui, p: &mut TranscriptsPanel| with_cx("fm", false, |cx| p.ui(ui, cx)),
        TranscriptsPanel::new(SttHub::new()),
    );
    h.run();
    h.get_by_label("Before using transcripts");
    assert!(h.query_by_label("Show settings").is_none() && h.query_by_label("Hide settings").is_none(), "nothing to use before it");
    // no box over the app: the X of the window and the rest of the app stay usable
    assert!(h.ctx.memory(|m| m.top_modal_layer()).is_none());
    h.get_by_label("No, keep it off").click();
    h.run();
    assert!(!h.state().s.enabled && !h.state().s.cap && !h.state().s.privacy_accepted);
    h.get_by_label("Transcripts and captions are off. Accept to use them.");
    h.get_by_label("I understand and accept").click();
    h.run();
    let d = SttSaved::default();
    assert!(h.state().s.privacy_accepted && h.state().s.enabled == d.enabled && h.state().s.cap == d.cap);
    assert!(h.query_by_label("Before using transcripts").is_none());
}

#[cfg(unix)]
#[test]
fn status_routes_and_captions_beside_a_recording() {
    let hub = SttHub::new();
    let mut run = SttRun::new(hub.clone());
    let mut s = SttSaved { privacy_accepted: true, enabled: false, cap: false, ..SttSaved::default() };
    with_cx("fm", true, |cx| run.tick(&mut s, cx));
    assert_eq!(hub.status(), (0, "Transcription is off.".to_owned()));
    assert!(hub.captions_now().is_none());
    // a speech program that is there: captions run for FM
    let mut s = SttSaved { privacy_accepted: true, engine: EngineKind::Custom, custom_program: "/bin/sh".into(), ..SttSaved::default() };
    let mut run = SttRun::new(hub.clone());
    with_cx("fm", true, |cx| run.tick(&mut s, cx));
    assert!(hub.tr.has_engine() && hub.cap.has_engine());
    assert_eq!(hub.captions_now().unwrap().0.key, "fm");
    assert_eq!(hub.status().0, 0, "{:?}", hub.status());
    let dir = std::env::temp_dir().join(format!("rusty-air-sdr-stt-rec-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rec = dir.join("audio_fm.wav");
    assert_eq!(hub.record_stop(&rec), None, "no captions yet: no file");
    hub.track.on_audio(48_000, 48_000, 10_000);
    hub.record_start();
    hub.track.on_audio(5 * 48_000, 48_000, 15_000);
    hub.track.add(&TranscriptEntry { start_ms: 11_000, dur_sec: 2.0, text: "Good evening.".into(), ..Default::default() });
    assert_eq!(hub.record_stop(&rec), Some(dir.join("audio_fm.srt")));
    let srt = std::fs::read_to_string(dir.join("audio_fm.srt")).unwrap();
    assert!(srt.starts_with("1\n00:00:01,000 --> 00:00:03,000\nGood evening.\n"), "{srt}");
    assert!(std::fs::read_to_string(dir.join("audio_fm.vtt")).unwrap().starts_with("WEBVTT\n\n00:00:01.000"));
    // the setting off: nothing is written
    s.cap_save = false;
    let mut run = SttRun::new(hub.clone());
    with_cx("fm", true, |cx| run.tick(&mut s, cx));
    assert_eq!(hub.record_stop(&dir.join("other.wav")), None);
    // a mode with no captions, and the Audio source off
    s.other = false;
    let mut run = SttRun::new(hub.clone());
    with_cx("pocsag", true, |cx| run.tick(&mut s, cx));
    assert!(hub.captions_now().is_none());
    assert_eq!(hub.status().0, 2);
    // a program that is not there
    s.custom_program = "/nonexistent/speech".into();
    let mut run = SttRun::new(hub.clone());
    let start = std::time::Instant::now();
    while run.custom.poll(&s.custom_program).is_none() {
        assert!(start.elapsed().as_secs() < 5);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    with_cx("fm", true, |cx| run.tick(&mut s, cx));
    assert!(hub.status().1.contains("was not found"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The settings are on by default, so the answer in the window decides, not the settings.
#[cfg(unix)]
#[test]
fn nothing_is_transcribed_before_the_privacy_text_is_accepted() {
    let hub = SttHub::new();
    let mut s = SttSaved { engine: EngineKind::Custom, custom_program: "/bin/sh".into(), ..SttSaved::default() };
    assert!(s.enabled && s.cap && !s.privacy_accepted);
    with_cx("fm", true, |cx| SttRun::new(hub.clone()).tick(&mut s, cx));
    assert!(!hub.tr.has_engine() && !hub.cap.has_engine() && !hub.tr.config().enabled && !hub.cap.config().enabled);
    assert!(hub.captions_now().is_none() && hub.status().1.contains("waits for your answer"));
    assert!(s.enabled && s.cap, "the settings stay as they are for the time after");
    s.privacy_accepted = true;
    with_cx("fm", true, |cx| SttRun::new(hub.clone()).tick(&mut s, cx));
    assert!(hub.tr.has_engine() && hub.cap.has_engine() && hub.captions_now().is_some());
}

#[test]
fn idle_transcription_skips_program_lookup() {
    let hub = SttHub::new();
    let mut run = SttRun::new(hub.clone());
    let mut s = SttSaved {
        engine: EngineKind::Custom,
        custom_program: std::env::current_exe().unwrap().to_string_lossy().into_owned(),
        ..SttSaved::default()
    };
    with_cx("fm", true, |cx| run.tick(&mut s, cx));
    assert!(!run.custom.started(), "privacy-pending tick probed the program");
    s.privacy_accepted = true;
    s.enabled = false;
    s.cap = false;
    let mut run = SttRun::new(hub);
    with_cx("fm", true, |cx| run.tick(&mut s, cx));
    assert!(!run.custom.started(), "disabled tick probed the program");
}

#[test]
#[ignore = "manual timing of recurring speech engine checks on the UI thread"]
fn measure_program_lookup() {
    let mut run = SttRun::new(SttHub::new());
    for enabled in [false, true] {
        let s = SttSaved {
            enabled, cap: false, privacy_accepted: true, engine: EngineKind::Custom,
            custom_program: "rusty-air-sdr-missing-program-test".into(),
            ..SttSaved::default()
        };
        let mut ns = Vec::new();
        for _ in 0..100 {
            let start = std::time::Instant::now();
            run.apply(&s);
            ns.push(start.elapsed().as_nanos());
        }
        ns.sort_unstable();
        println!("enabled {enabled} apply ns p50 {} p95 {} max {}", ns[49], ns[94], ns[99]);
    }
}
