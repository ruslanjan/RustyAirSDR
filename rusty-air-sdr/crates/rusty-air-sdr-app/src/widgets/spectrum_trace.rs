// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What the curve of the spectrum is drawn from, and its peak hold. The bins are counted from 0 Hz, so both keep their
//! frequencies when the radio moves.

use super::spectrum::Band;
use super::waterfall_detail::{covers, in_band, noise_gain_db, remap};
use rusty_air_sdr_core::Hz;
use rusty_air_sdr_engine::SpectrumDetail;

/// The part of `band` that `d` covers (fractions). `d` can be from before a retune.
pub fn detail_span(d: &SpectrumDetail, band: Band) -> (f64, f64) {
    let moved = detail_moved(d, band);
    (d.span.0 + moved, d.span.1 + moved)
}

/// How far above the centre of `band` the radio was for `d`, in widths of the band.
pub fn detail_moved(d: &SpectrumDetail, band: Band) -> f64 {
    if d.at.center > 0.0 && band.rate > 0.0 { (d.at.center - band.center) / band.rate } else { 0.0 }
}

/// What the trace is drawn from: the spectrum of the whole band, or the
/// finer one of a part of it (`Snapshot::detail`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trace<'a> {
    pub db: &'a [f32],
    /// The part of the band that `db` covers (fractions; 0..1 = all).
    pub span: (f64, f64),
    /// Size of the FFT (bins over the whole band).
    pub fft: usize,
    /// The radio's centre when it was made, and the part of the band of then.
    pub own: (Hz, (f64, f64)),
}

impl<'a> Trace<'a> {
    /// The finer spectrum when it covers `view` (Hz) of `band`, else the
    /// spectrum of the whole band. A partially overlapping detail would
    /// leave the newly exposed edge blank until the next detail arrives.
    pub fn pick(spectrum: &'a [f32], detail: Option<&'a SpectrumDetail>, band: Band, view: Band) -> Trace<'a> {
        let part = |f: Hz| if band.rate > 0.0 { (f - band.lo()) / band.rate } else { 0.0 };
        let v = in_band((part(view.lo()), part(view.hi())));
        if let Some(d) = detail.filter(|d| !d.spectrum.is_empty()) {
            let span = detail_span(d, band);
            if covers(span, v) {
                return Trace { db: &d.spectrum, span, fft: d.fft_size, own: (d.at.center, d.span) };
            }
        }
        let all = (0.0, 1.0);
        Trace { db: spectrum, span: all, fft: spectrum.len(), own: (band.center, all) }
    }

    /// The band that `db` covers.
    pub fn band(&self, band: Band) -> Band {
        let (lo, hi) = (band.lo() + self.span.0 * band.rate, band.lo() + self.span.1 * band.rate);
        Band { center: (lo + hi) / 2.0, rate: hi - lo }
    }
}

/// Peak hold: keep the larger value of each bin. Resets when the size changes.
pub fn update_peak(peak: &mut Vec<f32>, spec: &[f32]) {
    if peak.len() != spec.len() {
        peak.clear();
        peak.extend_from_slice(spec);
        return;
    }
    for (p, &s) in peak.iter_mut().zip(spec) {
        if s.is_finite() && (s > *p || !p.is_finite()) {
            *p = s;
        }
    }
}

/// True when the engine makes a finer spectrum than `bins` over `band` for `view`.
pub fn detail_wanted(bins: usize, band: Band, view: Band) -> bool {
    let lo = if band.rate > 0.0 { (view.lo() - band.lo()) / band.rate } else { 0.0 };
    rusty_air_sdr_engine::detail_size(bins, band.rate, (lo, lo + view.rate / band.rate)).is_some()
}

/// The highest level of each bin of the trace, and which bins they are.
#[derive(Default)]
pub struct PeakHold {
    pub db: Vec<f32>,
    fft: usize,
    rate: f64,
    /// The number of the first bin, from 0 Hz.
    first: i64,
}

