// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Wide signals that the fine bins of a span do not show as one: a weak one
//! ([`merge_wide`]) and one that fills most of the span ([`whole_span`]).

use super::*;

/// A wide signal of a few dB over the floor (a GSM cell) shows in fine bins
/// only as the lines that poke out of it: a comb 1.733 kHz apart, the
/// repeating dummy bursts of every slot. Those read as a dozen narrow
/// "signals" of a kHz or two, each named something else. In coarse bins the
/// signal stands as one plateau: when it is wide, the fine regions inside
/// it are pieces (two or more, or one that covers little of it) and there is
/// no gap down to the floor between them, the plateau is the signal.
///
/// The gap tells it from channels side by side (a trunked site, a PMR band):
/// coarse bins and their window run those together, too.
pub(super) fn merge_wide(x: &[Complex32], fs: f64, fine: &Psd, threshold_db: f64, r: &mut Vec<Region>) {
    let c = psd(x, fs, fs / 256.0);
    for w in c.span_regions(WIDE_THR_DB) {
        if w.bw_hz < WIDE_MIN_HZ {
            continue;
        }
        let inside = |q: &Region| q.centre_hz >= w.lo_hz && q.centre_hz <= w.hi_hz;
        let (n, covered, top_db) = r
            .iter()
            .filter(|q| inside(q))
            .fold((0, 0.0, f64::MIN), |(n, c, t), q| {
                (n + 1, c + q.bw_hz, t.max(q.power_db))
            });
        // one fine region that is most of it is the same signal, measured
        // finer: by width, or by power (a strong narrow carrier, a radio's
        // own spike or spur, spreads over a few coarse bins and stands as a
        // plateau 200-350 kHz wide at 10 MS/s; its one fine region holds
        // all of that power). A second weak peak on a raised noise
        // floor must not swallow the strong channel into the plateau.
        let holds_it = top_db >= w.power_db - WIDE_MAX_POWER_LOSS_DB;
        if holds_it || (n == 1 && covered >= WIDE_MAX_COVER * w.bw_hz) {
            continue;
        }
        // a low rise of the floor (a filter's hump, a skirt) is no signal
        // of the strength that was asked for, unless it is a weak GSM cell
        if n == 0 && w.snr_db < threshold_db && !gsm_plateau(x, fs, &w) {
            continue;
        }
        if n > 0 && !filled(fine, &w) {
            continue;
        }
        r.retain(|q| !inside(q));
        r.push(w);
    }
}

/// True when the fine bins between the ends of `w` are over the floor all
/// the way, and at about one level.
fn filled(p: &Psd, w: &Region) -> bool {
    let half = ((FILL_SMOOTH_HZ / p.bin_hz / 2.0).round() as usize).max(1);
    let pad = 0.1 * w.bw_hz;
    let (a, b) = (p.index(w.lo_hz + pad), p.index(w.hi_hz - pad));
    let v: Vec<f64> = (a..=b)
        .map(|i| {
            let (l, h) = (i.saturating_sub(half), (i + half).min(p.db.len() - 1));
            10.0 * (p.db[l..=h].iter().map(|d| lin(*d)).sum::<f64>() / (h - l + 1) as f64).log10()
        })
        .collect();
    let low = quantile(&v, 0.10);
    low >= p.band_floor_db + FILL_MIN_DB && low >= quantile(&v, 0.90) - FILL_SPREAD_DB
}

/// The coarse plateau: dB over the floor, its width at least, and the share
/// of it a single fine region inside covers to be left as it is.
const WIDE_THR_DB: f64 = 3.0;
const WIDE_MIN_HZ: f64 = 120e3;
const WIDE_MAX_COVER: f64 = 0.5;
/// How much of the plateau's power (dB) a single fine region inside may
/// miss and still be the whole of it.
const WIDE_MAX_POWER_LOSS_DB: f64 = 1.0;
/// [`filled`]: the smoothing (two lines of the GSM comb), how far the low
/// parts are over the floor at least and under the high ones at most.
const FILL_SMOOTH_HZ: f64 = 3.5e3;
const FILL_MIN_DB: f64 = 1.5;
const FILL_SPREAD_DB: f64 = 15.0;

/// A signal that fills most of the span (DVB-T at 10 MS/s, DAB at 2 MS/s).
/// Its spectrum alone looks like the passband of a radio whose filter is
/// narrower than the span ([`Psd::passband`]), which must not become a
/// "signal" on every empty band. What tells them apart is in the time
/// domain: noise has neither symbols that repeat their start (OFDM) nor a
/// symbol clock.
pub(super) fn whole_span(x: &[Complex32], fs: f64, p: &Psd, r: &[Region]) -> Option<Region> {
    let (lo, hi) = p.passband?;
    let bw = hi - lo;
    if p.band_floor_db < p.floor_db + EDGE_DROP_DB || r.iter().any(|q| q.bw_hz > 0.2 * bw) {
        return None;
    }
    let n = (x.len().min(1 << 20) + 1).next_power_of_two() / 2;
    let mut planner = FftPlanner::new();
    let (fwd, inv) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
    let mut b = x[..n].to_vec();
    fwd.process(&mut b);
    // the passband alone, without the narrow signals in it: two carriers
    // beat with each other like a clock
    let hz = |k: usize| (if k < n / 2 { k as f64 } else { k as f64 - n as f64 }) * fs / n as f64;
    for (k, v) in b.iter_mut().enumerate() {
        let f = hz(k);
        let near = |q: &Region| f > q.lo_hz - 2.0 * p.bin_hz && f < q.hi_hz + 2.0 * p.bin_hz;
        if f < lo || f > hi || r.iter().any(near) {
            *v = Complex32::default();
        }
    }
    let mut ac: Vec<Complex32> = b.iter().map(|v| Complex32::new(v.norm_sqr(), 0.0)).collect();
    inv.process(&mut ac);
    let r0 = f64::from(ac[0].re).max(1e-30);
    let mag: Vec<f64> = ac[MIN_LAG.min(n / 4)..n / 4].iter().map(|v| f64::from(v.norm()) / r0).collect();
    let top = mag.iter().copied().fold(0.0, f64::max);
    let repeats = top > 0.02 && top > 10.0 * median(&mag);
    if !repeats {
        inv.process(&mut b);
        let env: Vec<f32> = b.iter().map(|v| v.norm_sqr()).collect();
        let (l, _) = rate_line(&env, fs, 0.4 * bw, (1.05 * bw).min(0.49 * fs));
        if !(l.ok && l.db > CLOCK_DB) {
            return None;
        }
    }
    let level = p.band_floor_db - p.floor_db;
    let floor = lin(p.floor_db);
    Some(Region {
        lo_hz: lo,
        hi_hz: hi,
        centre_hz: 0.5 * (lo + hi),
        bw_hz: bw,
        snr_db: level,
        power_db: 10.0 * ((lin(p.band_floor_db) - floor) * bw / p.bin_hz).log10(),
    })
}

/// [`whole_span`]: the edges of the span are this far under its middle.
const EDGE_DROP_DB: f64 = 6.0;
/// The shortest symbol looked for, samples: the band edges of filtered noise
/// correlate over fewer.
const MIN_LAG: usize = 256;
/// The line of a symbol clock over the bins around it, dB.
const CLOCK_DB: f64 = 12.0;
