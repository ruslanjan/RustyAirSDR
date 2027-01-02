// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Whole egui frames with a live spectrum. No GPU or radio hardware.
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
