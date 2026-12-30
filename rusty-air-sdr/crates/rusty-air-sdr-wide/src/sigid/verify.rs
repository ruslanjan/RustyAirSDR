// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The proof: the decoders of the best candidates are run on the capture.
//!
//! The measurements of [`identify`] say what a signal looks like; many
//! modes look alike (4FSK at 4800 Bd is DMR, P25, NXDN, YSF or M17), and a
//! misread modulation class sinks the right row. A decoder that reads
//! frames out of the capture settles it. A decoder that reads nothing
//! proves nothing (a capture of a second holds no frame of a slow mode),
//! so it does not count against a candidate.
//!
//! Not every receiver's output is proof: a meter, a tone decoder or an
//! analogue demodulator reports on any carrier. The control is the same
//! capture played backwards: a frame with a sync word and a checksum is
//! not there any more, a measurement still is. Only a decoder that reads
//! the capture and not its mirror counts.

use super::*;
use std::time::{Duration, Instant};

/// Receivers tried at most per signal ([`BUDGET`] bounds the time). With 4, a DECT or AWS L-band signal ran out of
/// tries on look-alikes before its own receiver had its turn.
pub const MAX_TRIES: usize = 8;

/// Receivers whose output has no frame check: text, tones and pictures come
/// out of any signal now and then, forward and not on the mirror (an HFDL
/// signal "read" by the PSK31 receiver, an SSTV picture by the tone decoders).
/// The analogue receivers give no message at all.
const UNCHECKED: &[&str] = &[
    "am", "nfm", "usb", "lsb", "autospec", "beacon_prop", "cis_36_mfsk", "contestia", "coquelet_8", "crowd36", "cw", "dfcw_grabber", "dominoex",
    "fsk441", "fsk_modem", "fsq", "gw_fsk", "hellschreiber", "hf_beacons", "hf_waveform_id", "ifkp", "mfsk", "mt63",
    "multitone_paging", "ndb", "olivia", "ook_pulse", "piccolo_mk_vi", "psk31", "psk_demodulator_experimental",
    "qrss_grabber", "radar_pulse", "rtty", "sstv", "thor", "throb", "time_signals", "tones", "weather_fax",
    "what_satellite_is_this",
];

/// Receivers of a whole family: a frame says the family, not which of its
/// modes it is, so they do not go over a mode that measured better.
const GENERIC: &[&str] = &["cubesat_telemetry", "digital_voice_auto"];

/// Samples a receiver is given at most (at its own rate).
const MAX_FEED: usize = 6 << 20;

/// The time all the tries of one signal may take.
const BUDGET: Duration = Duration::from_secs(4);

/// [`identify`], then the decoders of the best `tries` candidates on the
/// same samples ([`verify`]).
pub fn identify_verified(x: &[Complex32], fs: f64, o: &Options, tries: usize) -> IdResult {
    let t0 = Instant::now();
    let mut r = identify_impl(x, fs, o);
    verify(x, fs, &mut r, tries);
    r.ms = t0.elapsed().as_secs_f64() * 1e3;
    r
}

/// Short bursts often measure as FM without a symbol clock. Reserve up
/// to half of the normal decoder budget for the closest in-band digital
/// voice formats, even if their modulation score kept them off the list.
fn voice_probes(f: &Features) -> Vec<&'static Signature> {
    if !matches!(f.module, Mod::Fm | Mod::Fsk2 | Mod::Fsk4 | Mod::Gmsk)
        || !(2e3..=14e3).contains(&f.obw_hz)
    {
        return Vec::new();
    }
    let mhz = f.rf_hz / 1e6;
    let mut probes = Vec::new();
    for s in signatures() {
        let k = &s.k;
        if s.mode.is_none()
            || k.family != "Digital voice"
            || !matches!(k.module, Mod::Fsk4 | Mod::Gmsk)
            || !k.bands.chunks_exact(2).any(|b| (b[0]..=b[1]).contains(&mhz))
        {
            continue;
        }
        let ratio = k
            .bw
            .iter()
            .map(|bw| (bw / f.obw_hz).max(f.obw_hz / bw))
            .fold(f64::MAX, f64::min);
        if ratio <= 1.8 {
            probes.push((ratio, s));
        }
    }
    probes.sort_by(|a, b| a.0.total_cmp(&b.0));
    probes
        .into_iter()
        .take(MAX_TRIES / 2)
        .map(|(_, s)| s)
        .collect()
}

