// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;
use std::f64::consts::TAU;

#[test]
fn sizes() {
    assert_eq!(sane_size(0), 256);
    assert_eq!(sane_size(1000), 1024);
    assert_eq!(sane_size(4096), 4096);
    assert_eq!(sane_size(usize::MAX), 65536);
}

#[test]
fn peak_at_right_bin() {
    let fs = 2.4e6;
    for (size, bin) in [(1024usize, 100i64), (4096, -700), (16384, 3)] {
        let mut s = Spectrum::new(size, fs, 25.0);
        let f = bin as f64 * fs / size as f64;
        let x: Vec<Complex32> = (0..200_000)
            .map(|i| {
                let ph = TAU * f * i as f64 / fs;
                Complex32::new(ph.cos() as f32, ph.sin() as f32)
            })
            .collect();
        assert!(s.take().is_none());
        s.push(&x);
        let frame = s.take().expect("frame");
        assert!(s.take().is_none());
        assert_eq!(frame.len(), size);
        let (imax, &pmax) = frame
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        assert_eq!(imax as i64, size as i64 / 2 + bin);
        assert!(pmax.abs() < 0.1, "peak {pmax} dBFS");
        assert!((s.bin_offset_hz(imax) - f).abs() < 1e-6);
        // Far from the tone: window side lobes are below -90 dB.
        let far = (imax + size / 4) % size;
        assert!(frame[far] < -90.0, "{}", frame[far]);
    }
}

#[test]
fn lower_rate_in_the_middle_of_a_hop() {
    let mut s = Spectrum::new(512, 2.4e6, 25.0);
    s.push(&vec![Complex32::new(0.5, 0.0); 90_000]);
    s.set_rate(1.024e6, 25.0);
    s.push(&[Complex32::new(0.5, 0.0); 50_000]);
    assert!(s.take().is_some());
}

#[test]
fn the_first_frame_after_a_retune_comes_early_but_not_too_often() {
    // 3000 samples a frame period, blocks of 512: a third of the period is 1000 samples
    let first = |size: usize, since: f64| {
        let mut s = Spectrum::new(size, 30_000.0, 10.0);
        s.push(&[Complex32::new(0.5, 0.0); 3000]);
        assert!(s.take().is_some());
        s.retuned(since);
        (1..).find(|_| {
            s.push(&[Complex32::new(0.5, 0.0)]);
            s.take().is_some()
        })
    };
    assert_eq!(first(512, 1.0), Some(1000));
    // just after a frame: the frame rate holds
    assert_eq!(first(512, 0.0), Some(3000));
    assert_eq!(first(512, 0.04), Some(1800));
    // a long block needs all of its samples
    assert_eq!(first(2048, 1.0), Some(2048));
    assert_eq!(first(512, f64::NAN), Some(1000));
}

#[test]
fn a_retune_with_overlapping_frames_uses_the_first_complete_fft() {
    let size = 65_536;
    let hop = 30_400; // 912 kS/s, 30 fps
    let mut s = Spectrum::new(size, 912e3, 30.0);
    let tone = vec![Complex32::new(1.0, 0.0); size];
    s.push(&tone); // previous centre
    s.retuned(0.0);
    let half = vec![Complex32::new(0.5, 0.0); size];
    s.push(&half[..size - 1]);
    assert!(s.take().is_none());
    s.push(&half[size - 1..]);
    let frame = s.take().expect("first complete block at the new centre");
    assert!((frame[size / 2] + 6.0206).abs() < 0.01);
    s.push(&half[..hop - 1]);
    assert!(s.take().is_none());
    s.push(&half[..1]);
    assert!(s.take().is_some());
}

#[test]
fn frame_rate_and_bad_input() {
    let mut s = Spectrum::new(512, 48_000.0, 10.0);
    let mut frames = 0;
    for _ in 0..100 {
        s.push(&[Complex32::new(0.5, 0.0); 480]);
        if s.take().is_some() {
            frames += 1;
        }
    }
    assert_eq!(frames, 10);
    s.push(&[Complex32::new(f32::NAN, f32::INFINITY); 10_000]);
    s.push(&[]);
    let f = s.take().unwrap();
    assert!(f.iter().all(|v| v.is_finite()));
    let mut s = Spectrum::new(300, f64::NAN, f32::NAN);
    s.push(&[Complex32::new(1.0, 0.0); 1000]);
}

/// Every block of a frame period goes into the frame: the noise of a
/// bin is flat (one transform's spreads about 5.6 dB), so a wide signal
/// 1 dB over the noise stands out of it.
#[test]
fn a_frame_averages_every_block_of_its_period() {
    let mut seed = 7u64;
    let mut gauss = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let u = ((seed & 0xffff_ffff) as f64 + 0.5) / 4_294_967_296.0;
        let v = (seed >> 32) as f64 / 4_294_967_296.0;
        let r = (-u.ln()).sqrt();
        Complex32::new((r * (TAU * v).cos()) as f32, (r * (TAU * v).sin()) as f32)
    };
    let fs = 2.4e6;
    let mut s = Spectrum::new(2048, fs, 25.0);
    s.set_averaging(1.0); // no averaging over frames: only the blocks of one
    assert_eq!(s.blocks_per_frame(), 46);
    let x: Vec<Complex32> = (0..96_000).map(|_| gauss()).collect();
    s.push(&x);
    let f = s.take().expect("a frame");
    let mean = f.iter().map(|&v| f64::from(v)).sum::<f64>() / f.len() as f64;
    let sd = (f.iter().map(|&v| (f64::from(v) - mean).powi(2)).sum::<f64>() / f.len() as f64).sqrt();
    assert!(sd < 1.2, "spread {sd} dB");
    // 20 MS/s: the samples a second are capped
    let s = Spectrum::new(2048, 20e6, 25.0);
    assert_eq!(s.blocks_per_frame(), 156);
    // a frame period shorter than a block: one transform of the newest samples
    let s = Spectrum::new(4096, 48_000.0, 25.0);
    assert_eq!(s.blocks_per_frame(), 1);
}

/// The noise floor per bin is the noise power times ENBW / N: a larger
/// FFT shows weak stations further above it (finding F7).
#[test]
fn noise_floor_follows_the_size_and_the_rbw() {
    let mut seed = 99u64;
    let noise: Vec<Complex32> = (0..400_000)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let u = ((seed & 0xffff_ffff) as f64 + 0.5) / 4_294_967_296.0;
            let v = (seed >> 32) as f64 / 4_294_967_296.0;
            let r = (-u.ln()).sqrt(); // power 1
            Complex32::new((r * (TAU * v).cos()) as f32, (r * (TAU * v).sin()) as f32)
        })
        .collect();
    for n in [2048usize, 32768] {
        let mut s = Spectrum::new(n, 2.4e6, 10.0);
        s.set_averaging(0.05);
        let mut last = None;
        for c in noise.chunks(24_000) {
            s.push(c);
            if let Some(f) = s.take() {
                last = Some(f);
            }
        }
        let f = last.expect("frames");
        // the mean power (the blocks of a frame make a bin's spread small)
        let mean = f.iter().map(|&v| 10f64.powf(f64::from(v) / 10.0)).sum::<f64>() / f.len() as f64;
        let mean_db = 10.0 * mean.log10();
        let want = 10.0 * (WINDOW_ENBW_BINS / n as f64).log10();
        assert!(
            (mean_db - want).abs() < 1.0,
            "{n}: {mean_db} dB, want {want}"
        );
        assert!((s.rbw_hz() - 2.4e6 / n as f64 * 2.0044).abs() < 1e-6);
    }
}
