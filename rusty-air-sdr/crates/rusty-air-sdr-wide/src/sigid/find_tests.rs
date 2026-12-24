// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Which signals of a span are found ([`find_regions`]), and what counts as
//! proof of a name.

use super::tests::{noise, of_mode, shaped_noise};
use super::*;

/// `mode`'s test signal at each of `at` Hz of a span of noise, `snr` dB over
/// the noise in 12.5 kHz.
fn side_by_side(mode: &str, fs: f64, at: &[f64], snr: f64, secs: f64) -> Vec<Complex32> {
    let (s, rate, _) = of_mode(mode, secs, 0.0);
    let p = s.iter().map(|v| v.norm_sqr()).sum::<f32>() / s.len() as f32;
    let mut y = Vec::new();
    rusty_air_sdr_dsp::Resampler::new(rate, fs).process(&s, &mut y);
    let amp = 0.01f32;
    let mut x = noise(y.len(), amp, 3);
    // the noise of `noise` is `amp` per part: 2 amp^2 over the span
    let want = 2.0 * amp * amp * (12.5e3 / fs * 10f64.powf(snr / 10.0)) as f32;
    let g = (want / p).sqrt();
    for (k, hz) in at.iter().enumerate() {
        // each its own piece of the signal
        let skip = k * 7919;
        for (i, v) in x.iter_mut().enumerate() {
            let a = std::f64::consts::TAU * (hz * i as f64 / fs).fract();
            *v += y[(i + skip) % y.len()] * Complex32::from_polar(g, a as f32);
        }
    }
    x
}

#[test]
fn channels_side_by_side_stay_apart() {
    let row = |n: i32, step: f64| (0..n).map(|k| f64::from(k) * step - 170e3).collect::<Vec<_>>();
    for (mode, fs, at, snr) in [
        ("dmr", 2.4e6, row(5, 25e3), 20.0),
        ("dmr", 2.4e6, row(3, 50e3), 25.0),
        ("dmr", 2.4e6, row(2, 50e3), 40.0),
        ("tetra", 2.4e6, row(3, 50e3), 20.0),
        ("dmr", 10e6, row(2, 200e3), 25.0),
        ("dmr", 10e6, row(2, 200e3), 40.0),
    ] {
        let x = side_by_side(mode, fs, &at, snr, 0.5);
        let mut r = find_regions(&x, fs, 24, 8.0);
        r.sort_by(|a, b| a.centre_hz.total_cmp(&b.centre_hz));
        assert!(r.iter().all(|r| r.bw_hz < 60e3), "{mode} {fs} {snr}: {r:?}");
        for hz in at {
            assert!(r.iter().any(|r| (r.centre_hz - hz).abs() < 4e3), "{mode} {fs} {snr} {hz}: {r:?}");
        }
    }
}

#[test]
fn a_carrier_near_the_centre_spike_does_not_hide_it() {
    let fs = 10e6;
    let mut x = noise(6_000_000, 0.02, 7);
    for (i, v) in x.iter_mut().enumerate() {
        let a = std::f64::consts::TAU * (120e3 * i as f64 / fs).fract();
        *v += Complex32::new(0.3, 0.0) + Complex32::from_polar(0.01, a as f32);
    }
    let r = find_regions(&x, fs, 12, 8.0);
    assert_eq!(r.len(), 2, "{r:?}");
    assert!(r[0].centre_hz.abs() < 3e3 && r[0].bw_hz < 30e3, "{r:?}");
    assert!((r[1].centre_hz - 120e3).abs() < 3e3, "{r:?}");
}

#[test]
fn a_low_hump_of_the_floor_is_no_signal() {
    for (w, rise) in [(400e3, 4.0), (1e6, 4.0), (400e3, 6.0)] {
        let x = shaped_noise(1 << 21, 2.4e6, w, rise);
        let r = find_regions(&x, 2.4e6, 12, 8.0);
        assert!(r.is_empty(), "{w} {rise}: {r:?}");
    }
}

#[test]
fn a_signal_that_fills_most_of_the_span_is_found() {
    // DAB at its own rate, and in the middle of 2.4 MS/s, with a centre spike
    for (mode, fs) in [("dab", 2.048e6), ("dab", 2.4e6), ("dvb", 10e6)] {
        let (s, rate, _) = of_mode(mode, 0.4, 0.0);
        let p = s.iter().map(|v| v.norm_sqr()).sum::<f32>() / s.len() as f32;
        let mut x = Vec::new();
        rusty_air_sdr_dsp::Resampler::new(rate, fs).process(&s, &mut x);
        let amp = (p / 200.0).sqrt();
        for (v, n) in x.iter_mut().zip(noise(s.len() * 3, amp, 9)) {
            *v += n + Complex32::new(amp, 0.0);
        }
        let width = rusty_air_sdr_modes::registry::info(rusty_air_sdr_modes::registry::lookup(mode).unwrap().info.id).unwrap().bandwidth;
        let r = find_regions(&x, fs, 12, 8.0);
        assert_eq!(r.len(), 1, "{mode} {fs}: {r:?}");
        assert!((0.8..1.2).contains(&(r[0].bw_hz / width)), "{mode} {fs}: {r:?}");
    }
    // the passband of a radio with a filter narrower than the span is none
    for w in [1.3e6, 1.6e6, 2.0e6] {
        let r = find_regions(&shaped_noise(1 << 21, 2.4e6, w, 17.0), 2.4e6, 12, 8.0);
        assert!(r.is_empty(), "{w}: {r:?}");
    }
}

#[test]
fn a_selection_beside_a_stronger_channel_is_the_channel_selected() {
    let fs = 2.4e6;
    let weak = side_by_side("tetra", fs, &[100e3], 18.0, 1.5);
    let strong = side_by_side("tetra", fs, &[125e3], 38.0, 1.5);
    let x: Vec<_> = weak.iter().zip(&strong).map(|(a, b)| a + b).collect();
    for half in [12.5e3, 14e3] {
        let r = identify_region(&x, fs, 392.7e6, 100e3 - half, 100e3 + half, &RadioInfo::default());
        assert!((r.f.centre_hz - 100e3).abs() < 2e3, "{half}: {}", to_text(&r));
        assert_eq!(r.cands[0].mode, Some(ModeId("tetra")), "{half}: {}", to_text(&r));
    }
}

#[test]
fn text_and_tones_are_no_proof() {
    for mode in ["hfdl", "sstv", "aprs"] {
        let (x, fs, rf) = of_mode(mode, 2.0, 0.001);
        let o = Options { rf_hz: rf, ..Options::default() };
        let plain = identify(&x, fs, &o);
        let r = identify_verified(&x, fs, &o, MAX_TRIES);
        for c in &r.cands {
            let Some(id) = c.mode.map(|m| m.0) else { continue };
            assert!(
                !(["psk31", "tones", "cubesat_telemetry"].contains(&id) && c.confidence > 0.9),
                "{mode}: {}",
                to_text(&r)
            );
        }
        assert!(plain.cands[0].mode == r.cands[0].mode || r.cands[0].decodes.is_some_and(|n| n > 0), "{mode}: {}", to_text(&r));
    }
}
