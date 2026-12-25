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
use super::zoom::{ZOOM_MAX_WIDTH, ZOOM_MIN_RATE, zoom_at};
use super::*;

/// The lowest rate a region is brought to (the narrow receivers that its
/// decoders need take up to 4x the rate they are fed).
const NARROW_RATE: f64 = 96e3;

/// Where samples sit in a radio's span. The identifier's capture keeps
/// only a slice of the span around one signal (brought to baseband while
/// collecting): the slice's centre is `shift_hz` from the span's centre
/// `rf_hz`, and the span is `span_rate` wide. The rules that name the radio's
/// own artefacts (the centre spike) need the span, not the slice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slice {
    /// The span's centre, Hz.
    pub rf_hz: f64,
    /// The samples' centre, Hz from the span's centre.
    pub shift_hz: f64,
    /// The span's sample rate.
    pub span_rate: f64,
}

impl Slice {
    /// Edges of real signal relative to this slice. Mixing a slice or zoom
    /// to baseband does not make the radio's wrapped bins valid again.
    pub(super) fn valid_offsets(&self, radio: &RadioInfo) -> (f64, f64) {
        let (lo, hi) = rusty_air_sdr_engine::valid_span(self.span_rate, -radio.dc_hz.unwrap_or(0.0));
        (lo - self.shift_hz, hi - self.shift_hz)
    }

    /// Samples of the whole span.
    pub fn whole(rf_hz: f64, fs: f64) -> Slice {
        Slice {
            rf_hz,
            shift_hz: 0.0,
            span_rate: fs,
        }
    }
}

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
    identify_region_in(x, fs, &Slice::whole(rf_hz, fs), lo_hz, hi_hz, radio)
}

/// [`identify_region`] on samples of a slice of the span (`lo_hz` and
/// `hi_hz` from the slice's centre). The result's `centre_hz` is from the
/// span's centre.
pub fn identify_region_in(
    x: &[Complex32],
    fs: f64,
    s: &Slice,
    lo_hz: f64,
    hi_hz: f64,
    radio: &RadioInfo,
) -> IdResult {
    // a narrow region of a wide span: brought to baseband first. The
    // identifier and its decoders keep 4 Mi samples, 0.4 s at the 10 MS/s
    // of a HackRF: a 2 s capture was cut to that, narrow carriers came out
    // "too short a capture" and the decoders read nothing
    let c = 0.5 * (lo_hz + hi_hz);
    let out = narrow_rate(hi_hz - lo_hz);
    let rf_hz = s.rf_hz + s.shift_hz;
    if hi_hz > lo_hz && out <= 0.5 * fs {
        let mut m = Vec::new();
        rusty_air_sdr_dsp::Mixer::new(fs, -c).process(x, &mut m);
        let mut y = Vec::new();
        rusty_air_sdr_dsp::Resampler::new(fs, out).process(&m, &mut y);
        let o = Options {
            rf_hz: rf_hz + c,
            lo_hz: lo_hz - c,
            hi_hz: hi_hz - c,
            whole: false,
        };
        let mut r = identify_verified(&y, out, &o, MAX_TRIES);
        if !r.f.valid {
            // nothing measured: the middle of the region, not of whatever
            // window the measurement stopped in
            r.f.centre_hz = 0.0;
        }
        // from the span's centre again (the centre spike is found there)
        r.f.centre_hz += c + s.shift_hz;
        explain_carrier(&mut r, s.span_rate, radio);
        return r;
    }
    let o = Options {
        rf_hz,
        lo_hz,
        hi_hz,
        whole: false,
    };
    let mut r = identify_verified(x, fs, &o, MAX_TRIES);
    if !r.f.valid && hi_hz > lo_hz {
        // a rejected region: its own middle, not 0 (the span's centre)
        r.f.centre_hz = c;
    }
    r.f.centre_hz += s.shift_hz;
    explain_carrier(&mut r, s.span_rate, radio);
    r
}

/// The rate a region `width_hz` wide is brought to before it is named.
pub fn narrow_rate(width_hz: f64) -> f64 {
    (3.0 * width_hz).max(NARROW_RATE)
}

/// The rate of the slice that [`identify_at`] needs around a signal of
/// about `width_hz` (a mode's width): wide enough to find the signal's own
/// edges and the noise beside it.
pub fn slice_rate_at(width_hz: f64) -> f64 {
    (8.0 * width_hz).max(2.0 * NARROW_RATE)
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
    identify_signal_in(x, fs, &Slice::whole(rf_hz, fs), reg, radio)
}

