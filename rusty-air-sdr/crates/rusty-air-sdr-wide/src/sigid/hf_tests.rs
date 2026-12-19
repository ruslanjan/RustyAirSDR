// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Narrow HF signals in a wide capture, as "Tuned channel" and a click
//! look at them. `examples/hf_bench` measures many more, on recordings.

use super::tests::noise;
use super::*;

const FS: f64 = 192e3;

/// A tone at `hz`, on where `on(t)` (t in seconds), with edges of 5 ms as
/// a transmitter shapes them.
fn keyed(x: &mut [Complex32], hz: f64, amp: f32, on: impl Fn(f64) -> bool) {
    let step = 1.0 / (0.005 * FS);
    let mut a = 0.0f64;
    for (i, v) in x.iter_mut().enumerate() {
        let t = i as f64 / FS;
        a = if on(t) {
            (a + step).min(1.0)
        } else {
            (a - step).max(0.0)
        };
        let g = amp * (0.5 - 0.5 * (PI * a).cos()) as f32;
        let ph = 2.0 * PI * hz * t;
        *v += Complex32::new(g * ph.cos() as f32, g * ph.sin() as f32);
    }
}

/// Morse at 20 WPM (dots of 60 ms): "CQ TEST " over and over.
fn morse(t: f64) -> bool {
    const PAT: &str = "1110101110100011101110101110000000111000101010001110001110000000";
    let k = (t / 0.06) as usize % PAT.len();
    PAT.as_bytes()[k] == b'1'
}

/// The band around 7.030 MHz: other signals beside the one tuned.
fn band() -> Vec<Complex32> {
    let mut x = noise((FS * 2.0) as usize, 0.002, 11);
    // a strong carrier 3 kHz away and a keyed station 20 kHz away
    keyed(&mut x, -3000.0, 0.2, |_| true);
    keyed(&mut x, 20e3, 0.1, |t| morse(t + 0.37));
    x
}

#[test]
fn a_cw_station_tuned_in_cw_is_named_cw() {
    let mut x = band();
    // about 25 dB over the noise in 500 Hz
    keyed(&mut x, 700.0, 0.002, morse);
    let (reg, r) = identify_at(&x, FS, 7.030e6, 700.0, 500.0, &RadioInfo::default());
    assert!((reg.centre_hz - 700.0).abs() < 50.0, "{reg:?}");
    assert!(reg.bw_hz < 400.0, "{reg:?}");
    assert_eq!(
        r.cands.first().map(|c| c.name.as_str()),
        Some("CW"),
        "{}",
        r.headline
    );
}

#[test]
fn rtty_in_a_usb_channel_is_named_rtty() {
    let mut x = band();
    // 45.45 Bd, 170 Hz shift, at 2125 / 2295 Hz of the USB audio
    let bit = |t: f64| {
        let k = (t * 45.45) as u64;
        (k.wrapping_mul(2654435761) >> 7) & 1 == 1
    };
    let mut ph = 0.0f64;
    for (i, v) in x.iter_mut().enumerate() {
        let t = i as f64 / FS;
        let f = if bit(t) { 2295.0 } else { 2125.0 };
        ph += 2.0 * PI * f / FS;
        *v += Complex32::new(0.05 * ph.cos() as f32, 0.05 * ph.sin() as f32);
    }
    // the USB channel: 2.7 kHz above the dial (the receiver passes its middle)
    let (reg, r) = identify_at(&x, FS, 14.083e6, 1350.0, 2700.0, &RadioInfo::default());
    assert!(reg.lo_hz < 2140.0 && reg.hi_hz > 2280.0, "{reg:?}");
    assert_eq!(
        r.cands.first().map(|c| c.name.as_str()),
        Some("RTTY"),
        "{}",
        r.headline
    );
}
