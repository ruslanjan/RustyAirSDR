// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The rules for narrow HF signals: the tone grid ([`super::tones`]) against
//! the row's tones, a keyed carrier, and the frequencies where the amateur
//! digital modes are found (the FT8 window of 20 m is 14.074 MHz plus 0 to
//! 3 kHz).

use super::*;

/// The built-in rows that are one carrier keyed on and off. A row of a plugin has `tones: 1` instead.
const KEYED: &[&str] = &["CW", "HF beacons", "Hellschreiber", "Time signals"];

/// The rows that always use all of their tones (Olivia and Contestia have
/// 4 to 64).
const FIXED_TONES: &[&str] = &["THOR", "DominoEX", "MFSK"];

/// The usual shifts of 2-tone FSK on HF (RTTY, NAVTEX, SITOR, weather
/// RTTY), Hz.
const SHIFTS: &[f64] = &[
    85.0, 170.0, 200.0, 340.0, 425.0, 450.0, 500.0, 850.0, 1000.0,
];

/// The tone spacings of a row, Hz: the table has one; the modes with
/// several speeds have more.
fn spacings(k: &Known) -> &'static [f64] {
    match k.name {
        // Olivia / Contestia: tones x bandwidth (4/250, 8/500, 16/1000 are 62.5)
        "Olivia" | "Contestia" => &[31.25, 62.5],
        "MFSK" => &[15.625, 7.8125, 31.25, 10.766, 21.533, 62.5, 3.906],
        "THOR" | "DominoEX" => &[10.766, 15.625, 21.533, 7.8125, 5.383, 3.906, 31.25],
        "JT65" => &[2.69, 5.38, 10.77],
        "JT9" => &[1.736],
        "WSPR" => &[1.4648],
        "FT8" | "JS8Call" => &[6.25],
        "FT4" => &[20.833],
        _ => &[],
    }
}

/// Where the amateur digital modes are found: the dial frequencies, MHz;
/// the signals are 0 to 3.2 kHz above.
fn windows(name: &str) -> &'static [f64] {
    match name {
        "FT8" => &[
            1.840, 3.573, 5.357, 7.074, 10.136, 14.074, 18.100, 21.074, 24.915, 28.074, 50.313,
            50.323, 144.174,
        ],
        "FT4" => &[
            3.575, 7.0475, 10.140, 14.080, 18.104, 21.140, 24.919, 28.180, 50.318,
        ],
        "JT65" => &[
            1.838, 3.570, 7.076, 10.138, 14.076, 18.102, 21.076, 24.917, 28.076,
        ],
        "JS8Call" => &[3.578, 7.078, 10.130, 14.078, 18.104, 21.078, 24.922, 28.078],
        "WSPR" => &[
            0.4742, 1.8366, 3.5686, 5.2872, 7.0386, 10.1387, 14.0956, 18.1046, 21.0946, 24.9246,
            28.1246, 50.293,
        ],
        "PSK31" => &[
            3.580, 7.040, 7.070, 10.142, 14.070, 18.100, 21.070, 24.920, 28.120,
        ],
        _ => &[],
    }
}

/// True for a row that sends one of three or more tones at a time.
pub(super) fn mfsk_row(k: &Known) -> bool {
    k.tones >= 3 || !spacings(k).is_empty()
}

