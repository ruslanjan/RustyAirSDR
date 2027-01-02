// SPDX-License-Identifier: GPL-3.0-or-later
//! Signals too faint to see: long integration and a statistical test.
//!
//! A spectrum frame shows a signal when it stands a few dB over the noise
//! of a bin. Averaging many blocks does not raise the signal, but it makes
//! the noise of a bin steadier: after `K` blocks a bin's power wanders only
//! about `1 / sqrt(K)` of the noise, so a steady excess of a few hundredths
//! of the noise (-15 dB and below) is real once it stays over the wander.
//! Summing the excess over the bins a signal covers gains again (its excess
//! adds up, the wander only as the square root of the width).
//!
//! [`FaintDetector`] keeps a long exponential average of the linear power
//! of the spectrum frames (every block of the input counted), learns the
//! noise floor across frequency (a running median, so the slope and ripple
//! of the radio's filters are the floor too), and tests the excess over the
//! floor at widths of 1, 2, 4 ... bins. The spread of each width's sums is
//! measured from the data itself (median absolute deviation over the span),
//! so neither the window's bin correlation nor the block count has to be
//! modelled: a sum `threshold` spreads over the others is a signal (CFAR).

/// One signal found by [`FaintDetector::detect`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Faint {
    /// First bin of the signal (DC at `size / 2`, like the spectrum).
    pub lo: usize,
    /// One past its last bin.
    pub hi: usize,
    /// Its power over the noise power in its own width, in dB (-15 dB: a
    /// thirtieth of the noise in the same bins).
    pub snr_db: f32,
    /// How far its sum stands over the noise's spread (the test statistic).
    pub sigma: f32,
    /// A narrow line on an even comb of four or more: a harmonic of the
    /// radio's own clocks or of its USB transfers, not a station.
    pub spur: bool,
}

impl Faint {
    /// Width in bins.
    pub fn bins(&self) -> usize {
        self.hi - self.lo
    }
    /// True when a single frame would not show it: under 3 dB over the
    /// noise in its width (a bin of the frame wanders about as much).
    pub fn is_faint(&self) -> bool {
        self.snr_db < 3.0
    }
}

/// Settings of [`FaintDetector::detect`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaintParams {
    /// Spreads over the noise a sum must stand to count.
    pub threshold: f32,
    /// Share of the span left out at each edge (the radio's roll-off).
    pub edge: f32,
    /// Bins left out on each side of the DC spike; 0 keeps it.
    pub dc_bins: usize,
    /// The bin of the radio's DC spike (None: the middle).
    pub dc_bin: Option<usize>,
    /// Only these bins hold the band (tune beside: the rest is folded
    /// over); None: all of them.
    pub keep: Option<(usize, usize)>,
    /// The widest signal tested, as a share of the span.
    pub max_width: f32,
}

impl Default for FaintParams {
    fn default() -> Self {
        FaintParams {
            threshold: 7.0,
            edge: 0.05,
            dc_bins: 2,
            dc_bin: None,
            keep: None,
            max_width: 1.0 / 32.0,
        }
    }
}

/// Long average of the spectrum and the faint signals in it.
#[derive(Clone, Debug)]
pub struct FaintDetector {
    sum: Vec<f64>,
    /// Weight of the average (blocks, decayed) and of its squares: the
    /// average holds `w1^2 / w2` blocks' worth of independent noise.
    w1: f64,
    w2: f64,
    memory_blocks: f64,
}

impl FaintDetector {
    /// Detector for frames of `size` bins that forgets with a time constant
    /// of `memory_blocks` blocks.
    pub fn new(size: usize, memory_blocks: f64) -> Self {
        FaintDetector {
            sum: vec![0.0; size],
            w1: 0.0,
            w2: 0.0,
            memory_blocks: sane_memory(memory_blocks),
        }
    }

    /// Bins of a frame.
    pub fn size(&self) -> usize {
        self.sum.len()
    }

