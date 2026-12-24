// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;
use rusty_air_sdr_core::ModeId;
use rusty_air_sdr_engine::Tuning;

fn tun(center: f64) -> Tuning {
    Tuning {
        mode: ModeId("fm"),
        center,
        offset: 0.0,
        source_rate: 10_000.0,
        channel_rate: 1000.0,
        dc_shift: 0.0,
    }
}

fn block(start: usize, n: usize) -> Vec<Complex32> {
    // a ramp, so the position of each sample can be checked
    (start..start + n)
        .map(|i| Complex32::new(((i % 200) as f32 - 100.0) / 127.0, 0.5))
        .collect()
}

fn feed(tap: &mut Box<dyn Tap>, t: &Tuning, from: usize, n: usize) {
    let mut ctx = TapCtx::default();
    let b = block(from, n);
    tap.event(
        &TapEvent::Iq {
            samples: &b,
            tuning: t,
        },
        &mut ctx,
    );
}

#[test]
fn ring_bounds_and_window() {
    let mut tm = TimeMachine::new();
    // 10 s at 10 kHz is 200 kB; a 16 MB budget holds it all
    assert_eq!(tm.configure(10.0, 10_000.0, 1, 16), 10.0);
    // 1 hour at 10 Msps does not fit in 16 MB: cut to the budget
    let w = tm.configure(3600.0, 10e6, 1, 16);
    assert!((w - 16.0 * 1_048_576.0 / 2.0 / 10e6).abs() < 1e-9);
    assert_eq!(tm.stats().bytes, 16 * 1_048_576);
    // decimation stretches the window
    let w4 = tm.configure(3600.0, 10e6, 5, 16);
    assert!((w4 - 4.0 * w).abs() < 1e-9);
    assert_eq!(tm.stats().stored_rate, 2.5e6);
    assert_eq!(tm.configure(0.0, 10e6, 1, 16), 0.0);
    assert!(!tm.stats().enabled);
}

#[test]
fn saves_the_window_around_a_trigger() {
    let d = std::env::temp_dir().join(format!("rusty-air-sdr-tm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let mut tm = TimeMachine::new();
    let mut tap = tm.tap();
    tm.configure(2.0, 10_000.0, 1, 16); // 20 000 samples
    let t = tun(100e6);
    for k in 0..5 {
        feed(&mut tap, &t, k * 10_000, 10_000); // 5 s: the ring wraps
    }
    let s = tm.stats();
    assert_eq!(s.filled_seconds, 2.0);
    let p = d.join("tm.cs8");
    tm.trigger(&p, 1.0, 0.5, 100e6, true).unwrap();
    assert!(tm.trigger(&p, 1.0, 0.5, 100e6, true).is_err()); // busy
    feed(&mut tap, &t, 50_000, 10_000);
    tm.wait();
    let s = tm.stats();
    assert_eq!(s.error, "");
    assert_eq!(s.saves, 1);
    assert_eq!(s.last_seconds, 1.5);
    let raw = std::fs::read(&p).unwrap();
    assert_eq!(raw.len(), 15_000 * 2);
    // the app closes while a save waits for the seconds after the trigger
    let q = d.join("end.cs8");
    tm.trigger(&q, 1.0, 60.0, 100e6, true).unwrap();
    tm.finish();
    let t0 = std::time::Instant::now();
    tm.wait();
    assert!(t0.elapsed().as_secs() < 2);
    assert_eq!((tm.stats().error.as_str(), tm.stats().last_seconds), ("", 1.0));
    assert_eq!(std::fs::metadata(&q).unwrap().len(), 10_000 * 2);
    // the first sample is sample 40 000 of the stream
    let want = block(40_000, 15_000);
    for (i, w) in want.iter().enumerate() {
        assert_eq!(raw[2 * i] as i8, q8(w.re), "sample {i}");
    }
    assert!(d.join("tm.sigmf-meta").exists());
    std::fs::remove_dir_all(d).ok();
}

#[test]
fn retune_forgets_the_history() {
    let mut tm = TimeMachine::new();
    let mut tap = tm.tap();
    tm.configure(2.0, 10_000.0, 1, 16);
    feed(&mut tap, &tun(100e6), 0, 10_000);
    assert_eq!(tm.stats().filled_seconds, 1.0);
    let mut ctx = TapCtx::default();
    tap.event(&TapEvent::Tuned(&tun(101e6)), &mut ctx);
    assert_eq!(tm.stats().filled_seconds, 0.0);
    let p = std::env::temp_dir().join(format!("rusty-air-sdr-tm-none-{}.cs8", std::process::id()));
    assert!(tm.trigger(&p, 5.0, 0.0, 0.0, false).is_err());
    tm.discard();
}

#[test]
fn decimation_averages() {
    let mut tm = TimeMachine::new();
    let mut tap = tm.tap();
    tm.configure(1.0, 10_000.0, 2, 16);
    let mut ctx = TapCtx::default();
    let x = [
        Complex32::new(0.5, -0.5),
        Complex32::new(0.0, f32::NAN),
        Complex32::new(1.0, 1.0),
    ];
    tap.event(
        &TapEvent::Iq {
            samples: &x,
            tuning: &tun(1.0),
        },
        &mut ctx,
    );
    let tap2 = tm.ring().unwrap();
    assert_eq!(tap2.head.load(Ordering::Relaxed), 1);
    assert_eq!(tap2.get(0), [q8(0.25) as u8, q8(-0.25) as u8]);
}

/// The clip of a full memory: the radio overwrites its oldest samples before the save thread reads them.
#[test]
fn a_full_memory_loses_only_what_was_overwritten() {
    let d = std::env::temp_dir().join(format!("rusty-air-sdr-tm-full-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let mut tm = TimeMachine::new();
    let mut tap = tm.tap();
    tm.configure(30.0, 10_000.0, 1, 16); // 300 000 samples: less than one block of the save
    let t = tun(100e6);
    for k in 0..31 {
        feed(&mut tap, &t, k * 10_000, 10_000);
    }
    let r = tm.ring().unwrap();
    // the radio is half a second into its next block: 5000 of the oldest samples can be gone
    r.filling.fetch_add(5000, Ordering::Relaxed);
    assert_eq!(r.oldest(), 15_000);
    let p = d.join("full.cs8");
    let before = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    tm.trigger(&p, 30.0, 0.0, 100e6, true).unwrap();
    tm.wait();
    let s = tm.stats();
    assert_eq!((s.error.as_str(), s.last_seconds, s.last_missing), ("", 29.5, 5000));
    let raw = std::fs::read(&p).unwrap();
    assert_eq!(raw.len(), 295_000 * 2);
    for (i, w) in block(15_000, 295_000).iter().enumerate() {
        assert_eq!(raw[2 * i] as i8, q8(w.re), "sample {i}");
    }
    // the metadata has the time of the first sample, not of the button
    let meta = std::fs::read_to_string(d.join("full.sigmf-meta")).unwrap();
    let time = |s: i64| Utc::from_unix(before - s).iso();
    assert!((28..=31).any(|s| meta.contains(&time(s))), "{meta} {}", time(30));
    std::fs::remove_dir_all(d).ok();
}