impl PeakHold {
    /// The trace of this frame. The peaks that are still in it stay at their frequencies, the others start from the
    /// trace. `new`: it is another spectrum than at the last call.
    pub fn follow(&mut self, t: &Trace<'_>, band: Band, new: bool) {
        let n = t.fft as f64;
        let from = if band.rate > 0.0 { t.own.0 / band.rate - 0.5 } else { 0.0 };
        let first = (from * n).round() as i64 + (t.own.1.0 * n).round() as i64;
        let same = (self.fft, self.first, self.db.len()) == (t.fft, first, t.db.len());
        if self.rate != band.rate || self.db.is_empty() {
            self.db.clear();
        } else if !same {
            let mut next = vec![f32::NEG_INFINITY; t.db.len()];
            if self.fft == t.fft {
                let by = self.first - first;
                for (i, v) in self.db.iter().enumerate() {
                    if let Some(p) = usize::try_from(i as i64 + by).ok().and_then(|k| next.get_mut(k)) {
                        *p = *v;
                    }
                }
            } else {
                let old = |bin: i64| bin as f64 / self.fft.max(1) as f64 - first as f64 / n;
                let span = (old(self.first), old(self.first + self.db.len() as i64));
                remap(&self.db, span, (0.0, t.db.len() as f64 / n), noise_gain_db(self.fft, t.fft), &mut next);
            }
            self.db = next;
        }
        if new || !same || self.db.is_empty() {
            update_peak(&mut self.db, t.db);
        }
        (self.fft, self.rate, self.first) = (t.fft, band.rate, first);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trace_is_the_detail_when_it_covers_the_view() {
        let band = Band { center: 100e6, rate: 2e6 };
        let whole = vec![-90.0f32; 1024];
        let d = SpectrumDetail { spectrum: vec![-102.0; 4096], span: (0.5, 0.75), fft_size: 16384, rbw_hz: 244.7, seq: 1, ..Default::default() };
        let inside = Band { center: 100.2e6, rate: 2e5 };
        let t = Trace::pick(&whole, Some(&d), band, inside);
        assert_eq!((t.db.len(), t.span, t.fft), (4096, (0.5, 0.75), 16384));
        assert_eq!(t.band(band), Band { center: 100.25e6, rate: 5e5 });
        // a view that leaves the detail, no detail, an empty one: the whole band
        let out = Band { center: 99.9e6, rate: 4e5 };
        for t in [Trace::pick(&whole, Some(&d), band, out), Trace::pick(&whole, None, band, inside), Trace::pick(&whole, Some(&SpectrumDetail::default()), band, inside)] {
            assert_eq!((t.db.len(), t.span, t.fft), (1024, (0.0, 1.0), 1024));
            assert_eq!(t.band(band), band);
        }
    }

    #[test]
    fn a_detail_from_before_a_retune_is_drawn_at_its_frequencies() {
        let band = Band { center: 100e6, rate: 2e6 };
        let whole = vec![-90.0f32; 1024];
        let at = rusty_air_sdr_engine::SpectrumAt { center: 99.9e6, dc_shift: 0.0 };
        let d = SpectrumDetail { spectrum: vec![-102.0; 4096], span: (0.75, 1.0), fft_size: 16384, at, ..Default::default() };
        // 100.4..100.9 MHz; the view is at the edge of the band, a little outside it, or mostly beside the detail
        let pick = |lo: f64, hi: f64| Trace::pick(&whole, Some(&d), band, Band { center: (lo + hi) / 2.0, rate: hi - lo });
        let t = pick(100.5e6, 100.7e6);
        assert_eq!(t.fft, 16384);
        assert!((t.band(band).lo() - 100.4e6).abs() < 1.0 && (t.band(band).hi() - 100.9e6).abs() < 1.0);
        // Even a 60% overlap leaves a 100 kHz hole if we use the stale detail.
        for t in [pick(100.75e6, 101e6), pick(100.78e6, 101.03e6)] {
            assert_eq!(t.band(band), band);
        }
        assert_eq!(pick(100.30e6, 100.55e6).band(band), band);
        assert_eq!(pick(100.85e6, 101e6).fft, 1024);
        // a new one must cover the part of the view that is in the band
        let d = SpectrumDetail { at: rusty_air_sdr_engine::SpectrumAt { center: 100e6, dc_shift: 0.0 }, ..d };
        let over = Band { center: 101e6, rate: 2.5e5 };
        assert_eq!(Trace::pick(&whole, Some(&d), band, over).fft, 16384);
        let past = Band { center: 100.5e6, rate: 2.5e5 };
        assert_eq!(Trace::pick(&whole, Some(&d), band, past).fft, 1024);
    }

    fn trace(db: &[f32], center: f64, span: (f64, f64), fft: usize) -> Trace<'_> {
        Trace { db, span, fft, own: (center, span) }
    }

