// SPDX-License-Identifier: GPL-3.0-or-later
//! Signals too faint to see on the spectrum, for the marks on the plot.
//!
//! Every spectrum frame (the mean of every block of the input) goes into a
//! [`FaintDetector`] that forgets in [`FAINT_SECONDS`]; once a second the
//! signals that stand out of that long average are listed in
//! [`Snapshot::faint`](crate::Snapshot::faint). A retune, a new rate or FFT
//! size starts it again (the spectrum's epoch moves).

use rusty_air_sdr_dsp::faint::{FaintDetector, FaintParams};
use rusty_air_sdr_dsp::spectrum::Spectrum;
use std::sync::Arc;

/// Time constant of the long average, seconds: a signal 15-20 dB under the
/// noise of its width stands out after about this long.
pub const FAINT_SECONDS: f64 = 10.0;
/// Seconds between two searches of the average.
const SEARCH_EVERY: f64 = 1.0;
/// Seconds of average before the first search (a few blocks say nothing).
const FIRST_SEARCH: f64 = 1.0;
/// Bound the per-second detector independently of the display. Checking
/// pairs of possible comb teeth against every other narrow peak gets
/// expensive on a busy high-resolution spectrum.
const SEARCH_BINS: usize = 8192;

/// A signal that the long average shows.
#[derive(Debug, Clone, PartialEq)]
pub struct FaintSignal {
    /// Its edges, Hz from the centre of the spectrum.
    pub lo_hz: f64,
    pub hi_hz: f64,
    /// Its power over the noise in its own width, dB.
    pub snr_db: f32,
    /// How sure: spreads of the noise over which it stands (7 at least).
    pub sigma: f32,
    /// A single frame would not show it (under 3 dB over the noise).
    pub faint: bool,
    /// A narrow line on an even comb: made by the radio, not received.
    pub spur: bool,
}

/// The signals of the long average.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FaintFinds {
    /// Strongest first.
    pub signals: Vec<FaintSignal>,
    /// Seconds of input the average holds (it forgets in [`FAINT_SECONDS`]).
    pub seconds: f64,
}

/// The detector and its latest finds, in the worker.
#[derive(Debug)]
pub(crate) struct FaintWatch {
    det: FaintDetector,
    grouped: Vec<f32>,
    /// Epoch, rate and size of the spectrum the average was made of.
    of: (u64, u64, usize),
    /// Seconds of input in the average and at the last search.
    seconds: f64,
    searched: f64,
    out: Option<Arc<FaintFinds>>,
}

impl Default for FaintWatch {
    fn default() -> Self {
        FaintWatch {
            det: FaintDetector::new(0, 1.0),
            grouped: Vec::new(),
            of: (u64::MAX, 0, 0),
            seconds: 0.0,
            searched: 0.0,
            out: None,
        }
    }
}

impl FaintWatch {
    /// Take the newest frame of `spec`. `shift`: tune beside, the radio is
    /// this far below the centre (its DC spike is there, and a band as wide
    /// at one edge is folded over).
    pub(crate) fn frame(&mut self, spec: &Spectrum, shift: f64) {
        let rate = spec.sample_rate();
        let n = spec.size().min(SEARCH_BINS);
        let of = (spec.epoch(), rate.to_bits(), spec.size());
        if of != self.of {
            self.of = of;
            // A frame can contain multiple blocks or one overlapping FFT.
            let blocks_per_second = spec.blocks_per_frame() as f64 * f64::from(spec.fps());
            self.det = FaintDetector::new(n, FAINT_SECONDS * blocks_per_second);
            self.seconds = 0.0;
            self.searched = 0.0;
            self.out = None;
        }
        let (power, blocks) = spec.frame_power();
        if power.len() > n {
            // The input sizes are powers of two. Average adjacent bins in
            // linear power so a narrow carrier retains its share of the power.
            let width = power.len() / n;
            self.grouped.clear();
            self.grouped.extend(power.chunks_exact(width).map(|bins| {
                bins.iter().sum::<f32>() / width as f32
            }));
            self.det.add(&self.grouped, blocks);
        } else {
            self.det.add(power, blocks);
        }
        // the frame period, not the blocks: at a high rate not every block
        // is transformed
        self.seconds += 1.0 / f64::from(spec.fps().max(0.1));
        if self.seconds < FIRST_SEARCH || self.seconds - self.searched < SEARCH_EVERY {
            return;
        }
        self.searched = self.seconds;
        let bin = rate / n as f64;
        let (lo, hi) = crate::valid_span(rate, shift);
        let to_bin = |hz: f64| ((hz / bin) + (n / 2) as f64).round().clamp(0.0, n as f64) as usize;
        let p = FaintParams {
            dc_bin: Some(to_bin(-shift).min(n.saturating_sub(1))),
            keep: Some((to_bin(lo), to_bin(hi))),
            ..FaintParams::default()
        };
        let hz = |b: usize| (b as f64 - (n / 2) as f64) * bin;
        let signals = self
            .det
            .detect(&p)
            .into_iter()
            .map(|f| FaintSignal {
                lo_hz: hz(f.lo),
                hi_hz: hz(f.hi),
                snr_db: f.snr_db,
                sigma: f.sigma,
                faint: f.is_faint(),
                spur: f.spur,
            })
            .collect();
        self.out = Some(Arc::new(FaintFinds {
            signals,
            seconds: self.seconds.min(2.0 * FAINT_SECONDS),
        }));
    }

