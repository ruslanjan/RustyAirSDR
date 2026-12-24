// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The response of the radio over a capture leaves no dark band in every
//! step, also in a sweep of few steps or tuned beside the step centres, and
//! wide signals keep their level.

use super::*;
use rusty_air_sdr_core::Complex32;
use std::f64::consts::TAU;

const RATE: f64 = 2.4e6;
const PASSES: u32 = 20;

struct Air {
    seed: u32,
    /// The response ripples by about +-`ripple` dB, one and a half waves
    /// over the capture.
    ripple: f64,
    /// The response falls from the middle of the capture to its edges; about
    /// this many dB to the ends of a step (three eighths of the rate).
    droop: f64,
    /// Bands of noise (centre, width Hz) about 9 dB over the noise.
    wide: Vec<(f64, f64)>,
    /// A steady carrier this far from the centre of every capture (Hz).
    carrier: Option<f64>,
}

impl Air {
    fn rnd(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed as f32 / u32::MAX as f32 - 0.5
    }
    fn capture(&mut self, n: usize, centre: f64) -> Vec<Complex32> {
        // an echo of `d` samples is a ripple of d waves over the capture;
        // two samples: a dark band in both halves
        let g = (self.ripple / 8.686) as f32;
        let raw: Vec<Complex32> = (0..n + 4).map(|_| Complex32::new(self.rnd(), self.rnd()) * 1e-3).collect();
        // three taps [c 1 c]: 1 + 2 c cos(w)
        let r = 10f64.powf(self.droop / 20.0);
        let c = ((r - 1.0) / (2.0 + 2f64.sqrt() * r)) as f32;
        let mut x: Vec<Complex32> = (0..n).map(|i| raw[i + 2] + raw[i] * g + (raw[i + 1] + raw[i + 3]) * c).collect();
        for (f, w) in self.wide.clone() {
            if (f - centre).abs() >= RATE * 0.45 {
                continue;
            }
            // a carrier with random phase steps: noise about `w` wide
            let hold = (RATE / w).round() as usize;
            let mut a = Complex32::default();
            for (i, v) in x.iter_mut().enumerate() {
                if i % hold == 0 {
                    a = Complex32::new(self.rnd(), self.rnd()) * 1e-3;
                }
                *v += a * Complex32::from_polar(1.0, (TAU * (f - centre) * i as f64 / RATE).rem_euclid(TAU) as f32);
            }
        }
        if let Some(f) = self.carrier {
            for (i, v) in x.iter_mut().enumerate() {
                *v += Complex32::from_polar(1e-3, (TAU * f * i as f64 / RATE).rem_euclid(TAU) as f32);
            }
        }
        x
    }
}

/// The traces after [`PASSES`] passes.
/// `beside`: tune up to so far beside the step centres. `fixed`: a
/// recording, all steps at this centre.
fn scan(bands: &str, bin_hz: f64, air: &mut Air, beside: f64, fixed: Option<f64>) -> Traces {
    let r = RadioProfile { rate_hz: RATE, ..radio_profile("rtlsdr") };
    let mut c = to_config(&ScanProfile { bands: bands.into(), dwell_ms: 5.0, ..ScanProfile::default() }, false);
    c.bin_hz = bin_hz;
    let mut sc = FastScanner::new(&c, &r).unwrap();
    let hops = sc.plan().hops.clone();
    for p in 0..PASSES {
        sc.begin_pass();
        for (i, h) in hops.iter().enumerate() {
            let at = fixed.unwrap_or(h.center_hz + (f64::from(air.rnd()) * 2.0 * beside / sc.plan().bin_hz).round() * sc.plan().bin_hz);
            let x = air.capture(sc.plan().samples_per_hop, at);
            sc.process_hop(i, &x, at, f64::from(p) + i as f64 * 0.01);
        }
    }
    sc.traces().clone()
}