/// The rules of the narrow HF signals for row `k`: (got, best, why).
pub(super) fn hf_rules(f: &Features, k: &Known) -> Vec<(f64, f64, String)> {
    let mut out = Vec::new();
    let sp = spacings(k);
    let rows_tones = if mfsk_row(k) { k.tones.max(3) } else { k.tones };
    if f.keyed {
        if k.name == "CW" && f.duty > 0.8 {
            // mostly on: second pulses, a beacon, not Morse
            out.push((12.0, 25.0, "one tone, mostly on".into()));
        } else if KEYED.contains(&k.name) || k.tones == 1 {
            out.push((25.0, 25.0, "one tone keyed on and off".into()));
        } else {
            out.push((
                -10.0,
                25.0,
                "one tone keyed on and off, not its signal".into(),
            ));
        }
    } else if f.tones >= 3 && f.tone_hz > 0.0 {
        let (n, d) = (f.tones, f.tone_hz);
        if rows_tones >= 3 {
            let list: Vec<f64> = if sp.is_empty() {
                vec![k.tone_hz]
            } else {
                sp.to_vec()
            };
            let e = list
                .iter()
                .filter(|&&s| s > 0.0)
                .map(|s| (d / s - 1.0).abs())
                .fold(f64::MAX, f64::min);
            if e < 0.015 {
                out.push((30.0, 30.0, format!("{n} tones {d:.2} Hz apart match")));
            } else if e < 0.04 {
                out.push((24.0, 30.0, format!("{n} tones {d:.2} Hz apart match")));
            } else if e < 0.1 {
                out.push((12.0, 30.0, format!("tones {d:.2} Hz apart are close")));
            } else {
                out.push((
                    -15.0,
                    30.0,
                    format!("tones {d:.2} Hz apart are not its own"),
                ));
            }
            if k.tones >= 2 && n.abs_diff(k.tones as usize) <= 1 {
                out.push((8.0, 8.0, format!("{n} tones, as many as it has")));
            } else if FIXED_TONES.contains(&k.name) && 3 * n < k.tones as usize {
                out.push((-10.0, 10.0, format!("only {n} tones, it has {}", k.tones)));
            } else if k.tones >= 2 && n > k.tones as usize + 2 {
                out.push((-10.0, 10.0, format!("{n} tones used, it has {}", k.tones)));
            }
        } else if k.module == Mod::Fsk4 && n == 4 {
            out.push((8.0, 30.0, format!("4 tones {d:.2} Hz apart, a 4FSK")));
        } else {
            out.push((
                -10.0,
                30.0,
                format!("{n} tones {d:.2} Hz apart, one at a time: not its signal"),
            ));
        }
    } else if f.tones == 2 && f.tone_hz > 0.0 {
        let d = f.tone_hz;
        if k.tones == 2 || k.module == Mod::Fsk2 {
            let e = SHIFTS
                .iter()
                .map(|s| (d / s - 1.0).abs())
                .fold(f64::MAX, f64::min);
            if k.tones == 2 && e < 0.06 {
                out.push((
                    25.0,
                    25.0,
                    format!("two tones {d:.0} Hz apart, a usual shift"),
                ));
            } else if k.tones == 2 {
                out.push((8.0, 25.0, format!("two tones {d:.0} Hz apart")));
            }
        } else if rows_tones >= 3 {
            out.push((-10.0, 25.0, format!("only two tones ({d:.0} Hz apart)")));
        }
    } else if f.tones == 1 && rows_tones >= 2 {
        out.push((-15.0, 25.0, "one steady tone".into()));
    }
    let w = windows(k.name);
    if !w.is_empty() && f.rf_hz > 0.0 {
        let mhz = f.rf_hz / 1e6;
        if let Some(d) = w.iter().find(|&&d| mhz >= d - 0.0002 && mhz <= d + 0.0035) {
            out.push((
                15.0,
                15.0,
                format!("in the {} window above {d:.4} MHz", k.name),
            ));
        } else if mhz < 30.0 {
            out.push((-5.0, 15.0, format!("not in a {} window", k.name)));
        }
    }
    out
}

/// A voice on an HF channel (SSB): narrow (only its lower formants may
/// stand over the noise), not keyed and not one tone at a time, and its
/// level in blocks of 20 ms comes and goes with the syllables. Its pitch
/// fooled the OFDM test (a cyclic prefix of 9 ms) and the symbol rate
/// search: a voice whose class reads OFDM is put back to AM (SSB is AM
/// without the carrier). True when it is.
pub(super) fn hf_speech(w: &Work, f: &mut Features) -> bool {
    if !(f.rf_hz > 0.0 && f.rf_hz < HF_TOP)
        || f.keyed
        || f.obw_hz < 300.0
        || f.obw_hz > 3800.0
        || matches!(f.module, Mod::Mfsk | Mod::Fsk2 | Mod::Bpsk | Mod::Qpsk)
    {
        return false;
    }
    let bl = ((0.02 * w.fsd) as usize).max(8);
    let nb = w.y.len() / bl;
    if nb < 40 {
        return false;
    }
    let pb: Vec<f64> =
        w.y.chunks_exact(bl)
            .map(|b| {
                (b.iter().map(|v| v.norm_sqr() as f64).sum::<f64>() / bl as f64 - w.noise).max(0.0)
            })
            .collect();
    let mean = pb.iter().sum::<f64>() / pb.len() as f64;
    let sd = (pb.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / pb.len() as f64).sqrt();
    let speech = mean > 0.0 && sd / mean > SPEECH_CV;
    if speech && f.module == Mod::Ofdm {
        f.module = Mod::Am;
        f.ofdm_tu_sec = 0.0;
    }
    speech
}

/// How much more a voice's level varies in 20 ms blocks than a digital
/// signal's (OFDM about 0.15, MFSK and PSK less): the spread over the mean.
const SPEECH_CV: f64 = 0.55;
