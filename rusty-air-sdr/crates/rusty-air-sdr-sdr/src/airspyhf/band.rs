// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The part of the band between the edges of the radio's anti-alias filter.

use super::IF_SHIFT_HZ;

/// Rate (kHz), and the part of the band (fractions, low and high) where the
/// noise is within about 2 dB of the noise in the middle. Measured on an HF+
/// at 230 MHz, 100 MHz and 5.9 MHz, with the LO where the driver usually has
/// it (at a zero-IF rate 5 kHz above the centre: so the parts are not even).
pub const USABLE: [(u32, f64, f64); 7] = [
    (912, 0.11, 0.905),
    (768, 0.085, 0.935),
    (650, 0.105, 0.905),
    (456, 0.07, 0.94),
    (384, 0.12, 0.88),
    (228, 0.095, 0.92),
    (192, 0.17, 0.835),
];

/// The usable part at `rate`, Hz from the centre of the stream; None for a rate
/// that was not measured. `offset`: where the centre is in the radio's own
/// samples (Hz, the driver's mixer). The filter is fixed to the LO, and the LO
/// cannot go under its lowest frequency: then the part is moved.
pub fn usable_hz(rate: f64, low_if: bool, offset: f64) -> Option<(i32, i32)> {
    let (_, lo, hi) = USABLE.into_iter().find(|u| (rate - f64::from(u.0) * 1e3).abs() < 1e3)?;
    let usual = if low_if { 0.0 } else { -IF_SHIFT_HZ };
    // the rest of the kHz rounding, the calibration and so on: too little to move the part at each retune
    let moved = usual - offset;
    let moved = if moved.abs() < 2e3 { 0.0 } else { moved };
    let at = |f: f64| ((f - 0.5) * rate + moved).clamp(-rate / 2.0, rate / 2.0).round() as i32;
    let part = (at(lo), at(hi));
    (part.1 > part.0).then_some(part)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rate_has_its_part() {
        for (khz, lo, hi) in USABLE {
            let rate = f64::from(khz) * 1e3;
            for low_if in [false, true] {
                let usual = if low_if { 0.0 } else { -IF_SHIFT_HZ };
                let (a, b) = usable_hz(rate, low_if, usual + 300.0).unwrap();
                assert!((f64::from(a) / rate + 0.5 - lo).abs() < 1e-4, "{khz}: {a}");
                assert!((f64::from(b) / rate + 0.5 - hi).abs() < 1e-4, "{khz}: {b}");
                assert!(hi - lo > 0.6 && lo > 0.05 && hi < 0.95);
            }
        }
        assert_eq!(usable_hz(1.5e6, false, 0.0), None);
        assert_eq!(usable_hz(f64::NAN, false, 0.0), None);
    }

    #[test]
    fn the_part_goes_with_the_lo() {
        // the LO stays at 180 kHz for a centre of 97: 78 kHz further up than usual
        let (_, off) = super::super::tuning(97e3, 0, false);
        let (a, b) = (usable_hz(912e3, false, -IF_SHIFT_HZ).unwrap(), usable_hz(912e3, false, off).unwrap());
        assert_eq!((b.0 - a.0, b.1 - a.1), (78_000, 78_000));
        // so far that it leaves the band
        assert_eq!(usable_hz(192e3, false, -400e3), None);
    }
}
