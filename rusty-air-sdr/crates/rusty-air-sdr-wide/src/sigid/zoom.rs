// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! A narrow channel looked at on its own ([`super::identify_at`]): an SSB
//! or CW receiver's passband, a click on an HF signal.

use super::artefact::explain_carrier;
use super::*;

/// A channel at most this wide is looked at on its own ([`identify_at`]).
pub(super) const ZOOM_MAX_WIDTH: f64 = 40e3;
/// The lowest rate it is brought to: room beside an SSB channel for the
/// noise floor, and for the decoders of the HF modes (12 and 48 kS/s).
pub(super) const ZOOM_MIN_RATE: f64 = 24e3;

/// [`identify_at`] of a narrow channel: `x` brought to `zr` around `hz`,
/// the strongest signal that reaches into the channel named.
pub(super) fn zoom_at(
    x: &[Complex32],
    fs: f64,
    sl: &Slice,
    hz: f64,
    width_hz: f64,
    zr: f64,
    radio: &RadioInfo,
) -> (Region, IdResult) {
    // `x` is a slice of the span: `hz` is from its centre, the region and the
    // result are given from the span's centre
    let rf_hz = sl.rf_hz + sl.shift_hz;
    let to_span = hz + sl.shift_hz;
    let z = baseband(x, fs, hz, zr);
    let half = 0.5 * width_hz;
    let (lo, hi) = sl.valid_offsets(radio);
    let (lo, hi) = (lo - hz, hi - hz);
    let valid = |r: &Region| r.lo_hz >= lo && r.hi_hz <= hi;
    let inside = |r: &&Region| r.hi_hz > -half && r.lo_hz < half;
    let mut regs = find_regions(&z, zr, usize::MAX, 6.0);
    regs.retain(valid);
    regs.truncate(64);
    let fine = regs
        .iter()
        .filter(inside)
        .max_by(|a, b| a.power_db.total_cmp(&b.power_db))
        .copied()
        .unwrap_or(Region {
            lo_hz: (-half).max(lo),
            hi_hz: half.min(hi),
            bw_hz: half.min(hi) - (-half).max(lo),
            ..Region::default()
        });
    // the other tone of an FSK pair with a wide shift (RTTY 450 / 850 Hz)
    // stands apart in fine bins: the two are one signal
    let partner = fsk_partner(&z, zr, &fine, &regs);
    let reg = match partner {
        Some(b) => join(&fine, &b),
        None => fine,
    };
    if partner.is_none() {
        // in fine bins speech falls apart into its harmonics and AM into
        // its carrier and sidebands: in bins of 40 Hz they are one signal
        // again, where its pieces come and go together (a row of FT8 or
        // CW signals side by side is keyed each on its own)
        let mut spans = psd(&z, zr, COARSE_BIN).span_regions(6.0);
        spans.retain(valid);
        let coarse = joined(spans.clone(), COARSE_GAP)
            .into_iter()
            .filter(|r| r.hi_hz > -half && r.lo_hz < half)
            .filter(|r| r.lo_hz <= reg.centre_hz && r.hi_hz >= reg.centre_hz)
            .max_by(|a, b| a.power_db.total_cmp(&b.power_db));
        if let Some(c) = coarse
            && c.bw_hz >= (2.0 * reg.bw_hz).max(WIDE_ONE)
            && one_signal(&z, zr, &c, &reg, &regs)
        {
            let rc = name_in(&z, zr, hz, &c, true, sl, radio);
            return (moved(&c, to_span), rc);
        }
        // a voice channel (SSB, AM) tuned by the user: all of it that is
        // over the noise, where its pieces come and go together
        if let Some(u) = channel_union(&spans, half)
            && width_hz >= VOICE_CHANNEL
            && rf_hz + hz < HF_TOP
            && u.bw_hz >= (3.0 * reg.bw_hz).max(WIDE_ONE)
            && one_signal(&z, zr, &u, &reg, &regs)
        {
            let ru = name_in(&z, zr, hz, &u, true, sl, radio);
            return (moved(&u, to_span), ru);
        }
    }
    let r = name_in(&z, zr, hz, &reg, partner.is_some(), sl, radio);
    (moved(&reg, to_span), r)
}

/// Regions closer than `gap` Hz as one (the formants of a voice are
/// hundreds of Hz apart, with little between them in a weak signal).
fn joined(mut v: Vec<Region>, gap: f64) -> Vec<Region> {
    v.sort_by(|a, b| a.lo_hz.total_cmp(&b.lo_hz));
    let mut out: Vec<Region> = Vec::new();
    for r in v {
        match out.last_mut() {
            Some(l) if r.lo_hz - l.hi_hz <= gap => *l = join(l, &r),
            _ => out.push(r),
        }
    }
    out
}

/// The regions in the channel `-half..half` as one, cut to the channel.
fn channel_union(spans: &[Region], half: f64) -> Option<Region> {
    let mut v = spans.iter().filter(|r| r.hi_hz > -half && r.lo_hz < half);
    let first = *v.next()?;
    let mut u = v.fold(first, |a, r| join(&a, r));
    u.lo_hz = u.lo_hz.max(-half);
    u.hi_hz = u.hi_hz.min(half);
    u.bw_hz = u.hi_hz - u.lo_hz;
    u.centre_hz = 0.5 * (u.lo_hz + u.hi_hz);
    Some(u)
}