    /// Time constant in blocks (a block: `size` samples).
    pub fn set_memory(&mut self, blocks: f64) {
        self.memory_blocks = sane_memory(blocks);
    }

    /// Blocks of independent noise the average holds now.
    pub fn blocks(&self) -> f64 {
        if self.w2 > 0.0 {
            self.w1 * self.w1 / self.w2
        } else {
            0.0
        }
    }

    /// Add a frame: the mean linear power of `blocks` blocks per bin. A
    /// frame of another size starts the average again.
    pub fn add(&mut self, power: &[f32], blocks: usize) {
        if power.len() != self.sum.len() {
            *self = FaintDetector::new(power.len(), self.memory_blocks);
        }
        if blocks == 0 || power.is_empty() {
            return;
        }
        let b = blocks as f64;
        let g = (-b / self.memory_blocks).exp();
        for (s, &p) in self.sum.iter_mut().zip(power) {
            let p = if p.is_finite() && p >= 0.0 { f64::from(p) } else { 0.0 };
            *s = g * *s + b * p;
        }
        self.w1 = g * self.w1 + b;
        self.w2 = g * g * self.w2 + b;
    }

    /// Forget everything (a retune, a new rate or gain).
    pub fn reset(&mut self) {
        self.sum.iter_mut().for_each(|s| *s = 0.0);
        self.w1 = 0.0;
        self.w2 = 0.0;
    }

    /// The long average in linear power (empty before the first frame).
    pub fn average(&self) -> Vec<f64> {
        if self.w1 <= 0.0 {
            return Vec::new();
        }
        self.sum.iter().map(|s| s / self.w1).collect()
    }

    /// The signals that stand out of the long average, strongest first.
    pub fn detect(&self, p: &FaintParams) -> Vec<Faint> {
        if self.blocks() < 4.0 {
            return Vec::new();
        }
        detect(&self.average(), p)
    }
}

fn sane_memory(blocks: f64) -> f64 {
    if blocks.is_finite() {
        blocks.max(1.0)
    } else {
        1000.0
    }
}

