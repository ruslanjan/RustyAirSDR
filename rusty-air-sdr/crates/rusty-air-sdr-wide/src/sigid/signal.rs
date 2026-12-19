// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The one way to name a signal of a radio's span, for every caller: the
//! identifier panel ("Tuned channel", "All signals", "Strongest signal", a
//! selection on the spectrum) and the Sweep tab's "name new signals".
//!
//! They used to differ: "All signals" ran two decoders per signal and
//! padded the region by 10 %, the scan measured 0.6 s in a fixed window of
//! +-6 kHz or more and ran no decoder at all, and only "Tuned channel"
//! looked up the signal's own edges and let four decoders prove it. A
//! signal the receiver named right came out wrong in the scan.
//!
//! Here also: a plain carrier that may be the radio itself, its DC offset
//! or a harmonic of its reference clock, is named as such ([`super::artefact`])
//! and not as "Meteor scatter / VOR / ILS".

use super::artefact::explain_carrier;
use super::*;

/// The lowest rate a region is brought to (the narrow receivers that its
/// decoders need take up to 4x the rate they are fed).
const NARROW_RATE: f64 = 96e3;

/// Name the signal between `lo_hz` and `hi_hz` (from the samples' centre,
/// `rf_hz`; lo == hi: the strongest), with the decoders of the best
/// candidates as proof.
pub fn identify_region(
    x: &[Complex32],
    fs: f64,
    rf_hz: f64,
    lo_hz: f64,
    hi_hz: f64,
    radio: &RadioInfo,
) -> IdResult {
    // a narrow region of a wide span: brought to baseband first. The
    // identifier and its decoders keep 4 Mi samples, 0.4 s at the 10 MS/s
    // of a HackRF: a 2 s capture was cut to that, narrow carriers came out
    // "too short a capture" and the decoders read nothing
    let c = 0.5 * (lo_hz + hi_hz);
    let out = (3.0 * (hi_hz - lo_hz)).max(NARROW_RATE);
    if hi_hz > lo_hz && out <= 0.5 * fs {
        let mut m = Vec::new();
        rusty_air_sdr_dsp::Mixer::new(fs, -c).process(x, &mut m);
        let mut y = Vec::new();
        rusty_air_sdr_dsp::Resampler::new(fs, out).process(&m, &mut y);
        let o = Options {
            rf_hz: rf_hz + c,
            lo_hz: lo_hz - c,
            hi_hz: hi_hz - c,
        };
        let mut r = identify_verified(&y, out, &o, MAX_TRIES);
        if !r.f.valid {
            // nothing measured: the middle of the region, not of whatever
            // window the measurement stopped in
            r.f.centre_hz = 0.0;
        }
        // from the span's centre again (the centre spike is found there)
        r.f.centre_hz += c;
        explain_carrier(&mut r, fs, radio);
        return r;
    }
    let o = Options {
        rf_hz,
        lo_hz,
        hi_hz,
    };
    let mut r = identify_verified(x, fs, &o, MAX_TRIES);
    if !r.f.valid && hi_hz > lo_hz {
        // a rejected region: its own middle, not 0 (the span's centre)
        r.f.centre_hz = c;
    }
    explain_carrier(&mut r, fs, radio);
    r
}

/// Name a signal that [`find_regions`] or [`region_at`] found: its region
/// with a margin for the skirts.
pub fn identify_signal(
    x: &[Complex32],
    fs: f64,
    rf_hz: f64,
    reg: &Region,
    radio: &RadioInfo,
) -> IdResult {
    let pad = (reg.bw_hz * 0.15).max(fs / 4096.0 * 2.0);
    identify_region(x, fs, rf_hz, reg.lo_hz - pad, reg.hi_hz + pad, radio)
}

/// Name the signal at `hz` (a click, the tuned channel, a scan hit). The
/// width of a mode or of a hit is not the signal's (a 25 kHz carrier
/// under a 12.5 kHz mode is measured whole): the signal's own edges are
/// looked up, `width_hz` is used only when nothing stands out there.
pub fn identify_at(
    x: &[Complex32],
    fs: f64,
    rf_hz: f64,
    hz: f64,
    width_hz: f64,
    radio: &RadioInfo,
) -> (Region, IdResult) {
    let reg = region_at(x, fs, hz, width_hz.max(fs / 4096.0 * 8.0));
    let r = identify_signal(x, fs, rf_hz, &reg, radio);
    (reg, r)
}

