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

#[test]
fn tune_slack_keeps_the_step_in_the_capture_and_the_dc_spot_off_a_short_step() {
    // whole steps at the radio's own kept part: a little room each side
    let s = scanner("100-120");
    let (lo, hi) = s.tune_slack(1).expect("room beside a whole step");
    assert!(lo < 0 && hi > 0, "{lo}..{hi}");
    for d in [lo, hi] {
        let c = s.plan().hops[1].center_hz + d as f64 * s.plan().bin_hz;
        let (j0, j1, _) = s.hop_window(1, c).unwrap();
        assert_eq!((j0, j1), (0, s.plan().hops[1].n_bins), "the whole step at {d}");
    }
    // a range under half a capture: its DC spot stays above the step
    let s = scanner("100-100.5");
    let h = s.plan().hops[0];
    let lead = ((h.center_hz - h.lo_hz) / s.plan().bin_hz).round() as i64;
    assert!(lead >= h.n_bins as i64, "the plan keeps the spike off a short step");
    let (lo, _) = s.tune_slack(0).unwrap();
    assert!(lead + lo >= h.n_bins as i64, "the spike stays off it: {lead} {lo}");
}

#[test]
fn continuous_partitioning_moves_the_steps_and_keeps_the_tone_in_place() {
    let (mut tap, h, t) = tap();
    let mut r = Radio { centre: 90e6, tones: vec![(105.3e6, 0.05)], n: 0, seed: 7, centres: Vec::new() };
    let mut s = start("100-110", 3);
    s.continuous = true;
    assert!(h.start(s));
    r.run(&mut tap, &h, &t, 6000);
    let snap = h.snapshot();
    assert!(!snap.running && snap.pass == 3);
    let hops = snap.plan.unwrap().hops;
    // the same step (in order) lands on other centres in other passes
    let pass = |k: usize| r.centres[k * hops..(k + 1) * hops].to_vec();
    let (a, b) = (pass(0), pass(1));
    assert!(a.iter().zip(&b).any(|(x, y)| (x - y).abs() > 1.0), "{a:?} {b:?}");
    let tr = snap.traces.unwrap();
    assert!(tr.cur.iter().all(|&v| v > NO_DB), "every bin measured");
    let peak = (0..tr.bins()).max_by(|&a, &b| tr.cur[a].total_cmp(&tr.cur[b])).unwrap();
    assert!((tr.freq_of(peak) - 105.3e6).abs() <= tr.bin_hz * 1.5, "the tone at its frequency: {}", tr.freq_of(peak));
}

/// The radio as the engine drives it tuned `shift` Hz below the centre: a
/// tone in its band shows at its frequency, one under the capture's lower
/// end wraps to the upper end.
fn capture_beside(n: usize, rate: f64, centre: f64, shift: f64, tones: &[f64]) -> Vec<Complex32> {
    use std::f64::consts::TAU;
    let mut seed = 9u32;
    (0..n)
        .map(|i| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let r = seed as f32 / u32::MAX as f32 - 0.5;
            let mut x = Complex32::new(r, -r) * 1e-4;
            for &f in tones {
                let d = f - (centre - shift);
                if d.abs() < rate / 2.0 {
                    x += Complex32::from_polar(0.05, ((TAU * d * i as f64 / rate) % TAU) as f32);
                }
            }
            // mixed back by the shift
            x * Complex32::from_polar(1.0, ((-TAU * shift * i as f64 / rate) % TAU) as f32)
        })
        .collect()
}