/// The signals in an averaged spectrum (linear power, DC at the middle).
pub fn detect(avg: &[f64], p: &FaintParams) -> Vec<Faint> {
    let n = avg.len();
    if n < 64 {
        return Vec::new();
    }
    let edge = ((n as f32 * p.edge.clamp(0.0, 0.4)) as usize).max(1);
    let (mut lo, mut hi) = (edge, n - edge);
    if let Some((a, b)) = p.keep {
        (lo, hi) = (lo.max(a), hi.min(b));
    }
    if hi < lo + 64 {
        return Vec::new();
    }
    let mut valid = vec![false; n];
    valid[lo..hi].iter_mut().for_each(|v| *v = true);
    if p.dc_bins > 0 {
        let c = p.dc_bin.unwrap_or(n / 2).min(n - 1);
        for v in &mut valid[c.saturating_sub(p.dc_bins)..(c + p.dc_bins + 1).min(n)] {
            *v = false;
        }
    }
    let max_w = ((n as f32 * p.max_width.clamp(0.0, 0.5)) as usize).max(1);
    // the floor follows anything at least four times wider than the widest
    // signal tested: the radio's slope and ripple
    let floor = running_median(avg, &valid, (4 * max_w).max(32));
    // excess over the floor in units of the floor
    let x: Vec<f64> = (0..n)
        .map(|i| {
            if valid[i] && floor[i] > 0.0 {
                avg[i] / floor[i] - 1.0
            } else {
                0.0
            }
        })
        .collect();
    let mut sx = vec![0.0f64; n + 1];
    let mut sbad = vec![0usize; n + 1];
    for i in 0..n {
        sx[i + 1] = sx[i] + x[i];
        sbad[i + 1] = sbad[i] + usize::from(!valid[i]);
    }
    let thr = f64::from(p.threshold.max(1.0));
    let mut cands: Vec<(f64, usize, usize, f64)> = Vec::new(); // (z, lo, hi, mean)
    let mut w = 1;
    while w <= max_w {
        let step = (w / 4).max(1);
        let sums: Vec<(usize, f64)> = (lo..hi.saturating_sub(w) + 1)
            .step_by(step)
            .filter(|&i| sbad[i + w] == sbad[i])
            .map(|i| (i, sx[i + w] - sx[i]))
            .collect();
        if sums.len() >= 16 {
            let mut v: Vec<f64> = sums.iter().map(|s| s.1).collect();
            let med = median(&mut v);
            let mut dev: Vec<f64> = v.iter().map(|s| (s - med).abs()).collect();
            let sd = 1.4826 * median(&mut dev);
            if sd > 0.0 {
                for &(i, s) in &sums {
                    let z = (s - med) / sd;
                    if z >= thr {
                        cands.push((z, i, i + w, (s - med) / w as f64));
                    }
                }
            }
        }
        w *= 2;
    }
    // strongest first; a box overlapping a stronger one is the same signal
    cands.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<Faint> = Vec::new();
    for (z, a, b, mean) in cands {
        if out.iter().any(|f| a < f.hi && f.lo < b) {
            continue;
        }
        out.push(Faint {
            lo: a,
            hi: b,
            snr_db: (10.0 * mean.max(1e-12).log10()) as f32,
            sigma: z as f32,
            spur: false,
        });
    }
    // widen each to the bins around it that still stand over the floor
    // (a box of a power of two rarely fits a signal), up to its neighbours
    let mut order: Vec<usize> = (0..out.len()).collect();
    order.sort_by_key(|&k| out[k].lo);
    for (j, &k) in order.iter().enumerate() {
        let left = if j > 0 { out[order[j - 1]].hi } else { lo };
        let right = if j + 1 < order.len() { out[order[j + 1]].lo } else { hi };
        let f = &mut out[k];
        let per_bin = 10f64.powf(f64::from(f.snr_db) / 10.0) * 0.5;
        while f.lo > left && valid[f.lo - 1] && x[f.lo - 1] > per_bin {
            f.lo -= 1;
        }
        while f.hi < right && valid[f.hi] && x[f.hi] > per_bin {
            f.hi += 1;
        }
        let mean = (sx[f.hi] - sx[f.lo]) / f.bins() as f64;
        f.snr_db = (10.0 * mean.max(1e-12).log10()) as f32;
    }
    // boxes that touch are one signal (a strong one is found in pieces)
    out.sort_by_key(|f| f.lo);
    let mut merged: Vec<Faint> = Vec::with_capacity(out.len());
    for f in out {
        match merged.last_mut() {
            Some(m) if f.lo <= m.hi + 1 => {
                m.hi = m.hi.max(f.hi);
                m.sigma = m.sigma.max(f.sigma);
            }
            _ => merged.push(f),
        }
    }
    for m in &mut merged {
        let mean = (sx[m.hi] - sx[m.lo]) / m.bins() as f64;
        m.snr_db = (10.0 * mean.max(1e-12).log10()) as f32;
    }
    mark_spurs(&mut merged, n);
    merged.sort_by(|a, b| b.sigma.total_cmp(&a.sigma));
    merged
}

/// Narrowest lines (bins) that can be a spur, and the fewest on a comb.
const SPUR_MAX_BINS: usize = 4;
const SPUR_MIN_TEETH: usize = 4;