/// Name every signal of the span (the strongest `max_n` that `keep` lets
/// through), each the same way as [`identify_at`].
pub fn identify_all(
    x: &[Complex32],
    fs: f64,
    rf_hz: f64,
    max_n: usize,
    radio: &RadioInfo,
    keep: impl Fn(&Region) -> bool,
) -> Vec<(Region, IdResult)> {
    find_regions(x, fs, max_n, 8.0)
        .into_iter()
        .filter(|r| keep(r))
        .map(|reg| {
            let r = identify_signal(x, fs, rf_hz, &reg, radio);
            (reg, r)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sigid::artefact::{POSSIBLE_CONF, clock_harmonic};
    use crate::sigid::tests::noise;

    fn tone(x: &mut [Complex32], fs: f64, hz: f64, amp: f32) {
        for (i, v) in x.iter_mut().enumerate() {
            let ph = 2.0 * PI * hz * i as f64 / fs;
            *v += Complex32::new(amp * ph.cos() as f32, amp * ph.sin() as f32);
        }
    }

    #[test]
    fn a_clock_harmonic_is_found_within_a_few_ppm() {
        // 15 x 28.8 MHz, as an RTL-SDR showed it (431.993802 MHz + 6354 Hz)
        let (n, clock, who, ppm) = clock_harmonic(432_000_156.0).unwrap();
        assert_eq!((n, clock, who), (15, 28.8e6, "RTL-SDR"));
        assert!(ppm.abs() < 1.0, "{ppm}");
        assert!(clock_harmonic(428.85e6).is_none());
        assert!(clock_harmonic(431.99e6).is_none());
    }

    /// An RTL-SDR tuned at the centre of the span.
    fn rtl() -> RadioInfo {
        RadioInfo::of_source(&rusty_air_sdr_core::SourceKind::RtlUsb { index: 0 }).tuned_at(0.0)
    }

    fn is_artefact(r: &IdResult) -> bool {
        r.cands
            .first()
            .is_some_and(|c| c.family == "Radio artefact")
    }

    #[test]
    fn the_centre_spike_and_a_possible_clock_spur_are_named() {
        let fs = 240e3;
        let mut x = noise(1 << 19, 0.01, 3);
        tone(&mut x, fs, 0.0, 0.3);
        tone(&mut x, fs, 6354.0, 0.3);
        tone(&mut x, fs, -40e3, 0.3);
        let rf = 431_993_802.0;
        let (_, dc) = identify_at(&x, fs, rf, 0.0, 12.5e3, &rtl());
        assert!(
            dc.cands
                .first()
                .is_some_and(|c| c.name == "Radio DC offset (centre spike)"),
            "{} {:?}",
            dc.headline,
            dc.f.module
        );
        assert_eq!(dc.verdict, Verdict::Likely, "{}", dc.headline);
        // the RTL-SDR's own clock: a possible spur, on top, never "Likely"
        let (_, spur) = identify_at(&x, fs, rf, 6354.0, 12.5e3, &rtl());
        assert_eq!(
            spur.cands[0].name, "Possible radio clock spur (15 x 28.8 MHz)",
            "{}",
            spur.headline
        );
        assert_ne!(spur.verdict, Verdict::Likely, "{}", spur.headline);
        assert!(spur.cands[0].confidence <= POSSIBLE_CONF + 1e-9);
        // a carrier on no clock harmonic keeps the table's names
        let (_, other) = identify_at(&x, fs, rf, -40e3, 12.5e3, &rtl());
        assert!(!is_artefact(&other), "{}", other.headline);
    }

    #[test]
    fn a_carrier_on_a_round_frequency_is_not_called_the_radio() {
        // the outside review: a generated carrier at 100 MHz came out
        // "Radio clock spur (10 x 10 MHz)", 68 % sure
        let fs = 240e3;
        let rf = 99.96e6;
        let mut x = noise(1 << 19, 0.01, 4);
        tone(&mut x, fs, 40e3, 0.3);
        // radio not known: listed at most as an alternative, weakly
        let (_, r) = identify_at(&x, fs, rf, 40e3, 12.5e3, &RadioInfo::default());
        assert!(!is_artefact(&r) || r.cands.len() == 1, "{}", r.headline);
        assert_ne!(r.verdict, Verdict::Likely, "{}", r.headline);
        if let Some(c) = r.cands.iter().find(|c| c.family == "Radio artefact") {
            assert!(c.name.starts_with("Possible"), "{}", c.name);
            assert!(c.confidence <= 0.2 + 1e-9, "{}", r.headline);
        }
        // an RTL-SDR has no harmonic at 100 MHz: no spur at all
        let (_, r) = identify_at(&x, fs, rf, 40e3, 12.5e3, &rtl());
        assert!(
            r.cands.iter().all(|c| c.family != "Radio artefact"),
            "{}",
            r.headline
        );
        // a HackRF has (10 x 10 MHz): possible, never likely
        let hackrf = RadioInfo {
            clock: RadioInfo::clock_of("hackrf"),
            dc_hz: Some(0.0),
        };
        let (_, r) = identify_at(&x, fs, rf, 40e3, 12.5e3, &hackrf);
        assert_eq!(
            r.cands[0].name, "Possible radio clock spur (10 x 10 MHz)",
            "{}",
            r.headline
        );
        assert_ne!(r.verdict, Verdict::Likely, "{}", r.headline);
    }

    #[test]
    fn the_dc_spike_is_where_the_radio_is_tuned() {
        // tune beside the DC spike: the radio is 50 kHz below the centre;
        // a station on the centre is not its DC offset
        let fs = 240e3;
        let mut x = noise(1 << 19, 0.01, 5);
        tone(&mut x, fs, 0.0, 0.3);
        tone(&mut x, fs, -50e3, 0.3);
        let radio = rtl().tuned_at(-50e3);
        let rf = 145.5e6;
        let (_, at_centre) = identify_at(&x, fs, rf, 0.0, 12.5e3, &radio);
        assert!(!is_artefact(&at_centre), "{}", at_centre.headline);
        let (_, at_lo) = identify_at(&x, fs, rf, -50e3, 12.5e3, &radio);
        assert!(
            at_lo.cands[0].name == "Radio DC offset (centre spike)",
            "{}",
            at_lo.headline
        );
        // where the radio is tuned not known: the centre is a possible spike
        let (_, unknown) = identify_at(&x, fs, rf, 0.0, 12.5e3, &RadioInfo::default());
        assert!(
            unknown.cands[0]
                .name
                .starts_with("Possible radio DC offset"),
            "{}",
            unknown.headline
        );
        assert_ne!(unknown.verdict, Verdict::Likely, "{}", unknown.headline);
    }

    #[test]
    fn a_rejected_region_keeps_its_own_frequency() {
        // nothing but noise between +20 and +40 kHz: the result says +30
        // kHz, not the span's centre
        let fs = 240e3;
        let x = noise(1 << 18, 0.01, 6);
        for (lo, hi) in [(20e3, 40e3), (20e3, 21e3)] {
            let r = identify_region(&x, fs, 100e6, lo, hi, &RadioInfo::default());
            assert!(!r.f.valid, "{}", r.headline);
            assert!(
                (r.f.centre_hz - 0.5 * (lo + hi)).abs() < 1.0,
                "{} {}",
                r.f.centre_hz,
                r.headline
            );
        }
    }

    #[test]
    fn signals_inside_a_narrower_radio_filter_are_found_one_by_one() {
        // 5 MS/s with the radio's filter 3.6 MHz wide: the edges are 17 dB
        // under the passband; the floor was taken there and the whole
        // passband came out as one signal
        let fs = 5e6;
        let n = 1 << 20;
        let mut x = noise(n, 0.02, 5);
        let mut f = x.clone();
        FftPlanner::new().plan_fft_forward(n).process(&mut f);
        for (k, v) in f.iter_mut().enumerate() {
            let hz = if k < n / 2 {
                k as f64
            } else {
                k as f64 - n as f64
            } * fs
                / n as f64;
            if hz.abs() > 1.8e6 {
                *v *= 0.14;
            }
        }
        FftPlanner::new().plan_fft_inverse(n).process(&mut f);
        x = f.iter().map(|v| v / n as f32).collect();
        for hz in [-1.2e6, -300e3, 700e3, 1.5e6] {
            tone(&mut x, fs, hz, 0.02);
        }
        let regs = find_regions(&x, fs, 12, 8.0);
        assert!(regs.len() >= 4, "{regs:?}");
        assert!(regs.iter().all(|r| r.bw_hz < 50e3), "{regs:?}");
    }

    #[test]
    fn hackrf_spurs_in_a_10_msps_span_are_named_as_possible_radio_artefacts() {
        // a 2 s capture at 10 MS/s: the centre spike (blank before: the
        // capture was cut to 0.4 s) and a 13 x 10 MHz spur with phase
        // noise on it (read "GMSK / MSK" before)
        let fs = 10e6;
        let mut x = noise(20_000_000, 0.02, 7);
        tone(&mut x, fs, 0.0, 0.3);
        let mut ph = 0.0f64;
        let mut seed = 99u64;
        for (i, v) in x.iter_mut().enumerate() {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            ph += ((seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 0.004;
            let a = 2.0 * PI * -1e6 * i as f64 / fs + ph;
            *v += Complex32::new(0.04 * a.cos() as f32, 0.04 * a.sin() as f32);
        }
        let rf = 131e6;
        let hackrf = RadioInfo {
            clock: RadioInfo::clock_of("hackrf"),
            dc_hz: Some(0.0),
        };
        let all = identify_all(&x, fs, rf, 12, &hackrf, |_| true);
        let name = |hz: f64| {
            all.iter()
                .find(|(r, _)| (r.centre_hz - hz).abs() < 5e3)
                .and_then(|(_, r)| r.cands.first().map(|c| c.name.clone()))
                .unwrap_or_default()
        };
        assert!(name(0.0).contains("DC offset"), "{}", name(0.0));
        assert!(
            name(-1e6).contains("Possible radio clock spur (13 x 10 MHz)"),
            "{}",
            name(-1e6)
        );
    }
}