#[test]
fn nothing_from_the_wrapped_edge_is_drawn_when_tuned_beside_the_dc_spike() {
    for rate in [1.024e6, 2.4e6] {
        for (shift, keep) in [(125e3, 0.75), (-125e3, 0.75), (89e3, 0.85)] {
            let mut r = radio_profile("rtlsdr");
            (r.rate_hz, r.usable_frac) = (rate, keep);
            let p = crate::fastscan::ScanProfile { bands: "100-106".into(), step_khz: 2.0, ..Default::default() };
            let mut s = FastScanner::new(&crate::fastscan::to_config(&p, false), &r).unwrap();
            s.set_lo_shift(shift);
            let (hop, bin) = (1, s.plan().bin_hz);
            let h = s.plan().hops[hop];
            let mut at = vec![s.tune_offset(hop)];
            at.extend(s.tune_slack(hop).map_or(vec![], |(lo, hi)| vec![lo, (lo + hi) / 2, hi]));
            for d in at {
                let c = h.center_hz + d as f64 * bin;
                // tones all over the part of the radio's band that wraps
                let end = c - shift.signum() * rate / 2.0;
                let tones: Vec<f64> = (1..12).map(|k| end - shift * f64::from(k) / 12.0).collect();
                let x = capture_beside(s.plan().samples_per_hop, rate, c, shift, &tones);
                s.reset_traces();
                s.process_hop(hop, &x, c, 1.0);
                let got = &s.traces().cur[h.first_bin..h.first_bin + h.n_bins];
                let top = got.iter().copied().fold(NO_DB, f32::max);
                assert!(top < -70.0, "{rate} {shift} {keep}, tuned {d} bins beside: {top:.0} dB");
                // and the step is whole where it fits
                if keep * rate + shift.abs() < 0.95 * rate {
                    let w = s.hop_window(hop, c).unwrap();
                    assert_eq!((w.0, w.1), (0, h.n_bins), "{rate} {shift} {keep} {d}");
                }
            }
        }
    }
}

#[test]
fn continuous_partitioning_stays_off_the_roll_off() {
    let mut s = scanner("100-120");
    let n = s.plan().fft_size as i64;
    for shift in [0.0, 125e3, -125e3] {
        s.set_lo_shift(shift);
        let sb = (shift / s.plan().bin_hz).round() as i64;
        let (lo, hi) = s.tune_slack(1).expect("room");
        assert!(hi - lo >= n / 40, "{shift}: {lo}..{hi}");
        for d in [lo, hi] {
            let c = s.plan().hops[1].center_hz + d as f64 * s.plan().bin_hz;
            let (_, _, base) = s.hop_window(1, c).unwrap();
            let top = base + s.plan().hops[1].n_bins as i64;
            // in the radio's band, which lies `sb` bins below the capture's
            assert!(base + sb >= n / 10 - 1 && top + sb <= n - n / 10 + 1, "{shift} {d}: {base}..{top} of {n}");
        }
    }
}

#[test]
fn a_discrete_step_that_must_move_stays_off_the_roll_off() {
    // 1.024 MS/s, tuned 125 kHz beside: a whole step does not fit at its centre
    for (rate, shift, moves) in [(1.024e6, 125e3, true), (1.024e6, -125e3, true), (2.4e6, 125e3, false), (1.024e6, 0.0, false)] {
        let mut r = radio_profile("rtlsdr");
        r.rate_hz = rate;
        let p = crate::fastscan::ScanProfile { bands: "440-460".into(), step_khz: 2.0, ..Default::default() };
        let mut s = FastScanner::new(&crate::fastscan::to_config(&p, false), &r).unwrap();
        s.set_lo_shift(shift);
        let (n, bin) = (s.plan().fft_size as i64, s.plan().bin_hz);
        let sb = (shift / bin).round() as i64;
        assert!(s.plan().hops.len() >= 5);
        for hop in 0..s.plan().hops.len() {
            let h = s.plan().hops[hop];
            let d = s.tune_offset(hop);
            assert_eq!(d != 0, moves, "{rate} {shift} step {hop}: {d}");
            if moves {
                let (_, _, base) = s.hop_window(hop, h.center_hz + d as f64 * bin).unwrap();
                let top = base + h.n_bins as i64;
                assert!(base + sb >= n / 10 - 1 && top + sb <= n - n / 10 + 1, "{shift} step {hop}: {base}..{top} of {n}");
            }
        }
    }
}