/// The averaged trace in means of 100 kHz (centre, dB).
fn run(bands: &str, bin_hz: f64, air: &mut Air, beside: f64, fixed: Option<f64>) -> Vec<(f64, f64)> {
    let t = scan(bands, bin_hz, air, beside, fixed);
    let k = (100e3 / t.bin_hz) as usize;
    (0..t.bins() / k)
        .filter(|b| t.avg[b * k..(b + 1) * k].iter().all(|&v| v > NO_DB))
        .map(|b| (t.freq_of(b * k + k / 2), t.avg[b * k..(b + 1) * k].iter().map(|&v| f64::from(v)).sum::<f64>() / k as f64))
        .collect()
}

fn spread(v: &[(f64, f64)]) -> f64 {
    let y = || v.iter().map(|p| p.1);
    y().fold(f64::MIN, f64::max) - y().fold(f64::MAX, f64::min)
}

#[test]
fn the_response_of_the_radio_makes_no_dark_bands() {
    // 2 and 3 steps, fine and default bins, tuned on and beside the
    // centre; and many steps tuned beside it
    for (bands, bin, beside) in
        [("453-456", 1e3, 0.0), ("453-457", 1e3, 0.0), ("453-457", 12.5e3, 0.0), ("453-457", 1e3, 150e3), ("440-457", 5e3, 150e3)]
    {
        let mut air = Air { seed: 7, ripple: 0.5, droop: 0.0, wide: vec![], carrier: None };
        let s = spread(&run(bands, bin, &mut air, beside, None));
        assert!(s < 0.45, "{bands} {bin} {beside}: {s:.2} dB left of 1.0");
    }
}

#[test]
fn a_response_that_falls_to_the_ends_of_the_steps_makes_no_bright_middles() {
    for (bands, beside) in [("453-456", 0.0), ("453-457", 0.0), ("453-457", 100e3), ("440-457", 100e3)] {
        for droop in [1.0, 2.0, 2.5, 3.0] {
            let mut air = Air { seed: 7, ripple: 0.0, droop, wide: vec![], carrier: None };
            let s = spread(&run(bands, 1e3, &mut air, beside, None));
            assert!(s < 0.6, "{bands} {beside}: {s:.2} dB left of {droop}");
        }
    }
}

#[test]
fn a_wide_signal_keeps_its_level() {
    for bands in ["453-456", "453-457"] {
        let level = |ripple: f64| {
            let mut air = Air { seed: 7, ripple, droop: 0.0, wide: vec![(453.6e6, 400e3)], carrier: None };
            let v = run(bands, 1e3, &mut air, 0.0, None);
            let at = |a: f64, b: f64| {
                let w: Vec<f64> = v.iter().filter(|p| p.0 > a && p.0 < b).map(|p| p.1).collect();
                w.iter().sum::<f64>() / w.len() as f64
            };
            at(453.5e6, 453.7e6) - at(454.3e6, 454.6e6)
        };
        let l = level(0.0);
        assert!(l > 6.0, "{bands}: the wide signal stands {l:.2} dB over the noise");
    }
}

#[test]
fn a_recording_is_not_flattened() {
    // both steps come from one capture: its wide signal is no filter shape
    let mut air = Air { seed: 7, ripple: 0.0, droop: 0.0, wide: vec![(454.6e6, 400e3)], carrier: None };
    let v = run("453.9-456.1", 1e3, &mut air, 0.0, Some(455.0e6));
    let s = spread(&v);
    assert!(s > 6.0, "{s:.2} dB");
}

#[test]
fn carriers_and_a_signal_as_wide_as_a_step_survive_in_one_to_four_steps() {
    for (steps, bands) in [(1, "453-454.7"), (2, "453-456"), (3, "453-458"), (4, "453-460")] {
        for beside in [0.0, 100e3] {
            if beside == 0.0 {
                // a carrier at the same place of every capture: the worst
                // case for a shape learned from the steps
                let mut air = Air { seed: 7, ripple: 0.0, droop: 0.0, wide: vec![], carrier: Some(300e3) };
                let top = scan(bands, 1e3, &mut air, 0.0, None).avg.iter().copied().fold(NO_DB, f32::max);
                // 1e-3 of full scale is -60 dB
                assert!((top + 60.0).abs() < 2.0, "{steps} steps: carrier {top:.1}");
            }
            // noise 1.4 MHz wide over the first step
            let mut air = Air { seed: 7, ripple: 0.0, droop: 0.0, wide: vec![(453.8e6, 1.4e6)], carrier: None };
            let v = run(bands, 1e3, &mut air, beside, None);
            let mean = |a: f64, b: f64| {
                let w: Vec<f64> = v.iter().filter(|p| p.0 > a && p.0 < b).map(|p| p.1).collect();
                w.iter().sum::<f64>() / w.len().max(1) as f64
            };
            if steps > 1 {
                let l = mean(453.6e6, 454.0e6) - mean(455.3e6, 455.8e6);
                assert!(l > 2.0, "{steps} steps, beside {beside}: {l:.2} dB");
            }
        }
    }
}

