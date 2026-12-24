// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The width of a channel (finding F23: a 25 kHz TETRA carrier read 62-94
//! kHz, a 6 kHz channel 84-94 kHz, and the values moved pass to pass).
//! Signals as the band simulator makes them: 5 carriers over the width.

use super::*;
use rusty_air_sdr_core::Complex32;

/// (MHz, width Hz, level dBFS)
const SIGNALS: [(f64, f64, f32); 4] = [
    (400.3, 0.0, -45.0),
    (400.9, 6_000.0, -40.0),
    (401.5, 25_000.0, -35.0),
    (402.1, 60_000.0, -40.0),
];

fn carriers() -> Vec<(f64, f32)> {
    let mut v = Vec::new();
    for (mhz, w, db) in SIGNALS {
        let amp = 10f32.powf(db / 20.0);
        if w > 0.0 {
            for k in 0..5 {
                let f = mhz * 1e6 - w * 0.4 + w * 0.2 * f64::from(k);
                v.push((f, amp / 5f32.sqrt()));
            }
        } else {
            v.push((mhz * 1e6, amp));
        }
    }
    v
}

/// Widths of the channels after each of `passes` passes, by signal.
fn scan(step_khz: f64, passes: usize) -> Vec<Vec<f64>> {
    let mut r = radio_profile("bandsim");
    r.rate_hz = 2.4e6;
    let c = to_config(
        &ScanProfile {
            bands: "400-402.5".into(),
            step_khz,
            min_dur_s: 0.0,
            ..ScanProfile::default()
        },
        false,
    );
    let mut sc = FastScanner::new(&c, &r).unwrap();
    let hops = sc.plan().hops.clone();
    let cs = carriers();
    let (mut seed, mut t, mut n0) = (7u32, 10.0, 0u64);
    let mut out = vec![Vec::new(); SIGNALS.len()];
    for _ in 0..passes {
        sc.begin_pass();
        for (i, h) in hops.iter().enumerate() {
            let x: Vec<Complex32> = (0..sc.plan().samples_per_hop)
                .map(|n| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    let a = (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5;
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    let b = (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5;
                    let mut v = Complex32::new(a, b) * 0.003;
                    let tn = (n0 + n as u64) as f64 / r.rate_hz;
                    for &(f, amp) in &cs {
                        let d = f - h.center_hz;
                        if d.abs() < r.rate_hz * 0.45 {
                            let ph =
                                (std::f64::consts::TAU * d * tn).rem_euclid(std::f64::consts::TAU);
                            v += Complex32::from_polar(amp, ph as f32);
                        }
                    }
                    v
                })
                .collect();
            n0 += x.len() as u64;
            sc.process_hop(i, &x, h.center_hz, t);
            t += 0.01;
        }
        let ch = sc.channels(false);
        for (k, (mhz, _, _)) in SIGNALS.iter().enumerate() {
            if let Some(c) = ch.iter().find(|c| (c.hit.freq_hz - mhz * 1e6).abs() < 30e3) {
                out[k].push(c.hit.bw_hz);
            }
        }
    }
    out
}

#[test]
fn widths_are_near_the_signal_and_steady() {
    for step in [12.5, 25.0] {
        let w = scan(step, 4);
        // the tone and the 6 kHz channel: under one bin; 25 and 60 kHz near
        let lim = [(0.0, 8e3), (0.0, 13e3), (17e3, 33e3), (48e3, 72e3)];
        for (k, (lo, hi)) in lim.iter().enumerate() {
            assert_eq!(
                w[k].len(),
                4,
                "step {step}: signal {k} not seen in each pass: {w:?}"
            );
            for v in &w[k] {
                assert!(
                    v >= lo && v <= hi,
                    "step {step}: signal {k} reads {v} Hz: {w:?}"
                );
            }
            let (a, b) = w[k]
                .iter()
                .fold((f64::MAX, 0.0f64), |(a, b), v| (a.min(*v), b.max(*v)));
            assert!(
                b - a < 0.35 * step * 1e3,
                "step {step}: signal {k} moves {a}..{b}"
            );
        }
    }
}

/// A look at an FM station shows the sound of that moment: its centre moves by tens of kHz. A live sweep of 87.5 to
/// 108 MHz made two or three rows of most stations.
#[test]
fn an_fm_station_is_one_row_with_its_own_frequency() {
    let mut t = HitTracker::new(HitParams::default());
    let mut ev = Vec::new();
    let look = |hz: f64, bw: f64, snr: f32| Candidate { freq_hz: hz, bw_hz: bw, peak_db: -40.0, snr_db: snr };
    // 100.2 and 100.4 MHz are two stations, and the first look at 100.2 comes in two pieces
    let off = [-52e3, 38e3, -20e3, 55e3, -41e3, 12e3, 47e3, -39e3, 25e3, -18e3, 8e3, -15e3];
    for (i, o) in off.iter().enumerate() {
        let mut c = vec![look(100.2e6 + o, 18e3, 25.0), look(100.4e6 - 0.5 * o, 60e3, 18.0)];
        if i == 0 {
            c.insert(1, look(100.2e6 + 30e3, 9e3, 12.0));
        }
        t.observe(i as f64, 99.6e6, 101.0e6, &c, &mut ev);
    }
    assert_eq!(t.hits().len(), 2, "{:?}", t.hits());
    assert!((t.hits()[0].freq_hz - 100.2e6).abs() < 10e3, "{:?}", t.hits()[0]);
    assert!((t.hits()[1].freq_hz - 100.4e6).abs() < 10e3, "{:?}", t.hits()[1]);
    assert!((t.hits()[0].snr_db - 25.0).abs() < 0.1);
    // a locked station stays away though its looks move, and its neighbour does not
    let mut t = HitTracker::new(HitParams::default());
    t.set_filters(Vec::new(), vec![100.2e6], Vec::new());
    for (i, o) in off.iter().enumerate() {
        t.observe(i as f64, 99.6e6, 101.0e6, &[look(100.2e6 + o, 18e3, 25.0), look(100.4e6 + o, 18e3, 25.0)], &mut ev);
    }
    assert_eq!(t.hits().len(), 1, "{:?}", t.hits());
    assert!((t.hits()[0].freq_hz - 100.4e6).abs() < 10e3);
    // of two pieces in the first look the stronger one gives the frequency
    let mut t = HitTracker::new(HitParams::default());
    t.observe(0.0, 99.6e6, 101.0e6, &[look(100.15e6, 9e3, 12.0), look(100.21e6, 18e3, 25.0)], &mut ev);
    assert_eq!(t.hits().iter().map(|h| h.freq_hz).collect::<Vec<_>>(), [100.21e6]);
    // the 4 m band has narrow channels
    let mut t = HitTracker::new(HitParams::default());
    t.observe(0.0, 70e6, 71e6, &[look(70.3e6, 9e3, 20.0), look(70.35e6, 9e3, 25.0), look(70.4125e6, 9e3, 20.0)], &mut ev);
    assert_eq!(t.hits().len(), 3);
    // elsewhere two channels 25 kHz apart stay two
    let mut t = HitTracker::new(HitParams::default());
    t.observe(0.0, 440e6, 441e6, &[look(440.5e6, 8e3, 20.0), look(440.525e6, 8e3, 20.0)], &mut ev);
    assert_eq!(t.hits().len(), 2);
}