/// A channel at least this wide is a voice channel (SSB 2.4 to 3 kHz,
/// AM), Hz.
const VOICE_CHANNEL: f64 = 1800.0;

/// How much the pieces of a voice vary in level, over 100 ms: the spread
/// over the mean (a steady carrier in noise about 0.05).
const COMES_AND_GOES: f64 = 0.25;

/// See [`joined`], Hz.
const COARSE_GAP: f64 = 250.0;

/// The narrowest wide signal looked for, Hz (AM with speech, SSB voice).
const WIDE_ONE: f64 = 500.0;

/// True when the fine regions inside `c` are pieces of one signal: AM (a
/// carrier in the middle with sound on both sides) or pieces whose levels
/// come and go together (the harmonics of a voice).
fn one_signal(z: &[Complex32], zr: f64, c: &Region, top: &Region, regs: &[Region]) -> bool {
    let mid = 0.5 * (c.lo_hz + c.hi_hz);
    if top.bw_hz < 120.0
        && (top.centre_hz - mid).abs() < 0.15 * c.bw_hz
        && top.centre_hz - c.lo_hz > 200.0
        && c.hi_hz - top.centre_hz > 200.0
    {
        return true;
    }
    let mut pieces: Vec<&Region> = regs
        .iter()
        .filter(|r| r.centre_hz >= c.lo_hz && r.centre_hz <= c.hi_hz)
        .collect();
    if pieces.len() < 2 {
        // one fine region holds little of it: the rest is under the
        // fine threshold, spread like speech
        return top.bw_hz < 0.3 * c.bw_hz;
    }
    pieces.sort_by(|a, b| b.power_db.total_cmp(&a.power_db));
    pieces.truncate(5);
    // syllables, not the 20 ms frames: speech harmonics move with the pitch
    let lv: Vec<Vec<f64>> = pieces
        .iter()
        .map(|r| smooth(&levels(z, zr, r), 5))
        .collect();
    // steady carriers side by side do not come and go: their levels
    // correlate by chance
    let cv = |v: &[f64]| {
        let m = v.iter().sum::<f64>() / v.len().max(1) as f64;
        let var = v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len().max(1) as f64;
        var.sqrt() / m.max(1e-30)
    };
    if lv.iter().map(|v| cv(v)).sum::<f64>() / (lv.len() as f64) < COMES_AND_GOES {
        return false;
    }
    let (mut sum, mut n) = (0.0, 0);
    for i in 0..lv.len() {
        for j in i + 1..lv.len() {
            sum += corr(&lv[i], &lv[j]);
            n += 1;
        }
    }
    n > 0 && sum / n as f64 >= 0.25
}

/// The moving mean of `x` over `n` values.
fn smooth(x: &[f64], n: usize) -> Vec<f64> {
    x.windows(n.min(x.len()).max(1))
        .map(|w| w.iter().sum::<f64>() / w.len() as f64)
        .collect()
}

/// Bins in which a wide HF signal (SSB voice, AM) is one region, Hz.
const COARSE_BIN: f64 = 40.0;

/// Name the signal of `reg` (Hz from `hz`) in `z` (at `zr`, `hz` at 0).
fn name_in(
    z: &[Complex32],
    zr: f64,
    hz: f64,
    reg: &Region,
    whole: bool,
    sl: &Slice,
    radio: &RadioInfo,
) -> IdResult {
    let pad = (reg.bw_hz * 0.15).max(zr / 4096.0 * 2.0);
    let (lo, hi) = sl.valid_offsets(radio);
    let o = Options {
        rf_hz: sl.rf_hz + sl.shift_hz + hz,
        lo_hz: (reg.lo_hz - pad).max(lo - hz),
        hi_hz: (reg.hi_hz + pad).min(hi - hz),
        whole,
    };
    let mut r = identify_verified(z, zr, &o, MAX_TRIES);
    // from the span's centre (the centre spike is found there)
    r.f.centre_hz += hz + sl.shift_hz;
    explain_carrier(&mut r, sl.span_rate, radio);
    r
}

/// Two regions as one.
fn join(a: &Region, b: &Region) -> Region {
    let (lo, hi) = (a.lo_hz.min(b.lo_hz), a.hi_hz.max(b.hi_hz));
    Region {
        lo_hz: lo,
        hi_hz: hi,
        centre_hz: 0.5 * (lo + hi),
        bw_hz: hi - lo,
        power_db: 10.0 * (10f64.powf(a.power_db / 10.0) + 10f64.powf(b.power_db / 10.0)).log10(),
        ..*a
    }
}

/// `reg` from `hz` again.
fn moved(reg: &Region, hz: f64) -> Region {
    Region {
        lo_hz: reg.lo_hz + hz,
        hi_hz: reg.hi_hz + hz,
        centre_hz: reg.centre_hz + hz,
        ..*reg
    }
}

/// `x` (at `fs`) with `hz` moved to 0 and brought to `rate`.
fn baseband(x: &[Complex32], fs: f64, hz: f64, rate: f64) -> Vec<Complex32> {
    let mut m = Vec::new();
    rusty_air_sdr_dsp::Mixer::new(fs, -hz).process(x, &mut m);
    let mut y = Vec::new();
    rusty_air_sdr_dsp::Resampler::new(fs, rate).process(&m, &mut y);
    y
}
