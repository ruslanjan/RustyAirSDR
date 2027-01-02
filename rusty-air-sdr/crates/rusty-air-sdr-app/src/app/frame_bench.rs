// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! CPU-side egui frame timings. Only the opt-in Airspy test uses radio hardware.
use super::*;
use std::time::Instant;

#[test]
#[ignore = "manual frame timings"]
fn measure_spectrum_frames() {
    for bins in [4096, 65536] {
        let mut r = Rig::new();
        r.app.s.source.kind = SourceType::RtlUsb;
        r.app.s.prefs.middle_80 = true;
        Arc::make_mut(&mut r.app.snap).spectrum = crate::widgets::auto_levels_probe::band(bins, 0.25, 0.002, 12.0);
        for _ in 0..200 {
            r.run(vec![]);
        }
        let p = r.in_spectrum(100e6);
        for action in ["live", "tune", "pan", "zoom"] {
            if action == "tune" {
                r.move_to(p);
                r.button(p, PointerButton::Primary, true);
            }
            let mut micros = vec![];
            let mut uploads = vec![];
            for i in 0..100 {
                let step = (i % 20i32 - 10).abs() as f32;
                if action == "pan" {
                    r.app.s.center += 20_000.0;
                    Arc::make_mut(&mut r.app.snap).center = r.app.s.center;
                } else if action == "zoom" {
                    r.app.s.zoom = 1.0 + step * 0.2;
                }
                let start = Instant::now();
                if action == "tune" {
                    r.move_to(p + vec2(step * 6.0, 0.0));
                } else {
                    r.run(vec![]);
                }
                micros.push(start.elapsed().as_micros());
                uploads.push(r.upload);
            }
            if action == "tune" {
                r.button(p, PointerButton::Primary, false);
            }
            micros.sort_unstable();
            uploads.sort_unstable();
            println!("{bins} {action} us p50 {} p95 {} p99 {} texture bytes p50 {} p95 {}",
                micros[49], micros[94], micros[98], uploads[49], uploads[94]);
        }
    }
}

/// No source needs to run. Use an initialized engine to exercise the
/// same saved-setting synchronizer as live frames.
#[test]
#[ignore = "manual control timings"]
fn measure_setting_sync() {
    let mut r = Rig::new();
    r.app.spawn_engine(false);
    assert!(r.app.engine.is_ok());
    let mut medians = Vec::new();
    for modes in [0, 64, 400] {
        for i in 0..modes {
            let params = (0..24).map(|k| (format!("parameter{k}"), format!("value{k}"))).collect();
            r.app.s.params.insert(format!("inactive{i}"), params);
        }
        r.app.sync();
        let mut times = Vec::new();
        for _ in 0..100 {
            let start = Instant::now();
            r.app.sync();
            times.push(start.elapsed().as_nanos());
        }
        times.sort_unstable();
        println!("{modes} inactive modes, setting sync ns p50 {} p95 {}", times[49], times[94]);
        medians.push(times[49]);
    }
    assert!(medians[2] < 10 * medians[0] + 10_000, "sync still scales with inactive modes");
}

/// Exercise UI updates with history, a text filter and changing receiver events.
#[test]
#[ignore = "manual live call frame timings"]
fn measure_call_frames() {
    use rusty_air_sdr_core::Decode;
    for n in [100, 2000] {
        let mut r = Rig::new();
        r.app.show_tab(Some("calls:tetra"));
        Arc::make_mut(&mut r.app.snap).mode = Some(ModeId("tetra"));
        let event = |id| Decode::new(ModeId("tetra"), "call").field("call_id", id)
            .field("talkgroup", id).field("network", "test").field("timeslot", 3)
            .field("voice_frames", 25).field("duration_s", "1.0")
            .field("wide_freq_hz", 394000000);
        for id in 1..=n {
            r.app.calls.push(&[event(id)]);
        }
        r.app.calls.search = "tetra ended".into();
        assert_eq!(r.app.calls.len(), n as usize);
        for live in [false, true] {
            let mut times = Vec::new();
            for i in 1..=110 {
                let start = Instant::now();
                if live {
                    r.app.calls.push(&[event(n + i)]);
                }
                r.run(vec![]);
                if i > 10 {
                    times.push(start.elapsed().as_micros());
                }
            }
            times.sort_unstable();
            println!("calls {n} incoming {live} us p50 {} p95 {} p99 {}", times[49], times[94], times[98]);
        }
    }
}