    #[test]
    fn peak_hold_follows_the_trace() {
        let band = Band { center: 100e6, rate: 8e3 };
        let mut p = PeakHold::default();
        // the whole band, 8 bins, a peak in bin 5; then a detail of 0.5..1 with 8 bins (FFT 16)
        let mut whole = [-90.0f32; 8];
        whole[5] = -20.0;
        p.follow(&trace(&whole, 100e6, (0.0, 1.0), 8), band, true);
        let db = [-93.0f32; 8];
        p.follow(&trace(&db, 100e6, (0.5, 1.0), 16), band, false);
        // bin 5 of 8 is bins 2 and 3 of the detail, 3 dB down; the trace is never above its peak
        assert!((p.db[2] + 23.01).abs() < 0.01 && (p.db[3] + 23.01).abs() < 0.01, "{:?}", p.db);
        assert!(p.db.iter().zip(&db).all(|(p, v)| p >= v));
        // back to the whole band: the part that the detail had keeps its peak
        whole[5] = -90.0;
        p.follow(&trace(&whole, 100e6, (0.0, 1.0), 8), band, true);
        assert!((p.db[5] + 20.0).abs() < 0.01 && p.db[0] == -90.0, "{:?}", p.db);
        // another rate: other bins
        p.follow(&trace(&whole, 100e6, (0.0, 1.0), 8), Band { rate: 9e3, ..band }, true);
        assert_eq!(p.db, whole);
    }

    #[test]
    fn peaks_stay_at_their_frequencies_over_many_retunes() {
        // 1000 bins of 1 kHz; a carrier that was there once at 100.1 MHz
        let mut db = vec![-90.0f32; 1000];
        db[600] = -20.0;
        let mut p = PeakHold::default();
        p.follow(&trace(&db, 100e6, (0.0, 1.0), 1000), Band { center: 100e6, rate: 1e6 }, true);
        db[600] = -90.0;
        let mut center = 100e6;
        for k in 0..200 {
            center = 100e6 + 730.0 * f64::from(k);
            p.follow(&trace(&db, center, (0.0, 1.0), 1000), Band { center, rate: 1e6 }, true);
        }
        let high: Vec<usize> = (0..1000).filter(|&i| p.db[i] > -50.0).collect();
        assert_eq!(high.len(), 1, "one bin, as it was: {high:?}");
        let f = center - 0.5e6 + (high[0] as f64 + 0.5) * 1e3;
        assert!((f - 100.1005e6).abs() <= 1e3, "{f}");
        // out of the band it goes
        p.follow(&trace(&db, 103e6, (0.0, 1.0), 1000), Band { center: 103e6, rate: 1e6 }, true);
        assert_eq!(p.db, db);
    }

    #[test]
    fn peak_hold() {
        let mut p = Vec::new();
        update_peak(&mut p, &[1.0, 2.0]);
        update_peak(&mut p, &[3.0, f32::NAN]);
        assert_eq!(p, vec![3.0, 2.0]);
        update_peak(&mut p, &[0.0]);
        assert_eq!(p, vec![0.0]);
    }
}
