// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! One measurement of the selected channel, before the adjustable receiver
//! filter. All frequencies are relative to the dial, in Hz.

use crate::util::{median, mix, pct, psd};
use num_complex::Complex64;
use rusty_air_sdr_core::{Complex32, ModeId};
use std::f64::consts::TAU;

pub const RATE: usize = 48_000;

#[derive(Clone, Copy, Debug)]
pub struct Fit {
    /// Add to the dial, in either sideband.
    pub correction_hz: f64,
    /// SSB audio high cut, or the full AM / NFM channel width.
    pub filter_hz: f64,
    /// A steady AM carrier was clear but its sidebands were too weak.
    /// Leave the existing filter alone.
    pub carrier_only: bool,
}

pub fn samples(mode: ModeId) -> Option<usize> {
    match mode.0 {
        "lsb" | "usb" => Some(2 * RATE),
        "am" | "nfm" => Some(RATE / 2),
        _ => None,
    }
}

/// Analyse one contiguous stretch of 48 kHz channel IQ. No recommendation
/// when the signal is weak, ambiguous or too far from the current dial.
pub fn measure(mode: ModeId, iq: &[Complex32]) -> Option<Fit> {
    let x = iq.get(..samples(mode)?)?;
    if x.iter().any(|v| !v.is_finite()) {
        return None;
    }
    match mode.0 {
        "am" => am(x),
        "nfm" => nfm(x),
        "usb" => ssb(x, 1.0),
        "lsb" => ssb(x, -1.0),
        _ => None,
    }
}

// Parabolic interpolation in log power, within one Hann main lobe.
fn frequency(p: &[f64], i: usize) -> f64 {
    let [a, b, c] = [i - 1, i, i + 1].map(|k| p[k].max(1e-30).ln());
    let delta = 0.5 * (a - c) / (a + c - 2.0 * b).min(-1e-12);
    (i as f64 - (p.len() / 2) as f64 + delta.clamp(-0.5, 0.5)) * RATE as f64 / p.len() as f64
}

// Fraction of the power in five 100 ms carrier estimates that remains
// after coherent averaging. A hopping tone or a transient loses phase.
fn coherence(centred: &[Complex32]) -> f32 {
    let groups = centred
        .chunks_exact(RATE / 10)
        .map(|b| b.iter().sum::<Complex32>());
    let steady = groups.clone().sum::<Complex32>().norm_sqr();
    let total = groups.len() as f32 * groups.map(|v| v.norm_sqr()).sum::<f32>();
    if total > 0.0 { steady / total } else { 0.0 }
}

fn am(x: &[Complex32]) -> Option<Fit> {
    let p = psd(x, 8192);
    let mid = p.len() / 2;
    let near = mid - 410..=mid + 410; // search past the limit to reject a carrier just outside it
    let i = near.clone().max_by(|&i, &j| p[i].total_cmp(&p[j]))?;
    let hz = frequency(&p, i);
    let threshold = 25.0 * median(&p[mid - 512..mid + 512]);
    if hz.abs() > 2000.0 || p[i] <= threshold {
        return None;
    }
    // Strong symmetric sidebands are normal even at full modulation.
    // An unpaired line can be the station already on the dial, even
    // when the strongest line is a much louder nearby spur.
    for k in near.filter(|k| k.abs_diff(i) > 3) {
        if p[k] <= p[k - 1] || p[k] < p[k + 1] {
            continue;
        }
        if p[k] > 0.38 * p[i] {
            return None;
        }
        let mirror = 2 * i - k;
        if p[mirror - 1..=mirror + 1].iter().any(|&v| v >= 0.4 * p[k]) {
            continue;
        }
        // Leave headroom for numerical noise in otherwise clean test signals.
        if p[k] > 0.1 * p[i]
            || (p[k] > threshold.max(1e-8 * p[i])
                && coherence(&mix(x, RATE as f64, -frequency(&p, k))) >= 0.75)
        {
            return None;
        }
    }
    let centred = mix(x, RATE as f64, -hz);
    let stability = coherence(&centred);
    if stability < 0.75 {
        return None;
    }

    // Centre before comparing corresponding bins. In AM the modulation
    // appears on both sides. Require it above noise and use the weaker
    // side at each frequency so a neighbour cannot open the filter.
    let p = psd(&centred, 2048);
    let mid = p.len() / 2;
    let noise = median(&p[mid - 256..mid + 256]).max(p[mid] * 1e-7);
    let mut energy = 0.0;
    let mut edge = 0;
    for k in 8..=212 {
        let paired = p[mid - k].min(p[mid + k]);
        if paired > 3.0 * noise {
            energy += paired;
            edge = k;
        }
    }
    if energy < (20.0 * noise).max(0.0001 * p[mid]) {
        return (hz.abs() <= 1500.0 && stability > 0.88).then_some(Fit {
            correction_hz: hz.round(),
            filter_hz: 0.0,
            carrier_only: true,
        });
    }
    let width = 2.0 * (edge as f64 * RATE as f64 / p.len() as f64 + 250.0);
    Some(Fit {
        correction_hz: hz.round(),
        filter_hz: (width / 500.0).ceil().clamp(12.0, 20.0) * 500.0,
        carrier_only: false,
    })
}

