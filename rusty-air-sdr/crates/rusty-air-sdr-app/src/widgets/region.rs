// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The signal under the pointer: its edges in the spectrum, for
//! "Identify signal" (the C++ app marks the region in the same way).

use crate::widgets::spectrum::{Band, floor_and_peak};
use rusty_air_sdr_core::Hz;
use std::ops::Range;

/// A signal must be this far above the noise floor, dB.
const ABOVE_FLOOR_DB: f32 = 6.0;
/// The search for an edge goes over a dip of this many bins.
const GAP_BINS: usize = 3;

/// The bins of the signal at `bin`: from `bin` to both sides while the
/// level is over the floor (`floor` dB) by [`ABOVE_FLOOR_DB`]; short dips
/// do not end it. The signal can start up to `reach` bins beside `bin` (the
/// pointer is seldom exact). None when there is only noise there.
pub fn signal_bins(spec: &[f32], bin: usize, floor: f32, reach: usize) -> Option<Range<usize>> {
    let n = spec.len();
    if n == 0 || !floor.is_finite() {
        return None;
    }
    let bin = bin.min(n - 1);
    let over = |i: usize| spec[i].is_finite() && spec[i] >= floor + ABOVE_FLOOR_DB;
    // the nearest bin over the threshold, at most `reach` away
    let start = (0..=reach).find_map(|d| {
        let (a, b) = (bin.checked_sub(d), bin + d);
        a.filter(|&i| over(i)).or_else(|| (b < n && over(b)).then_some(b))
    })?;
    let (mut lo, mut hi) = (start, start);
    let mut gap = 0;
    for i in (0..start).rev() {
        if over(i) {
            lo = i;
            gap = 0;
        } else {
            gap += 1;
            if gap > GAP_BINS {
                break;
            }
        }
    }
    gap = 0;
    for i in start + 1..n {
        if over(i) {
            hi = i;
            gap = 0;
        } else {
            gap += 1;
            if gap > GAP_BINS {
                break;
            }
        }
    }
    Some(lo..hi + 1)
}

/// The fine trace of a zoomed view (`SpectrumDetail`): its bins, the part
/// of the band they cover (fractions) and the FFT size over the whole band.
#[derive(Debug, Clone, Copy)]
pub struct Fine<'a> {
    pub db: &'a [f32],
    pub span: (f64, f64),
    pub fft: usize,
}

/// The region (low and high edge, Hz from the centre) that "Identify
/// signal" takes for a click at `freq` (Hz): what the user sees there,
/// finest first.
///
/// 1. A faint mark (`faint`, Hz from the centre) under the pointer: the
///    long average found it, the spectrum may show nothing there.
/// 2. The signal in the fine trace of a zoomed view, when it covers `freq`
///    and its bins are narrower than the spectrum's.
/// 3. The signal in the spectrum (`spec`, the whole band).
/// 4. Only noise: a small part of the view (`view_rate` Hz wide) around it.
///
/// `hz_per_px`: the pointer may be 6 pixels beside the signal.
pub fn click_region(spec: &[f32], fine: Option<Fine<'_>>, faint: &[rusty_air_sdr_engine::faint::FaintSignal], band: Band, hz_per_px: f64, view_rate: f64, freq: Hz) -> (Hz, Hz) {
    let half_band = band.rate / 2.0;
    let at = freq - band.center;
    let slack = 6.0 * hz_per_px.max(0.0);
    let clamp = |lo: f64, hi: f64| (lo.max(-half_band), hi.min(half_band));
    // the signal with some room on each side for its skirts
    let padded = |lo: f64, hi: f64, bin: f64| {
        let pad = ((hi - lo) * 0.15).max(0.0) + 2.0 * bin;
        clamp(lo - pad, hi + pad)
    };
    let coarse_bin = if spec.is_empty() { 0.0 } else { band.rate / spec.len() as f64 };
    // 1. a faint mark: the nearest one that the pointer is on (or beside)
    let mark = faint
        .iter()
        .filter(|f| at >= f.lo_hz - slack && at <= f.hi_hz + slack)
        .min_by(|a, b| dist(at, a.lo_hz, a.hi_hz).total_cmp(&dist(at, b.lo_hz, b.hi_hz)));
    if let Some(f) = mark {
        let bin = ((f.hi_hz - f.lo_hz) / 8.0).max(1.0).min(coarse_bin.max(1.0));
        return padded(f.lo_hz, f.hi_hz, bin);
    }
    // 2. the fine trace of a zoomed view
    if let Some(f) = fine.filter(|f| f.fft > 0 && !f.db.is_empty())
        && let Some(r) = fine_region(f, band, freq, slack)
    {
        return r;
    }
    // 3. the spectrum of the whole band
    if coarse_bin > 0.0 {
        let n = spec.len();
        let i = (((freq - band.lo()) / coarse_bin).floor().max(0.0) as usize).min(n - 1);
        let reach = (slack / coarse_bin).ceil() as usize;
        if let Some(floor) = floor_and_peak(spec).map(|p| p.0)
            && let Some(r) = signal_bins(spec, i, floor, reach)
        {
            let lo = r.start as f64 * coarse_bin - half_band;
            let hi = r.end as f64 * coarse_bin - half_band;
            return padded(lo, hi, coarse_bin);
        }
    }
    // 4. only noise
    let half = (view_rate * 0.02).max(coarse_bin * 8.0);
    (at - half, at + half)
}