#[test]
fn signals_at_one_place_of_two_steps_cut_nothing_from_the_third() {
    // 3 steps 1.33 MHz apart, a signal 300 kHz over the middle of the first
    // two: the noise at that place of the third step stays level
    let (bands, bin) = ("453-457", 1e3);
    let c = {
        let r = RadioProfile { rate_hz: RATE, ..radio_profile("rtlsdr") };
        let mut c = to_config(&ScanProfile { bands: bands.into(), ..ScanProfile::default() }, false);
        c.bin_hz = bin;
        FastScanner::new(&c, &r).unwrap().plan().hops.iter().map(|h| h.center_hz).collect::<Vec<_>>()
    };
    assert_eq!(c.len(), 3);
    for beside in [0.0, 100e3] {
        let wide = c[..2].iter().map(|f| (f - 300e3, 150e3)).collect();
        let v = run(bands, bin, &mut Air { seed: 7, ripple: 0.0, droop: 0.0, wide, carrier: None }, beside, None);
        let last: Vec<(f64, f64)> = v.into_iter().filter(|p| p.0 > c[2] - 700e3).collect();
        let s = spread(&last);
        assert!(s < 0.6, "beside {beside}: {s:.2} dB");
    }
}

#[test]
fn many_steps_that_must_move_are_calibrated_too() {
    // tuned 125 kHz beside the DC spike, Relative BW 85 %: no step fits at
    // its centre
    let r = RadioProfile { rate_hz: RATE, usable_frac: 0.85, ..radio_profile("rtlsdr") };
    let mut c = to_config(&ScanProfile { bands: "440-460".into(), dwell_ms: 5.0, ..ScanProfile::default() }, false);
    c.bin_hz = 2e3;
    let pass30 = |mut air: Air| {
        let mut sc = FastScanner::new(&c, &r).unwrap();
        sc.set_lo_shift(125e3);
        let hops = sc.plan().hops.clone();
        assert!(hops.len() >= 5 && sc.tune_offset(0) != 0);
        for p in 0..30 {
            sc.begin_pass();
            for (i, h) in hops.iter().enumerate() {
                let at = h.center_hz + sc.tune_offset(i) as f64 * sc.plan().bin_hz;
                let x = air.capture(sc.plan().samples_per_hop, at);
                sc.process_hop(i, &x, at, f64::from(p) + i as f64 * 0.01);
            }
        }
        sc.traces().clone()
    };
    // the response falls 4 dB to the ends of a step
    let t = pass30(Air { seed: 7, ripple: 0.0, droop: 4.0, wide: vec![], carrier: None });
    let mean = |w: &[f32]| w.iter().map(|&x| f64::from(x)).sum::<f64>() / w.len() as f64;
    let v: Vec<(f64, f64)> = t.avg.chunks_exact(25).map(|w| (0.0, mean(w))).collect();
    let s = spread(&v);
    assert!(s < 0.9, "{s:.2} dB left of the roll-off");
    // a spur of the radio at one place of every capture (-60 dB): only the
    // calibration by bins takes it away
    let t = pass30(Air { seed: 7, ripple: 0.0, droop: 0.0, wide: vec![], carrier: Some(300e3) });
    let top = t.cur.iter().copied().fold(NO_DB, f32::max);
    assert!(top < -65.0, "the spur is still at {top:.1} dB");
}