    /// The latest finds (None before the first search after a retune).
    pub(crate) fn out(&self) -> Option<Arc<FaintFinds>> {
        self.out.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_air_sdr_core::Complex32;
    use std::f64::consts::TAU;

    #[test]
    fn a_large_display_fft_keeps_the_detector_bounded_and_at_the_right_frequency() {
        let mut spec = Spectrum::new(65536, 912e3, 30.0);
        let mut w = FaintWatch::default();
        let buf: Vec<_> = (0..65536).map(|i| {
            let angle = TAU * i as f64 / 8.0;
            Complex32::new(angle.cos() as f32, angle.sin() as f32)
        }).collect();
        spec.push(&buf);
        spec.push(&buf[..30_400]);
        assert_eq!(spec.take().unwrap().len(), 65536);
        w.frame(&spec, 0.0);
        assert_eq!(w.det.size(), SEARCH_BINS);
        let avg = w.det.average();
        let (peak, _) = avg.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap();
        assert_eq!(peak, SEARCH_BINS / 2 + SEARCH_BINS / 8);
    }

    #[test]
    fn finds_a_weak_tone_and_starts_again_on_reset() {
        let fs = 1.024e6;
        let mut spec = Spectrum::new(2048, fs, 25.0);
        let mut w = FaintWatch::default();
        let mut seed = 5u64;
        let mut ph = 0.0f64;
        // a tone 6 dB under the noise of its bin
        let bin_noise = rusty_air_sdr_dsp::spectrum::WINDOW_ENBW_BINS / 2048.0;
        let amp = (bin_noise / 4.0).sqrt();
        let mut buf = vec![Complex32::default(); 10_240];
        for _ in 0..300 {
            for v in &mut buf {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let u = ((seed >> 11) as f64 + 0.5) / (1u64 << 53) as f64;
                let a = TAU * (seed & 0xffff) as f64 / 65536.0;
                let r = (-u.ln()).sqrt();
                ph = (ph + TAU * 100e3 / fs) % TAU;
                *v = Complex32::new((r * a.cos() + amp * ph.cos()) as f32, (r * a.sin() + amp * ph.sin()) as f32);
            }
            spec.push(&buf);
            if spec.take().is_some() {
                w.frame(&spec, 0.0);
            }
        }
        let out = w.out().expect("finds");
        assert!(out.seconds > 2.5, "{}", out.seconds);
        let hit: Vec<_> = out.signals.iter().filter(|s| !s.spur).collect();
        assert_eq!(hit.len(), 1, "{:?}", out.signals);
        assert!(hit[0].lo_hz <= 100e3 && hit[0].hi_hz >= 100e3, "{:?}", hit[0]);
        assert!(hit[0].faint);
        spec.reset();
        spec.push(&buf);
        spec.take();
        w.frame(&spec, 0.0);
        assert!(w.out().is_none());
    }
}
