// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Signals that the radio may make itself: its DC spike and the harmonics
//! of its reference clock. Only the DC spike, where the radio is known to
//! be tuned, is named as the radio outright; a carrier on a clock harmonic
//! is a *possible* spur, because a station can sit on the same frequency
//! (a generated carrier on 100.000 MHz came out "Radio clock spur (10 x 10
//! MHz)", 68 % sure, in an outside review).

use super::*;

/// The reference clocks of common radios, Hz, and who uses them. Only a
/// frequency coincidence: a real station on 100.000 MHz sits on 10 x 10
/// MHz too, so a match alone names a "possible" spur, never a certain one.
const CLOCKS: &[(f64, &str)] = &[
    (28.8e6, "RTL-SDR"),
    // before 24/25/26 MHz: a HackRF showed spurs at 130, 140, 150, 390,
    // 420, 870 MHz ... (130 is also 5 x 26 MHz)
    (10e6, "HackRF"),
    (24e6, "SDRplay"),
    (25e6, "Airspy"),
    (26e6, "a 26 MHz TCXO"),
];

/// How far a clock harmonic may lie from n x the clock (the radio's own
/// spur moves with its tuning error, so it shows almost exactly; a
/// frequency correction set in the app moves it a little).
const CLOCK_PPM: f64 = 3.0;

/// What the identifier knows of the radio that made the samples: which
/// clock harmonics it can show, and where its own DC spike is.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RadioInfo {
    /// The reference clock of the radio in use (Hz, who uses it); None:
    /// the model is not known (a file, a network server, an unlisted
    /// radio), every common clock is then only a "possible" spur, listed
    /// below the signal's own names.
    pub clock: Option<(f64, &'static str)>,
    /// Where the radio is tuned, Hz from the centre of the samples: its
    /// DC spike is there (tune beside the DC spike puts it at
    /// `-Tuning::dc_shift`, not at the centre). None: not known, the
    /// centre is then only a "possible" DC spike.
    pub dc_hz: Option<f64>,
}

impl RadioInfo {
    /// The clock of a radio of the program's driver `key` ("rtlsdr",
    /// "hackrf" ...); None for drivers of many makes or of servers.
    pub fn clock_of(key: &str) -> Option<(f64, &'static str)> {
        let who = match key {
            "rtlsdr" | "rtltcp" => "RTL-SDR",
            "hackrf" => "HackRF",
            "sdrplay" | "mirics" => "SDRplay",
            "airspy" => "Airspy",
            _ => return None,
        };
        CLOCKS.iter().copied().find(|c| c.1 == who)
    }

    /// The radio of a source the engine was told to open (the model only;
    /// the DC spike comes from the engine's tuning).
    pub fn of_source(kind: &rusty_air_sdr_core::SourceKind) -> RadioInfo {
        use rusty_air_sdr_core::SourceKind as K;
        let clock = match kind {
            K::RtlUsb { .. } | K::RtlTcp { .. } => RadioInfo::clock_of("rtlsdr"),
            K::Device { driver, .. } => RadioInfo::clock_of(driver),
            K::File { .. } | K::TestSignal(_) => None,
        };
        RadioInfo { clock, dc_hz: None }
    }

    /// The same radio, tuned `dc_hz` from the centre of the samples.
    pub fn tuned_at(self, dc_hz: f64) -> RadioInfo {
        RadioInfo {
            dc_hz: dc_hz.is_finite().then_some(dc_hz),
            ..self
        }
    }
}

