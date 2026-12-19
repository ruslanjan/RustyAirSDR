// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What the panorama asks of the scan: a random step order, the kept part
//! of each capture, and small ranges (one or two steps) measured in full.

use super::*;
use crate::fastscan::{FastScanHandle, FastScanStart, FastScanTap, radio_profile};
use rusty_air_sdr_core::ModeId;
use rusty_air_sdr_engine::{Command, TapEvent, Tuning};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

const RATE: f64 = 2.4e6;
const BLOCK: usize = 16384;

fn scanner(bands: &str) -> FastScanner {
    let mut r = radio_profile("rtlsdr");
    r.rate_hz = RATE;
    let p = crate::fastscan::ScanProfile { bands: bands.into(), ..Default::default() };
    FastScanner::new(&crate::fastscan::to_config(&p, true), &r).unwrap()
}

#[test]
fn shuffle_keeps_every_step_once() {
    let mut s = scanner("100-140");
    let before = s.plan().order.clone();
    assert!(before.len() > 10);
    s.shuffle_order(12345);
    let a = s.plan().order.clone();
    assert_ne!(a, before, "the order changed");
    let mut sorted = a.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, before, "each step once");
    s.shuffle_order(999);
    assert_ne!(s.plan().order, a, "another seed, another order");
}

/// A radio that follows the centre at once, with one tone, as the engine
/// would drive the tap.
struct Radio {
    centre: f64,
    tones: Vec<(f64, f32)>,
    n: u64,
    seed: u64,
    centres: Vec<f64>,
}

impl Radio {
    fn tuning(&self) -> Tuning {
        Tuning { mode: ModeId("fm"), center: self.centre, offset: 0.0, source_rate: RATE, channel_rate: 48e3, dc_shift: 0.0 }
    }
    fn block(&mut self) -> Vec<Complex32> {
        (0..BLOCK)
            .map(|_| {
                let t = self.n as f64 / RATE;
                self.n += 1;
                self.seed = self.seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let r = (self.seed >> 40) as f32 / (1u64 << 24) as f32 - 0.5;
                let mut x = Complex32::new(r * 0.004, -r * 0.003);
                for &(f, a) in &self.tones {
                    let d = f - self.centre;
                    if d.abs() < RATE / 2.0 {
                        x += Complex32::from_polar(a, ((std::f64::consts::TAU * d * t) % std::f64::consts::TAU) as f32);
                    }
                }
                x
            })
            .collect()
    }
    fn run(&mut self, tap: &mut FastScanTap, h: &FastScanHandle, clock: &AtomicU64, blocks: usize) {
        for _ in 0..blocks {
            let tu = self.tuning();
            let mut out = Vec::new();
            tap.step(&TapEvent::Tuned(&tu), &mut out);
            let b = self.block();
            tap.step(&TapEvent::Iq { samples: &b, tuning: &tu }, &mut out);
            for c in out {
                if let Command::SetCenter(f) = c {
                    self.centre = f;
                    self.centres.push(f);
                }
            }
            clock.fetch_add((BLOCK as f64 / RATE * 1e6) as u64, Ordering::Relaxed);
            if !h.snapshot().running {
                return;
            }
        }
    }
}

fn tap() -> (FastScanTap, FastScanHandle, Arc<AtomicU64>) {
    let t = Arc::new(AtomicU64::new(1_700_000_000_000_000));
    let t2 = t.clone();
    let (tap, h) = FastScanTap::with_clock(Arc::new(move || t2.load(Ordering::Relaxed) as f64 / 1e6));
    (tap, h, t)
}

fn start(bands: &str, passes: u64) -> FastScanStart {
    let mut s = FastScanStart::bands(bands, radio_profile("rtlsdr"));
    s.max_passes = passes;
    s.profile.step_khz = 2.0;
    s
}

#[test]
fn a_range_narrower_than_one_step_is_measured_in_full() {
    for bands in ["100-101", "100-102.5", "100-104.5"] {
        let (mut tap, h, t) = tap();
        let mut r = Radio { centre: 90e6, tones: vec![(100.4e6, 0.05)], n: 0, seed: 3, centres: Vec::new() };
        assert!(h.start(start(bands, 3)));
        r.run(&mut tap, &h, &t, 4000);
        let s = h.snapshot();
        assert!(!s.running && s.pass == 3, "{bands}: {:?}", s.phase);
        let tr = s.traces.unwrap();
        assert!(tr.bin_hz < 2500.0, "{bands}: fine bins on a small range: {}", tr.bin_hz);
        assert!(tr.cur.iter().all(|&v| v > NO_DB), "{bands}: every bin measured");
        let peak = (0..tr.bins()).max_by(|&a, &b| tr.cur[a].total_cmp(&tr.cur[b])).unwrap();
        assert!((tr.freq_of(peak) - 100.4e6).abs() <= tr.bin_hz * 1.5, "{bands}: the tone at its frequency");
        assert_eq!(r.centre, 90e6, "{bands}: back to the centre of before");
    }
}

#[test]
fn shuffled_passes_visit_every_step_and_kept_part_sets_the_step() {
    let (mut tap, h, t) = tap();
    let mut r = Radio { centre: 90e6, tones: vec![], n: 0, seed: 5, centres: Vec::new() };
    let mut s = start("100-120", 2);
    s.shuffle = true;
    s.keep_frac = Some(0.5);
    assert!(h.start(s));
    r.run(&mut tap, &h, &t, 4000);
    let snap = h.snapshot();
    let p = snap.plan.unwrap();
    assert!((p.step_hz - RATE * 0.5).abs() < RATE * 0.01, "half of each capture: {}", p.step_hz);
    let hops = p.hops;
    let first: Vec<f64> = r.centres[..hops].to_vec();
    let mut sorted = first.clone();
    sorted.sort_by(f64::total_cmp);
    sorted.dedup();
    assert_eq!(sorted.len(), hops, "each step once in a pass");
    assert!(first.windows(2).any(|w| w[1] < w[0]), "not in frequency order: {first:?}");
    assert!(snap.traces.unwrap().cur.iter().all(|&v| v > NO_DB));
}