fn identify_signal_in(x: &[Complex32], fs: f64, s: &Slice, reg: &Region, radio: &RadioInfo) -> IdResult {
    let pad = (reg.bw_hz * 0.15).max(fs / 4096.0 * 2.0);
    let (lo, hi) = s.valid_offsets(radio);
    identify_region_in(x, fs, s, (reg.lo_hz - pad).max(lo), (reg.hi_hz + pad).min(hi), radio)
}

/// Name the signal at `hz` (a click, the tuned channel, a scan hit). The
/// width of a mode or of a hit is not the signal's (a 25 kHz carrier
/// under a 12.5 kHz mode is measured whole): the signal's own edges are
/// looked up, `width_hz` is used only when nothing stands out there.
///
/// A narrow channel (an SSB or CW receiver, a click on an HF signal) is
/// first brought to a narrow rate around `hz` and its signals looked up in
/// bins of a few Hz ([`ZOOM_MAX_WIDTH`]). In the bins of the whole span
/// (586 Hz at 2.4 MS/s) the signals of a busy HF band run together: a
/// CW signal in a 200 kHz span came out as one 197 kHz "OFDM" region
/// with a dozen others, and the strongest of them was named.
pub fn identify_at(
    x: &[Complex32],
    fs: f64,
    rf_hz: f64,
    hz: f64,
    width_hz: f64,
    radio: &RadioInfo,
) -> (Region, IdResult) {
    identify_at_in(x, fs, &Slice::whole(rf_hz, fs), hz, width_hz, radio)
}

/// [`identify_at`] on samples of a slice of the span: `hz` from the slice's
/// centre; the region and the result are from the span's centre.
pub fn identify_at_in(
    x: &[Complex32],
    fs: f64,
    s: &Slice,
    hz: f64,
    width_hz: f64,
    radio: &RadioInfo,
) -> (Region, IdResult) {
    let (lo, hi) = s.valid_offsets(radio);
    if !(lo..=hi).contains(&hz) {
        // A clipped empty region must never become a request for the
        // strongest signal. This also covers direct callers such as scans.
        let centre_hz = s.shift_hz + hz;
        let mut id = IdResult::default();
        id.f.centre_hz = centre_hz;
        id.headline = "Outside the captured band.".into();
        let reg = Region { centre_hz, lo_hz: centre_hz, hi_hz: centre_hz, ..Region::default() };
        return (reg, id);
    }
    let zr = (4.0 * width_hz).max(ZOOM_MIN_RATE);
    if width_hz <= ZOOM_MAX_WIDTH && zr <= 0.5 * fs {
        return zoom_at(x, fs, s, hz, width_hz, zr, radio);
    }
    let mut reg = region_at(x, fs, hz, width_hz.max(fs / 4096.0 * 8.0));
    if reg.lo_hz < lo || reg.hi_hz > hi {
        reg.lo_hz = reg.lo_hz.max(lo);
        reg.hi_hz = reg.hi_hz.min(hi);
        reg.bw_hz = reg.hi_hz - reg.lo_hz;
        reg.centre_hz = 0.5 * (reg.lo_hz + reg.hi_hz);
    }
    let r = identify_signal_in(x, fs, s, &reg, radio);
    let reg = Region {
        lo_hz: reg.lo_hz + s.shift_hz,
        hi_hz: reg.hi_hz + s.shift_hz,
        centre_hz: reg.centre_hz + s.shift_hz,
        ..reg
    };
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
    let hf = rf_hz > 0.0 && rf_hz < HF_TOP;
    let mut out: Vec<(Region, IdResult)> = Vec::new();
    // A strong carrier in the wrapped part must not displace a genuine
    // one. Limit the expensive identifications after filtering the peaks.
    let regions = regions_of_span(x, fs, rf_hz, usize::MAX, 8.0);
    let (lo, hi) = Slice::whole(rf_hz, fs).valid_offsets(radio);
    let inside = |r: &Region| r.lo_hz >= lo && r.hi_hz <= hi && keep(r);
    for reg in regions.into_iter().filter(inside).take(max_n) {
        if hf && reg.bw_hz <= ZOOM_MAX_WIDTH {
            // as "Tuned channel" on it: in fine bins, the two tones of
            // an FSK pair as one signal (each tone was named apart)
            let w = (1.3 * reg.bw_hz).max(300.0);
            let (r, id) = identify_at(x, fs, rf_hz, reg.centre_hz, w, radio);
            let same = |q: &Region| {
                (q.lo_hz - r.lo_hz).abs() < 0.2 * r.bw_hz
                    && (q.hi_hz - r.hi_hz).abs() < 0.2 * r.bw_hz
            };
            if !out.iter().any(|(q, _)| same(q)) {
                out.push((r, id));
            }
            continue;
        }
        let id = identify_signal(x, fs, rf_hz, &reg, radio);
        out.push((reg, id));
    }
    out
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
