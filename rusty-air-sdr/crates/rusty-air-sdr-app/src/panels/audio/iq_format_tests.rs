// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;
use rusty_air_sdr_core::{Complex32, Source as _, SourceControls, Station};
use rusty_air_sdr_engine::{TapCtx, TapEvent, Tuning};

/// A radio of `bits` that runs at `rate`.
fn radio(bits: u8, rate: f64) -> Snapshot {
    Snapshot { running: true, sample_rate: rate, controls: Some(SourceControls { bits, ..Default::default() }), ..Default::default() }
}

fn with_cx<R>(snap: &Snapshot, f: impl FnOnce(&mut PanelCtx<'_>) -> R) -> R {
    let mut requests = crate::panels::Requests::default();
    f(&mut PanelCtx {
        snapshot: snap,
        new_decodes: &[],
        new_text: &[],
        mode: ModeId("nfm"),
        center: 7e6,
        offset: 0.0,
        station: &Station::default(),
        identify: None,
        identify_all: None,
        whole_span: false,
        follow_calls: false,
        muted: false,
        source: None,
        new_memories: &[],
        requests: &mut requests,
    })
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rasdr_iq_format_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn feed(tap: &mut Box<dyn rusty_air_sdr_engine::Tap>, x: &[Complex32], rate: f64) {
    let tuning = Tuning { mode: ModeId("nfm"), center: 7e6, offset: 0.0, source_rate: rate, channel_rate: 48e3, dc_shift: 0.0 };
    tap.event(&TapEvent::Iq { samples: x, tuning: &tuning }, &mut TapCtx::default());
}

/// A recorder after a recording from a radio that gave zeros.
pub(in crate::panels::audio) fn recorded_nothing() -> RecorderPanel {
    let d = dir("nothing");
    let mut p = RecorderPanel::default();
    let mut tap = p.iq.tap();
    p.iq.start(&d.join("a.cs16"), IqRecOptions::default()).expect("starts");
    feed(&mut tap, &[Complex32::default(); 500], 384e3);
    p.iq.stop();
    let _ = std::fs::remove_dir_all(d);
    p
}

/// A recorder after a recording that lost a block and then came to its size limit.
pub(in crate::panels::audio) fn recorded_with_loss() -> RecorderPanel {
    let d = dir("loss");
    let mut p = RecorderPanel::default();
    let mut tap = p.iq.tap();
    p.iq.start(&d.join("a.cs16"), IqRecOptions { max_bytes: 6000, ..Default::default() }).expect("starts");
    let some = [Complex32::new(0.1, 0.1); 500];
    feed(&mut tap, &some, 384e3);
    // more than the queue can hold
    feed(&mut tap, &vec![Complex32::default(); rusty_air_sdr_audio::iqrec::QUEUE_BYTES / 8 + 1], 384e3);
    feed(&mut tap, &some, 384e3);
    p.iq.stop();
    let _ = std::fs::remove_dir_all(d);
    p
}

#[test]
fn eight_bit_file_guidance_respects_the_radio_and_the_recording_point() {
    let mut p = RecorderPanel::default();
    let mode = ModeId("am");
    let hf = radio(0, 912e3);
    let rtl = radio(8, 2.4e6);
    assert_eq!(p.iq_precision_warning(&hf, mode), None);
    for format in ["cu8", "cs8"] {
        p.s.iq_format = format.into();
        assert!(p.iq_precision_warning(&hf, mode).unwrap().contains("Auto (cf32)"));
        assert_eq!(p.iq_precision_warning(&rtl, mode), None);
        p.s.iq_channel = true;
        assert!(p.iq_precision_warning(&rtl, mode).unwrap().contains("Auto (cs16)"));
        p.s.iq_channel = false;
        assert_eq!(p.s.iq_format, format);
    }
    p.s.iq_format = "cs16".into();
    assert_eq!(p.iq_precision_warning(&hf, mode), None);
}

#[test]
fn a_loss_and_the_size_limit_are_told_in_plain_words() {
    let q = recorded_with_loss().iq.stats();
    assert_eq!(lost_text(&q).as_deref(), Some("Lost 21.8 s of IQ: the storage is too slow. Use a smaller format or a lower sample rate."));
    assert_eq!(limit_text(&q).as_deref(), Some("The IQ recording ended at its size limit of 4 GB."));
    let good = recorded_nothing().iq.stats();
    assert_eq!((lost_text(&good), limit_text(&good)), (None, None));
}

/// The recording ended while the user was on another tab, and only the Record section said so.
#[test]
fn the_size_limit_is_told_once() {
    let mut p = recorded_with_loss();
    assert!(!p.limit_told);
    p.tell_end();
    assert!(p.limit_told);
    // the next recording can come to it too
    let d = dir("limit-again");
    p.iq.start(&d.join("b.cs16"), IqRecOptions::default()).expect("starts");
    p.tell_end();
    assert!(!p.limit_told);
    p.iq.stop();
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_old_default_becomes_auto_and_another_choice_stays() {
    let mut p = RecorderPanel::default();
    assert_eq!(p.s.iq_format, AUTO);
    let saved = p.save().expect("saves");
    for (old, new) in [("cs8", AUTO), ("cu8", "cu8"), ("cs16", "cs16"), ("cf32", "cf32")] {
        let mut v: serde_json::Value = serde_json::from_str(&saved).expect("json");
        let o = v[0].as_object_mut().expect("the recorder");
        o.remove("iq_file_format").expect("the new key");
        assert!(!o.contains_key("iq_format"), "a new version does not write the old key");
        o.insert("iq_format".into(), old.into());
        p.load(&v.to_string());
        assert_eq!(p.s.iq_format, new, "{old}");
    }
    // cs8 is a choice now
    p.s.iq_format = "cs8".into();
    let saved = p.save().expect("saves");
    let mut q = RecorderPanel::default();
    q.load(&saved);
    assert_eq!(q.s.iq_format, "cs8");
}

#[test]
fn record_iq_names_the_file_by_what_auto_takes() {
    let d = dir("name");
    let mut p = RecorderPanel::default();
    (p.s.dir, p.s.sigmf) = (d.to_string_lossy().into_owned(), false);
    for (bits, rate, channel, want) in [(8, 2.4e6, false, "cs8"), (0, 384e3, false, "cf32"), (0, 10e6, false, "cs16"), (8, 2.4e6, true, "cs16")] {
        p.s.iq_channel = channel;
        let snap = radio(bits, rate);
        with_cx(&snap, |cx| p.start_iq(cx));
        let q = p.iq.stats();
        assert!(q.active && q.path.extension().is_some_and(|e| e == want), "{} {:?}", p.error, q.path);
        p.iq.stop();
    }
    assert_eq!(p.auto_now(&Snapshot::default(), ModeId("nfm")), None, "no radio is open");
    assert_eq!((size_text(IqFormat::Cs8, 2.4e6), size_text(IqFormat::CF32, 10e6)), ("288 MB/min".into(), "4.8 GB/min".into()));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn an_empty_recording_is_told_once() {
    let mut p = recorded_nothing();
    let want = rusty_air_sdr_audio::Empty::Zeros(IqTapPoint::Radio);
    assert_eq!((p.iq.stats().empty, p.empty_told), (Some(want), None));
    p.tell_end();
    assert_eq!(p.empty_told, Some(want));
    // the next recording can be empty too
    let d = dir("again");
    p.iq.start(&d.join("b.cs16"), IqRecOptions::default()).expect("starts");
    p.tell_end();
    assert_eq!(p.empty_told, None);
    p.iq.stop();
    let _ = std::fs::remove_dir_all(d);
}

/// Rewind of a 16-bit radio: the clip of a weak signal, opened as File > Open IQ file does.
#[test]
fn a_clip_of_a_weak_signal_plays_back() {
    let d = dir("clip");
    let mut p = TimeMachinePanel::default();
    let on = serde_json::json!({"on": true, "seconds": 1.0, "pre": 1.0, "post": 0.0, "dir": d.to_string_lossy()});
    p.load(&on.to_string());
    let mut tap = p.tap();
    let hf = radio(0, 384e3);
    with_cx(&hf, |cx| p.tick(cx));
    let x: Vec<Complex32> = (0..40_000).map(|i| Complex32::from_polar(3.16e-4, i as f32 * 0.01)).collect();
    feed(&mut tap, &x, 384e3);
    // Stop: no radio is open, and the memory stays
    let stopped = Snapshot { sample_rate: 384e3, ..Default::default() };
    with_cx(&stopped, |cx| p.tick(cx));
    let st = p.stats();
    assert_eq!((st.format, (st.filled_seconds * 384e3).round()), (Some(IqFormat::CI16), 40_000.0));
    with_cx(&stopped, |cx| p.save_clip(cx, &st));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while p.stats().saves == 0 {
        assert!(std::time::Instant::now() < end, "{:?}", p.stats());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let clip = p.stats().last_path;
    assert!(clip.extension().is_some_and(|e| e == "cs16"), "{clip:?}");
    for path in [clip.clone(), clip.with_extension("sigmf-meta")] {
        let mut s = rusty_air_sdr_source::IqFileSource::open(&path, &Default::default()).expect("opens");
        assert_eq!((s.sample_rate(), s.controls().bits), (384e3, 0));
        let mut y = vec![Complex32::default(); x.len()];
        assert_eq!(s.read(&mut y).expect("reads"), x.len());
        assert!(x.iter().zip(&y).all(|(a, b)| (a - b).norm() < 5e-5), "{path:?}");
    }
    // the ring of an 8-bit radio
    with_cx(&radio(8, 384e3), |cx| p.tick(cx));
    assert_eq!(p.stats().format, Some(IqFormat::Cs8));
    let _ = std::fs::remove_dir_all(d);
}

/// A raw file has no other place for its rate and its frequency: a replay reads them from the name.
#[test]
fn the_name_of_a_channel_recording_has_the_channel() {
    let d = dir("channel");
    let mut p = RecorderPanel::default();
    (p.s.dir, p.s.sigmf) = (d.to_string_lossy().into_owned(), false);
    let snap = radio(8, 2.4e6);
    for (channel, center, rate) in [(false, 7e6, 2.4e6), (true, 7.3e6, 48e3)] {
        p.s.iq_channel = channel;
        with_cx(&snap, |cx| {
            cx.offset = 0.3e6;
            p.start_iq(cx);
        });
        let path = p.iq.stats().path;
        std::fs::write(&path, [1u8; 64]).expect("writes");
        let info = rusty_air_sdr_source::probe(&path, &Default::default()).expect("opens");
        assert_eq!((info.center, info.rate), (center, rate), "{path:?}");
        p.iq.stop();
    }
    let _ = std::fs::remove_dir_all(d);
}