/// Mark the narrow lines that sit on an even comb: four or more at
/// `base + k * step` (within a bin), with at most one tooth missing between
/// two found ones. Radios make such combs from their clocks; stations do
/// not line up like that.
fn mark_spurs(finds: &mut [Faint], n: usize) {
    // detect has merged touching boxes. Centres are therefore at least
    // three bins apart, so each integer bin can identify at most one line.
    let narrow: Vec<_> = finds.iter().enumerate()
        .filter(|(_, f)| f.bins() <= SPUR_MAX_BINS)
        .map(|(i, f)| (i, (f.lo + f.hi) as f64 / 2.0))
        .collect();
    if narrow.len() < SPUR_MIN_TEETH {
        return;
    }
    let mut bins = vec![usize::MAX; n];
    for (i, &(_, c)) in narrow.iter().enumerate() {
        bins[c as usize] = i;
    }
    let mut remaining = narrow.len();
    let mut on = Vec::with_capacity(remaining);
    for (a, &(_, base)) in narrow.iter().enumerate() {
        for &(_, end) in &narrow[a + 1..] {
            let distance = end - base;
            if distance > n as f64 / 3.0 {
                break;
            }
            for step in [distance, distance * 0.5] {
                if step < 8.0 {
                    continue;
                }
                on.clear();
                // Sparse peaks can be cheaper to scan than the empty teeth.
                if n as f64 / step > narrow.len() as f64 {
                    for &(index, centre) in &narrow {
                        let k = (centre - base) / step;
                        if (k - k.round()).abs() * step <= 1.0 {
                            on.push(index);
                        }
                    }
                } else {
                    // Visit the possible teeth, including just outside the
                    // first and last bins. Centres and pitches are multiples
                    // of a quarter bin. Keep the original floating point test
                    // for a line lying exactly one bin away.
                    let mut tooth = base - ((base + 1.0) / step).floor() * step;
                    while tooth <= n as f64 + 1.0 {
                        let bin = tooth as usize;
                        for &i in &bins[bin.saturating_sub(1)..(bin + 2).min(n)] {
                            if i != usize::MAX {
                                let (index, centre) = narrow[i];
                                let k = (centre - base) / step;
                                if (k - k.round()).abs() * step <= 1.0 {
                                    on.push(index);
                                }
                            }
                        }
                        tooth += step;
                    }
                }
                if on.len() >= SPUR_MIN_TEETH {
                    for &index in &on {
                        if !finds[index].spur {
                            finds[index].spur = true;
                            remaining -= 1;
                        }
                    }
                    if remaining == 0 {
                        return;
                    }
                }
            }
        }
    }
}

/// Median of the valid values in a window of `win` bins around each bin
/// (worked out every `win / 8` bins and joined by straight lines).
fn running_median(v: &[f64], valid: &[bool], win: usize) -> Vec<f64> {
    let n = v.len();
    let half = win / 2;
    let stride = (win / 8).max(1);
    let mut knots: Vec<(usize, f64)> = Vec::new();
    let mut buf = Vec::with_capacity(win + 1);
    let mut c = 0;
    while c < n {
        buf.clear();
        let (a, b) = (c.saturating_sub(half), (c + half + 1).min(n));
        buf.extend((a..b).filter(|&i| valid[i]).map(|i| v[i]));
        if buf.len() >= 8 {
            knots.push((c, median(&mut buf)));
        }
        c += stride;
    }
    if knots.is_empty() {
        return vec![0.0; n];
    }
    let mut out = vec![0.0; n];
    let mut k = 0;
    for (i, o) in out.iter_mut().enumerate() {
        while k + 1 < knots.len() && knots[k + 1].0 <= i {
            k += 1;
        }
        let (x0, y0) = knots[k];
        *o = if i <= x0 || k + 1 == knots.len() {
            y0
        } else {
            let (x1, y1) = knots[k + 1];
            y0 + (y1 - y0) * (i - x0) as f64 / (x1 - x0) as f64
        };
    }
    out
}

fn median(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let m = v.len() / 2;
    let (_, x, _) = v.select_nth_unstable_by(m, |a, b| a.total_cmp(b));
    *x
}

#[cfg(test)]
mod comb_tests;
#[cfg(test)]
mod tests;