/// How far `at` is from the edges `lo..hi` (0 inside).
fn dist(at: f64, lo: f64, hi: f64) -> f64 {
    if at < lo { lo - at } else if at > hi { at - hi } else { 0.0 }
}

/// The signal at `freq` in the fine trace, Hz from the centre.
fn fine_region(f: Fine<'_>, band: Band, freq: Hz, slack: f64) -> Option<(Hz, Hz)> {
    let bin = band.rate / f.fft as f64;
    let n = f.db.len();
    let lo_hz = band.lo() + f.span.0 * band.rate;
    let i = ((freq - lo_hz) / bin).floor();
    if bin <= 0.0 || !(0.0..n as f64).contains(&i) {
        return None;
    }
    let floor = floor_and_peak(f.db)?.0;
    let r = signal_bins(f.db, i as usize, floor, (slack / bin).ceil() as usize)?;
    // a signal that runs off the trace: the spectrum of the whole band knows its edges better
    if r.start == 0 || r.end == n {
        return None;
    }
    let lo = lo_hz + r.start as f64 * bin - band.center;
    let hi = lo_hz + r.end as f64 * bin - band.center;
    let pad = (hi - lo) * 0.15 + 2.0 * bin;
    Some(((lo - pad).max(-band.rate / 2.0), (hi + pad).min(band.rate / 2.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_edges() {
        let mut s = vec![-100.0f32; 200];
        for v in &mut s[50..80] {
            *v = -60.0;
        }
        s[60] = -99.0; // a dip of one bin
        assert_eq!(signal_bins(&s, 65, -100.0, 4), Some(50..80));
        // the pointer is 3 bins beside the signal
        assert_eq!(signal_bins(&s, 47, -100.0, 4), Some(50..80));
        assert_eq!(signal_bins(&s, 82, -100.0, 4), Some(50..80));
        // only noise
        assert_eq!(signal_bins(&s, 150, -100.0, 4), None);
        assert_eq!(signal_bins(&[], 0, -100.0, 4), None);
        assert_eq!(signal_bins(&s, 9999, f32::NAN, 4), None);
        // a signal at the edge of the band
        for v in &mut s[190..] {
            *v = -50.0;
        }
        assert_eq!(signal_bins(&s, 199, -100.0, 0), Some(190..200));
    }

    #[test]
    fn a_faint_mark_or_the_fine_trace_comes_before_the_coarse_bins() {
        use rusty_air_sdr_engine::faint::FaintSignal;
        let band = Band { center: 100e6, rate: 2.4e6 };
        // 2048 coarse bins of 1172 Hz, only noise
        let spec = vec![-100.0f32; 2048];
        let mark = FaintSignal { lo_hz: 300_000.0, hi_hz: 302_000.0, snr_db: -9.0, sigma: 9.0, faint: true, spur: false };
        let f = 100.301e6;
        // the faint mark: about its 2 kHz, not 18.75 kHz of view or coarse bins
        let (lo, hi) = click_region(&spec, None, std::slice::from_ref(&mark), band, 100.0, 2.4e6, f);
        assert!(lo > 299_000.0 && lo < 300_000.0 && hi > 302_000.0 && hi < 303_000.0, "{lo} {hi}");
        // without the mark: the small part of the view
        let (lo, hi) = click_region(&spec, None, &[], band, 100.0, 2.4e6, f);
        assert!(hi - lo >= 8.0 * 1171.0, "{lo} {hi}");
        // a zoomed fine trace with 75 Hz bins over 0.6..0.65 of the band shows a 1.5 kHz signal
        let fft = 32768;
        let bin = 2.4e6 / fft as f64;
        let mut db = vec![-120.0f32; (0.05 * fft as f64) as usize];
        let base = 100e6 - 1.2e6 + 0.6 * 2.4e6;
        let (a, b) = (((f - base) / bin) as usize, ((f + 1500.0 - base) / bin) as usize);
        for v in &mut db[a..b] {
            *v = -90.0;
        }
        let fine = Fine { db: &db, span: (0.6, 0.65), fft };
        let (lo, hi) = click_region(&spec, Some(fine), &[], band, 10.0, 75_000.0, f + 700.0);
        assert!(lo > 300_000.0 && lo < 301_000.0 && hi > 302_500.0 && hi < 303_000.0, "{lo} {hi}");
        // the mark wins over the fine trace when the marks are shown
        let (lo, _) = click_region(&spec, Some(fine), std::slice::from_ref(&mark), band, 10.0, 75_000.0, f);
        assert!(lo < 300_000.0, "{lo}");
    }
}