fn nfm(x: &[Complex32]) -> Option<Fit> {
    // Reject other channels before measuring FM phase increments. A good
    // capture has a nearly constant envelope even during modulation.
    let (y, rate) = crate::util::channelise(x, RATE as f64, 0.0, 12_000.0);
    let level = y.iter().map(|v| v.norm() as f64).sum::<f64>() / y.len() as f64;
    let power = y.iter().map(|v| v.norm_sqr() as f64).sum::<f64>() / y.len() as f64;
    if level <= 0.0 || power > level * level * 1.05 {
        return None;
    }
    let mut f: Vec<_> = y
        .windows(2)
        .map(|w| (w[1] * w[0].conj()).arg() as f64 * rate / TAU)
        .collect();
    let hz = f.iter().sum::<f64>() / f.len() as f64;
    if hz.abs() > 2000.0
        || f.chunks_exact(2400)
            .any(|b| (b.iter().sum::<f64>() / b.len() as f64 - hz).abs() > 200.0)
    {
        return None;
    }
    // Smooth over 0.1 ms to suppress discriminator noise, then allow
    // another 3 kHz of voice on either side of the measured deviation.
    f = f
        .chunks_exact(5)
        .map(|b| b.iter().sum::<f64>() / 5.0 - hz)
        .collect();
    // Adjacent voice samples correlate. Phase noise on a steady carrier
    // can have a large apparent deviation but lacks this correlation.
    let variance = f.iter().map(|v| v * v).sum::<f64>();
    let adjacent = f.windows(2).map(|w| w[0] * w[1]).sum::<f64>();
    if adjacent <= 0.25 * variance {
        return None;
    }
    // Two steady carriers beat together. Their apparent deviation tracks
    // the envelope at the middle of each five-sample phase measurement.
    // Ignore tiny level changes from filtering a real FM signal.
    let mut cross = 0.0;
    let mut envelope = 0.0;
    for (b, &swing) in y.chunks_exact(5).zip(&f) {
        let change = b[2].norm() as f64 - level;
        cross += change * swing;
        envelope += change * change;
    }
    if envelope > (0.03 * level).powi(2) * f.len() as f64
        && cross.abs() > 0.65 * (envelope * variance).sqrt()
    {
        return None;
    }
    f.iter_mut().for_each(|x| *x = x.abs());
    let deviation = pct(&f, 0.99);
    // A narrow shift between two tones plus occasional noise spikes
    // can inflate the 99th percentile even with very little modulation.
    if pct(&f, 0.95) < 300.0 || deviation > 6000.0 {
        return None;
    }
    Some(Fit {
        correction_hz: hz.round(),
        filter_hz: (2.0 * (deviation + 3000.0) / 500.0).ceil() * 500.0,
        carrier_only: false,
    })
}

// Each voiced frame estimates the carrier only modulo its pitch. A change
// in pitch moves the other possible answers. The true carrier stays put.
struct Harmonics {
    pitch: f64,
    residue: f64,
}

fn harmonics(p: &[f64], sign: f64) -> Option<Harmonics> {
    let mid = p.len() / 2;
    let side = if sign > 0.0 {
        mid - 16..mid + 151
    } else {
        mid - 150..mid + 17
    };
    let max = side.clone().map(|i| p[i]).fold(0.0_f64, f64::max);
    let floor = (18.0 * median(&p[mid - 200..mid + 200])).max(max * 0.0005);
    let peaks: Vec<_> = side
        .filter(|&i| p[i] > floor && p[i] > p[i - 1] && p[i] > p[i + 1])
        .map(|i| (sign * frequency(p, i), (p[i] / max).powf(0.15)))
        .collect();
    if peaks.len() < 4 || (peaks.first()?.0 - peaks.last()?.0).abs() < 450.0 {
        return None;
    }

    // Fold the peaks around a circle whose circumference is one pitch.
    // Their angles agree when the spacing is right, irrespective of the
    // carrier offset. Mild compression gives quieter harmonics a vote.
    let mut best = 0.0;
    let mut found = None;
    let weight = peaks.iter().map(|p| p.1).sum::<f64>();
    for k in 150..=640 {
        let pitch = k as f64 / 2.0;
        let sum: Complex64 = peaks
            .iter()
            .map(|&(hz, w)| Complex64::from_polar(w, TAU * hz / pitch))
            .sum();
        let score = sum.norm() / weight;
        if score > best {
            best = score;
            found = Some(Harmonics {
                pitch,
                residue: sum.arg() * pitch / TAU,
            });
        }
    }
    found.filter(|_| best > 0.91)
}