/// A narrow plain carrier that the radio may make itself, with why.
///
/// * On the radio's own tuning (its DC spike, where `radio.dc_hz` says) it
///   is named "Radio DC offset" and goes on top: where the radio is tuned
///   is known, not guessed. When that is not known, a carrier at the
///   centre is only a possible DC spike.
/// * On n x a reference clock it is only a *possible* clock spur: a real
///   station can sit on 100.000 MHz too, and one capture cannot tell them
///   apart (a spur stays without the antenna). With the radio's model known
///   only its own clock counts, and the possible spur may lead with a
///   capped confidence; with the model unknown any common clock counts and
///   the possible spur is only listed below the signal's own names.
pub(super) fn explain_carrier(r: &mut IdResult, fs: f64, radio: &RadioInfo) {
    let f = &r.f;
    // a spur with some phase noise on it is not always measured as a plain
    // carrier (a HackRF's 410, 430, 450, 470 MHz read "GMSK / MSK, 469 Hz
    // wide", its 150 MHz pi/4-DQPSK): narrow, steady and decoded by
    // nothing counts too, but on a clock harmonic only within 1 ppm
    let plain = f.module == Mod::Carrier;
    let decoded = r.cands.iter().any(|c| c.decodes.is_some_and(|n| n > 0));
    let steady = f.obw_hz <= 1000.0 && f.duty >= 0.97 && !decoded;
    if !f.valid || f.obw_hz > 2000.0 || !(plain || steady) {
        return;
    }
    let near = (fs / 4096.0).max(50.0);
    let dc_at = radio.dc_hz.unwrap_or(0.0);
    if (f.centre_hz - dc_at).abs() <= near {
        let known = radio.dc_hz.is_some();
        let cand = Candidate {
            name: if known {
                "Radio DC offset (centre spike)".into()
            } else {
                "Possible radio DC offset (centre spike)".into()
            },
            family: "Radio artefact".into(),
            evidence: vec![
                if known {
                    format!(
                        "a plain carrier {:.0} Hz from the frequency the radio is tuned to",
                        f.centre_hz - dc_at
                    )
                } else {
                    format!(
                        "a plain carrier {:.0} Hz from the centre of the span, where most radios are tuned",
                        f.centre_hz
                    )
                },
                "most radios show their own spike there; tune a little beside the signal you want"
                    .into(),
            ],
            why: "made by the radio, not received".into(),
            ..Candidate::default()
        };
        lead(r, cand, (!known).then_some(POSSIBLE_CONF));
        return;
    }
    let harm = match radio.clock {
        Some(c) => clock_harmonic_of(f.rf_hz, &[c]),
        None => clock_harmonic(f.rf_hz),
    };
    let Some((n, clock, who, ppm)) = harm.filter(|h| plain || h.3.abs() <= 1.0) else {
        return;
    };
    let whose = if radio.clock.is_some() {
        format!("this {who}")
    } else {
        format!("{who} radios (which radio made the samples is not known)")
    };
    let cand = Candidate {
        name: format!("Possible radio clock spur ({n} x {} MHz)", clock / 1e6),
        family: "Radio artefact".into(),
        evidence: vec![
            format!(
                "a plain carrier at {:.4} MHz, {ppm:+.1} ppm from {n} x {} MHz, the reference clock of {whose}",
                f.rf_hz / 1e6,
                clock / 1e6,
            ),
            "only the frequency fits: a station can sit there too. A spur stays when the antenna is taken off"
                .into(),
        ],
        why: "may be made by the radio".into(),
        ..Candidate::default()
    };
    if radio.clock.is_some() {
        lead(r, cand, Some(POSSIBLE_CONF));
    } else {
        // below the signal's own best name, with a low confidence (the
        // mode list's cap, `source` 2)
        let top = r.cands.first().map_or(50.0, |c| c.score);
        let at = r.cands.len().min(1);
        r.cands.insert(
            at,
            Candidate {
                score: top,
                source: 2,
                ..cand
            },
        );
        calibrate(r);
        r.headline = headline(r);
    }
}

/// The most a "possible" radio artefact may claim: under this the verdict
/// is never "Likely".
pub(super) const POSSIBLE_CONF: f64 = 0.45;

/// Put `c` on top of the candidates (the table's names stay below it);
/// with `cap`, its confidence is at most that and the verdict at most
/// "Perhaps".
fn lead(r: &mut IdResult, mut c: Candidate, cap: Option<f64>) {
    let top = r.cands.first().map_or(0.0, |c| c.score);
    c.score = (top + 40.0).min(100.0);
    r.cands.insert(0, c);
    calibrate(r);
    if let Some(cap) = cap
        && r.cands[0].confidence > cap
    {
        r.cands[0].confidence = cap;
        r.verdict = Verdict::Ambiguous;
    }
    r.headline = headline(r);
}

/// The harmonic of a common reference clock at `rf_hz`: (n, clock, who
/// uses it, error in ppm).
pub(super) fn clock_harmonic(rf_hz: f64) -> Option<(u32, f64, &'static str, f64)> {
    clock_harmonic_of(rf_hz, CLOCKS)
}

/// [`clock_harmonic`] over the clocks `clocks`.
fn clock_harmonic_of(
    rf_hz: f64,
    clocks: &[(f64, &'static str)],
) -> Option<(u32, f64, &'static str, f64)> {
    clocks.iter().find_map(|&(clock, who)| {
        let n = (rf_hz / clock).round();
        if n < 1.0 {
            return None;
        }
        let ppm = (rf_hz / (n * clock) - 1.0) * 1e6;
        (ppm.abs() <= CLOCK_PPM).then_some((n as u32, clock, who, ppm))
    })
}