/// Run up to `tries` decoders, starting with the highest scoring candidates,
/// on `x` (the samples `r` was made from). A candidate whose decoder reads
/// frames goes to the top with the count in its evidence; the confidences,
/// the verdict and the headline follow.
pub fn verify(x: &[Complex32], fs: f64, r: &mut IdResult, tries: usize) {
    if !r.f.valid || tries == 0 || !(fs > 0.0 && fs.is_finite()) {
        return;
    }
    let t0 = Instant::now();
    let x = &x[..x.len().min(4 << 20)];
    let mut base: Option<Vec<Complex32>> = None;
    let mut tried = Vec::new();
    // receivers that report on the mirrored capture too
    let mut unsure: Vec<ModeId> = Vec::new();
    let centre = r.f.centre_hz;
    let rf = r.f.rf_hz;
    let probes = voice_probes(&r.f);
    let mut modes: Vec<_> = r.cands.iter().filter_map(|c| c.mode).collect();
    let first = modes.len().min(3);
    modes.splice(first..first, probes.iter().filter_map(|s| s.mode));
    for mode in modes {
        if tried.contains(&mode) || UNCHECKED.contains(&mode.0) {
            continue;
        }
        if tried.len() >= tries.min(MAX_TRIES) || t0.elapsed() > BUDGET {
            break;
        }
        let Some(info) = rusty_air_sdr_modes::registry::info(mode) else {
            continue;
        };
        let rate = info.sample_rate;
        // a receiver far wider than the capture cannot be fed from it
        if !(rate > 0.0 && rate <= 4.0 * fs) || x.len() as f64 * rate / fs > MAX_FEED as f64 {
            continue;
        }
        let b = base.get_or_insert_with(|| {
            let mut m = Vec::new();
            rusty_air_sdr_dsp::Mixer::new(fs, -centre).process(x, &mut m);
            m
        });
        let n = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            decode_count(mode, b, fs, rate, rf)
        }))
        .unwrap_or(0);
        let mut n = n;
        if n > 0 {
            let mut back = b.clone();
            back.reverse();
            let m = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                decode_count(mode, &back, fs, rate, rf)
            }))
            .unwrap_or(1);
            if m > 0 {
                n = 0;
                unsure.push(mode);
            }
        }
        tried.push(mode);
        // One receiver may serve multiple rows (NXDN48 and NXDN96).
        // Credit its best match once. An unranked row needs proof to appear.
        if let Some(c) = r.cands.iter_mut().find(|c| c.mode == Some(mode)) {
            c.decodes = Some(n);
        } else if n > 0
            && let Some(&s) = probes.iter().find(|s| s.mode == Some(mode))
        {
            let mut c = Candidate::from(s);
            c.decodes = Some(n);
            r.cands.push(c);
        }
    }
    if tried.is_empty() {
        return;
    }
    let secs = x.len() as f64 / fs;
    let mut any = false;
    for (i, c) in r.cands.iter_mut().enumerate() {
        match c.decodes {
            Some(n) if n > 0 => {
                c.evidence.push(format!(
                    "its decoder read {n} frame{} from this capture",
                    if n == 1 { "" } else { "s" }
                ));
                // over every candidate that is only measured; among the
                // decoded the measurements still rank (frame counts of
                // two modes do not compare)
                if i > 0 && c.mode.is_some_and(|m| GENERIC.contains(&m.0)) {
                    c.decodes = None;
                } else {
                    c.score += 100.0;
                    any = true;
                }
            }
            Some(_) if c.mode.is_some_and(|m| unsure.contains(&m)) => c.evidence.push(
                "its receiver reports on this capture, and on its mirror too: no proof".into(),
            ),
            Some(_) => c.evidence.push(format!(
                "its decoder read nothing in {secs:.1} s (a longer capture may)"
            )),
            None => {}
        }
    }
    if !any {
        return;
    }
    r.cands.sort_by(|a, b| b.score.total_cmp(&a.score));
    for c in &mut r.cands {
        c.score = c.score.min(100.0);
    }
    calibrate(r);
    // frames are proof: the decoded candidates share at least 95 %
    let nd = r
        .cands
        .iter()
        .filter(|c| c.decodes.is_some_and(|n| n > 0))
        .count();
    let rest: f64 = r
        .cands
        .iter()
        .filter(|c| !c.decodes.is_some_and(|n| n > 0))
        .map(|c| c.confidence)
        .sum();
    let scale = if rest > 0.05 { 0.05 / rest } else { 1.0 };
    for c in &mut r.cands {
        if c.decodes.is_some_and(|n| n > 0) {
            c.confidence = c.confidence.max((1.0 - rest * scale) / nd as f64);
        } else {
            c.confidence *= scale;
        }
    }
    r.verdict = if nd == 1 {
        Verdict::Likely
    } else {
        Verdict::Ambiguous
    };
    r.headline = headline(r);
}

/// The frames the receiver of `mode` reads from `x` (at `fs`, the signal
/// at the centre).
fn decode_count(mode: ModeId, x: &[Complex32], fs: f64, rate: f64, rf: f64) -> usize {
    let Some(mut rx) = rusty_air_sdr_modes::registry::receiver(mode) else {
        return 0;
    };
    let mut y = Vec::new();
    if (rate / fs - 1.0).abs() < 1e-9 {
        y.extend_from_slice(x);
    } else {
        rusty_air_sdr_dsp::Resampler::new(fs, rate).process(x, &mut y);
    }
    rx.set_tuning(rf, 0.0);
    let mut n = 0;
    for block in y.chunks(16_384) {
        let mut out = rusty_air_sdr_core::RxOutput::default();
        rx.process(block, &mut out);
        n += out.decodes.len();
    }
    n += rx.flush().decodes.len();
    n.max(rx.status().decodes as usize)
}