#[test]
#[ignore = "manual panel dispatch and settings serialization timings"]
fn measure_panel_dispatch() {
    let mut r = Rig::new();
    r.app.s.mode = ModeId("usb");
    let rx = rusty_air_sdr_modes::registry::receiver(ModeId("usb")).unwrap();
    let snap = Arc::make_mut(&mut r.app.snap);
    snap.mode = Some(ModeId("usb"));
    snap.params = rx.params();
    assert!(snap.params.iter().any(|p| p.key == "detector"));
    r.app.s.follow_calls = true;
    for pending in [false, true] {
        let mut ns = Vec::new();
        for i in 0..210 {
            if pending {
                r.app.extras.edges.sent(ModeId("usb"), "detector", "CW");
                assert!(!r.app.follow_calls_here());
            }
            let start = Instant::now();
            r.app.run_panels(&r.ctx);
            if i >= 10 { ns.push(start.elapsed().as_nanos()); }
        }
        ns.sort_unstable();
        println!("{} panels pending {pending} ns p50 {} p95 {}", r.app.panels.len(), ns[99], ns[189]);
    }
    let mut store = crate::settings_file::SettingsFile::default();
    let mut times = Vec::new();
    for _ in 0..100 {
        let start = Instant::now();
        r.app.save(&mut store);
        times.push(start.elapsed().as_micros());
    }
    times.sort_unstable();
    println!("save to memory us p50 {} p95 {}", times[49], times[94]);
}

/// Real receiver and audio output with egui CPU frames. No IQ is saved.
/// Choose one device per invocation. Bias is opt-in for the Mini only.
#[test]
#[ignore = "requires AIRSPY_UI_DEVICE and the chosen radio"]
fn measure_airspy_ui() {
    use std::time::Duration;
    let name = std::env::var("AIRSPY_UI_DEVICE").unwrap();
    let seconds = std::env::var("AIRSPY_UI_SECONDS").map_or(8, |s| s.parse::<u64>().unwrap());
    assert!((2..=3600).contains(&seconds));
    let device = match name.as_str() {
        "mini" => {
            let bias = std::env::var("AIRSPY_TEST_BIAS").unwrap();
            assert!(matches!(bias.as_str(), "on" | "off"));
            format!("airspy:bias={bias},freq=98M")
        }
        "hf" => "airspyhf:bias=off,freq=98M".to_owned(),
        _ => panic!("expected mini or hf"),
    };
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = RustyAirSdrApp::new(&cc, Options { device: Some(device), no_engine: true, ..Options::default() });
    app.s.muted = true;
    app.s.center = 98e6;
    app.s.mode = ModeId("fm");
    let mut frame = eframe::Frame::_new_kittest();
    let mut times = Vec::new();
    let mut notes = std::collections::BTreeSet::new();
    let mut first = None;
    let mut audio_busy = 0;
    let mut picture = 0;
    let mut pics = 0;
    let mut last = None;
    let mut max_gap = Duration::ZERO;
    let begin = Instant::now();
    app.spawn_engine(true);
    while begin.elapsed() < Duration::from_secs(seconds) {
        let start = Instant::now();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1024., 700.))),
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ui| app.ui(ui, &mut frame));
        let elapsed = start.elapsed();
        let snap = &app.snap;
        if snap.audio_opening { audio_busy += 1; }
        notes.extend(snap.source_notes.iter().cloned());
        if !snap.spectrum.is_empty() && picture != snap.spectrum_seq {
            if let Some(prev) = last.replace(start) {
                max_gap = max_gap.max(start.duration_since(prev));
            }
            first.get_or_insert(begin.elapsed());
            picture = snap.spectrum_seq;
            pics += 1;
        }
        if first.is_some() { times.push(elapsed.as_micros()); }
        std::thread::sleep(Duration::from_millis(16).saturating_sub(start.elapsed()));
    }
    app.engine.shutdown();
    assert!(pics > 20, "no live spectrum, error {:?}", app.snap.error);
    times.sort_unstable();
    let n = times.len();
    println!("duration {seconds}s, UI p99 {} us, frames over 16 ms {}",
        times[(n-1)*99/100], times.iter().filter(|&&us| us > 16000).count());
    println!("{name} rate {} first {first:?}, {pics} pictures, longest gap {max_gap:?}, {n} UI frames, us p50 {} p95 {} max {}, audio opening frames {audio_busy}, audio drops {}, other drops {}, notes {notes:?}, error {:?}",
        app.snap.sample_rate, times[n/2], times[(n-1)*95/100], times[n-1], app.snap.audio_dropped,
        app.snap.dropped.saturating_sub(app.snap.audio_dropped), app.snap.error);
}