fn ssb(x: &[Complex32], sign: f64) -> Option<Fit> {
    let frames: Vec<_> = x
        .chunks_exact(2048)
        .filter_map(|b| harmonics(&psd(b, 2048), sign))
        .collect();
    if frames.len() < 6 {
        return None;
    }
    // Search beyond the tuning limit so a pitch alias inside the limit
    // cannot win by default. Require a clear margin over all other peaks.
    let scores: Vec<_> = (-750..=750)
        .map(|hz| {
            let sum = frames
                .iter()
                .map(|h| {
                    let n = (hz as f64 - h.residue) / h.pitch;
                    let error = (n - n.round()) * h.pitch;
                    1.0 / (1.0 + (error / 7.0).powi(2))
                })
                .sum::<f64>();
            (hz as f64, sum)
        })
        .collect();
    let &(hz, best) = scores.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
    if hz.abs() > 500.0
        || best < 0.55 * frames.len() as f64
        || scores
            .iter()
            .any(|&(f, s)| (f - hz).abs() > 40.0 && s > 0.84 * best)
    {
        return None;
    }
    let correction_hz = hz * sign;
    let mut p = psd(&mix(x, RATE as f64, -correction_hz), 2048);
    if sign < 0.0 {
        p[1..].reverse();
    }
    let mid = p.len() / 2;
    let noise = median(&p[mid - 200..mid + 200]);
    let speech = &p[mid + 6..mid + 140];
    let power = speech.iter().sum::<f64>();
    let opposite = p[mid - 140..mid].iter().sum::<f64>();
    if power <= 4.0 * opposite.max(speech.len() as f64 * noise) {
        return None;
    }
    let edge = speech
        .iter()
        .rposition(|&v| v > (3.0 * noise).max(power * 0.00005))?
        + 6;
    let high = edge as f64 * RATE as f64 / p.len() as f64 + 150.0;
    Some(Fit {
        correction_hz,
        filter_hz: (high / 100.0).ceil().clamp(22.0, 34.0) * 100.0,
        carrier_only: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ssbconv::{
        Side,
        synth::{Station, StationKind, make},
    };

    #[test]
    fn voice() {
        for (side, mode, offset_hz, f0, seed) in [
            (Side::Usb, "usb", -371.0, 115.0, 11),
            (Side::Lsb, "lsb", 216.0, 190.0, 12),
        ] {
            let station = Station {
                side,
                offset_hz,
                f0,
                seed,
                fade_depth_db: 6.0,
                ..Station::default()
            };
            let iq = make(RATE as f64, 2.0, &[station], 0.08, 123);
            let fit = measure(ModeId(mode), &iq).expect(mode);
            assert!((fit.correction_hz - offset_hz).abs() < 8.0, "{fit:?}");
            assert!((2200.0..=3400.0).contains(&fit.filter_hz));
            let wrong = if mode == "usb" { "lsb" } else { "usb" };
            assert!(measure(ModeId(wrong), &iq).is_none());
        }
    }

    #[test]
    fn steady_pitch_has_no_unique_ssb_dial() {
        let iq: Vec<_> = (0..2 * RATE)
            .map(|i| {
                let t = TAU * i as f64 / RATE as f64;
                (3..=13)
                    .map(|h| Complex32::from_polar(1.0, ((123.0 * h as f64 + 184.0) * t) as f32))
                    .sum::<Complex32>()
            })
            .collect();
        assert!(measure(ModeId("usb"), &iq).is_none());
    }

    #[test]
    fn a_louder_spur_or_station_cannot_take_the_dial() {
        for modulation in [0.0, 0.6] {
            let iq: Vec<_> = (0..RATE / 2)
                .map(|i| {
                    let t = TAU * i as f64 / RATE as f64;
                    let speech = 0.2 * (1.0 + 0.5 * (600.0 * t).cos());
                    let other = 1.0 + modulation * (850.0 * t).cos();
                    Complex32::new(speech as f32, 0.0)
                        + Complex32::from_polar(other as f32, (1125.0 * t) as f32)
                })
                .collect();
            assert!(measure(ModeId("am"), &iq).is_none());
        }
    }

    #[test]
    fn narrow_shift_rtty_is_not_fm_voice() {
        for k in 0..8 {
            let station = Station {
                kind: StationKind::Rtty,
                offset_hz: (k as f64 - 4.0) * 60.0,
                seed: 78 + k,
                ..Station::default()
            };
            let iq = make(RATE as f64, 0.5, &[station], 0.01, 38 + k);
            assert!(measure(ModeId("nfm"), &iq).is_none(), "seed {}", 78 + k);
        }
    }

    #[test]
    fn full_am_modulation_near_the_limit() {
        let iq: Vec<_> = (0..RATE / 2)
            .map(|i| {
                let t = TAU * i as f64 / RATE as f64;
                Complex32::from_polar((1.0 + (993.0 * t).sin()) as f32, (-1917.7 * t) as f32)
            })
            .collect();
        let fit = measure(ModeId("am"), &iq).unwrap();
        assert_eq!(fit.correction_hz, -1918.0);
        assert!(!fit.carrier_only);
        assert_eq!(fit.filter_hz, 6000.0);
        assert!(measure(ModeId("am"), &mix(&iq, RATE as f64, -140.0)).is_none());
    }

    #[test]
    fn am_speech() {
        let station = Station {
            kind: StationKind::Am,
            offset_hz: 1273.4,
            ..Station::default()
        };
        let iq = make(RATE as f64, 0.5, std::slice::from_ref(&station), 0.02, 37);
        let fit = measure(ModeId("am"), &iq).unwrap();
        assert!((fit.correction_hz - 1273.4).abs() < 1.0, "{fit:?}");
        assert!((6000.0..=10000.0).contains(&fit.filter_hz));
        for station2 in [
            Station {
                offset_hz: -1358.0,
                ..station.clone()
            },
            Station {
                offset_hz: 2193.0,
                ..station.clone()
            },
        ] {
            let iq = make(RATE as f64, 0.5, &[station.clone(), station2], 0.02, 37);
            assert!(measure(ModeId("am"), &iq).is_none());
        }
    }

    #[test]
    fn nfm_rejects_beating_carriers_but_measures_modulated_voice_channels() {
        for hz in [1200.0, 1500.0, 1800.0] {
            let iq: Vec<_> = (0..RATE / 2)
                .map(|i| {
                    let t = TAU * i as f64 / RATE as f64;
                    Complex32::new(0.25, 0.0) + Complex32::from_polar(1.0, (hz * t) as f32)
                })
                .collect();
            assert!(measure(ModeId("nfm"), &iq).is_none(), "beat at {hz} Hz");
        }
        let mut width = 0.0;
        for deviation in [1500.0, 2500.0, 4000.0] {
            let iq: Vec<_> = (0..RATE / 2)
                .map(|i| {
                    let t = TAU * i as f64 / RATE as f64;
                    let phase = 312.46 * t + deviation / 750.0 * (750.0 * t).sin();
                    Complex32::from_polar(1.0, phase as f32)
                })
                .collect();
            let fit = measure(ModeId("nfm"), &iq).unwrap();
            assert!((fit.correction_hz - 312.46).abs() <= 1.0);
            assert!(fit.filter_hz > width);
            width = fit.filter_hz;
        }
    }

    #[test]
    fn nfm_voice_band_modulation() {
        let iq: Vec<_> = (0..RATE / 2)
            .map(|i| {
                let t = TAU * i as f64 / RATE as f64;
                let phase = -836.0 * t + 3.0 * (712.0 * t).sin() + 0.4 * (1592.0 * t).sin();
                Complex32::from_polar(1.0, phase as f32)
            })
            .collect();
        let fit = measure(ModeId("nfm"), &iq).unwrap();
        assert!((fit.correction_hz + 836.0).abs() < 3.0, "{fit:?}");
        assert!((10_000.0..=13_000.0).contains(&fit.filter_hz));
    }

    #[test]
    fn only_am_can_use_a_steady_carrier() {
        for stations in [
            vec![],
            vec![Station {
                kind: StationKind::Tone,
                offset_hz: 317.0,
                ..Station::default()
            }],
        ] {
            let iq = make(RATE as f64, 2.0, &stations, 0.02, 123);
            for mode in ["usb", "lsb", "am", "nfm"] {
                let fit = measure(ModeId(mode), &iq);
                if mode == "am" && !stations.is_empty() {
                    let fit = fit.unwrap();
                    assert!(fit.carrier_only);
                    assert_eq!(fit.correction_hz, 317.0);
                } else {
                    assert!(fit.is_none(), "{mode}");
                }
            }
        }
    }
}
