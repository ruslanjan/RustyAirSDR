// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The tones of a narrow signal: CW, RTTY and the MFSK modes of HF (FT8,
//! FT4, JT65, Olivia, Contestia, MFSK16, DominoEX, THOR ...).
//!
//! These send one tone at a time, held for a symbol. The spectrum of the
//! whole capture, the FM discriminator and the lines of `x^n` that name the
//! wider digital modes say little about them: FT8 read "THOR", CW read
//! "Q65" or "AM stereo". What tells them apart is the tone grid: how many
//! tones, how far apart, how long each is held.
//!
//! [`tone_grid`] looks at the signal in frames of one symbol, for symbol
//! lengths from a few ms to half a second. In a frame as long as the
//! symbol, nearly all of the energy is in one bin as wide as the tone
//! spacing; in a longer frame it is spread over the tones of two symbols.
//! The longest frame that still holds the energy in one bin is the symbol;
//! the peaks of those frames lie on the tone grid, and the places used on
//! it are the tones. One place held with pauses between is a keyed carrier
//! (CW); two places far apart are FSK (RTTY); three or more one symbol
//! rate apart are MFSK.

use super::*;

/// What [`tone_grid`] found.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ToneGrid {
    /// Tones used (1: a single carrier).
    pub tones: usize,
    /// Spacing of the tones, Hz (0 for one tone).
    pub spacing_hz: f64,
    /// Symbols per second (the frame that holds one tone).
    pub baud: f64,
    /// Share of a frame's energy in its strongest tone (0 ..= 1).
    pub concentration: f64,
    /// How well the peaks sit on the grid (0 ..= 1).
    pub coherence: f64,
    /// From the lowest to the highest tone used, plus one tone, Hz.
    pub width_hz: f64,
}

impl ToneGrid {
    fn baud_or(&self, v: f64) -> f64 {
        if self.baud > 0.0 { self.baud } else { v }
    }
}

/// From this symbol rate a PSK or MSK signal is not looked at for tones
/// (Inmarsat-C at 1200 Bd read as 2FSK), Bd.
pub(super) const FAST_PSK: f64 = 300.0;
/// The same on HF (MSK144 at 2 kBd read as 2FSK), Bd.
pub(super) const FAST_PSK_HF: f64 = 1000.0;
/// The widest signal looked at, Hz.
pub(super) const TONE_MAX_WIDTH: f64 = 4000.0;
/// The share of the energy in one tone from which the frame holds one tone.
const HOLD: f64 = 0.6;

/// The tone grid of the signal in `w.y` (centred, `sig_w` wide), or None
/// when it is not one tone at a time.
pub(super) fn tone_grid(w: &Work, sig_w: f64, capture_sec: f64) -> Option<ToneGrid> {
    if !(sig_w > 0.0 && sig_w <= TONE_MAX_WIDTH) || capture_sec < 0.5 {
        return None;
    }
    let fs = w.fsd;
    let half = 0.5 * sig_w;
    // frames of 1 / rate for rates of 1.4 .. 400 Bd, at least 6 in the
    // capture and of at least 8 samples
    let lo = (6.0 / capture_sec).max(1.4);
    let hi = (fs / 8.0).min(400.0).min(2.0 * sig_w);
    if hi <= lo * 1.2 {
        return None;
    }
    let steps = 32;
    let mut sets: Vec<(f64, f64, Vec<f64>)> = Vec::new();
    for s in 0..=steps {
        let d = lo * (hi / lo).powf(s as f64 / steps as f64);
        if let Some((c, peaks)) = frames(w, fs, d, half) {
            sets.push((d, c, peaks));
        }
    }
    // MFSK: the widest spacing whose grid the peaks sit on, with three or
    // more places used (a grid of half or a third of the spacing fits too:
    // the widest is the one)
    let mut mfsk: Option<ToneGrid> = None;
    // the widest with three or more: a narrow pair on a coarse grid is the
    // two halves of a GFSK signal (FT8 read "2 tones 27 Hz apart")
    let mut three: Option<ToneGrid> = None;
    for (d, c, peaks) in &sets {
        let mut sp = 0.8 * d;
        while sp <= 1.25 * d {
            if sp <= 0.5 * sig_w
                && let Some(g) = on_grid(peaks, sp)
                && g.tones >= 2
                && mfsk.is_none_or(|m| sp > m.baud_or(m.spacing_hz) * 1.02)
            {
                mfsk = Some(ToneGrid {
                    concentration: *c,
                    // the grid it was found on (for a pair: not its shift)
                    baud: if g.tones == 2 { sp } else { g.baud },
                    ..g
                });
            }
            if sp <= 0.5 * sig_w
                && let Some(g) = on_grid(peaks, sp)
                && g.tones >= 3
                && three.is_none_or(|m| sp > m.baud * 1.02)
            {
                three = Some(ToneGrid {
                    concentration: *c,
                    ..g
                });
            }
            sp *= 1.004;
        }
    }
    if let Some(m) = mfsk {
        if m.tones >= 3 {
            return Some(m);
        }
        if m.spacing_hz >= 60.0 {
            return Some(ToneGrid { baud: 0.0, ..m });
        }
        if three.is_some() {
            return three;
        }
    }
    // one or two tones: the peaks of frames of about 20 ms
    let (_, c, peaks) = sets
        .iter()
        .min_by(|a, b| (a.0 / 50.0).ln().abs().total_cmp(&(b.0 / 50.0).ln().abs()))?;
    let v: Vec<f64> = peaks.clone();
    let (cen, cnt, _) = kmeans(&v, 2)?;
    let sep = cen[1] - cen[0];
    let tight = |j: usize| {
        let m: Vec<f64> = v
            .iter()
            .filter(|&&p| (p - cen[j]).abs() < 0.5 * sep)
            .map(|p| (p - cen[j]).abs())
            .collect();
        median(&m)
    };
    let n = v.len() as f64;
    if sep >= 60.0
        && cnt[0] as f64 >= 0.15 * n
        && cnt[1] as f64 >= 0.15 * n
        && tight(0) < 0.1 * sep
        && tight(1) < 0.1 * sep
    {
        return Some(ToneGrid {
            tones: 2,
            spacing_hz: sep,
            baud: 0.0,
            concentration: *c,
            coherence: 1.0,
            width_hz: sep,
        });
    }
    // one tone: nearly every peak within a few Hz of the middle one
    let mid = median(&v);
    let spread: Vec<f64> = v.iter().map(|p| (p - mid).abs()).collect();
    let near = spread
        .iter()
        .filter(|&&d| d <= 8.0f64.max(0.02 * sig_w))
        .count();
    (near as f64 >= 0.85 * n).then_some(ToneGrid {
        tones: 1,
        spacing_hz: 0.0,
        baud: 0.0,
        concentration: *c,
        coherence: 1.0,
        width_hz: 2.0 * quantile(&spread, 0.9),
    })
}

/// The peaks on a grid of `sp` Hz: the places used (at least two frames and
/// 3 % of them, together nearly all of the peaks), when the peaks sit on it.
fn on_grid(peaks: &[f64], sp: f64) -> Option<ToneGrid> {
    let (mut sx, mut sy) = (0.0, 0.0);
    for &p in peaks {
        let a = 2.0 * PI * p / sp;
        sx += a.cos();
        sy += a.sin();
    }
    let n = peaks.len() as f64;
    let coherence = (sx * sx + sy * sy).sqrt() / n;
    if coherence < 0.55 {
        return None;
    }
    let phase = sy.atan2(sx) / (2.0 * PI) * sp;
    let mut count: std::collections::BTreeMap<i64, usize> = Default::default();
    for &p in peaks {
        *count.entry(((p - phase) / sp).round() as i64).or_default() += 1;
    }
    let need = 2usize.max((0.03 * n).ceil() as usize);
    let used: Vec<(i64, usize)> = count.into_iter().filter(|e| e.1 >= need).collect();
    let held: usize = used.iter().map(|e| e.1).sum();
    // GFSK (FT8, FT4) glides between tones: frames across a change peak
    // between two places
    if (held as f64) < 0.65 * n {
        return None;
    }
    let (first, last) = (used.first()?.0, used.last()?.0);
    // nearly all on two places: FSK, whose frames across a change of
    // tone peak between them (RTTY read "3 tones 92 Hz apart")
    let mut by: Vec<(usize, i64)> = used.iter().map(|e| (e.1, e.0)).collect();
    by.sort_unstable_by(|a, b| b.cmp(a));
    if by.len() >= 2 && (by[0].0 + by[1].0) as f64 >= 0.75 * n {
        // the shift from the mean of the peaks at each place (the grid
        // that holds them is coarse)
        let mean = |q: i64| {
            let v: Vec<f64> = peaks
                .iter()
                .copied()
                .filter(|&p| ((p - phase) / sp).round() as i64 == q)
                .collect();
            v.iter().sum::<f64>() / v.len().max(1) as f64
        };
        let d = (mean(by[0].1) - mean(by[1].1)).abs();
        return Some(ToneGrid {
            tones: 2,
            spacing_hz: d,
            baud: 0.0,
            concentration: 0.0,
            coherence,
            width_hz: d + sp,
        });
    }
    Some(ToneGrid {
        tones: (last - first + 1) as usize,
        spacing_hz: sp,
        baud: sp,
        concentration: 0.0,
        coherence,
        width_hz: (last - first + 1) as f64 * sp,
    })
}

/// The class of a narrow signal from its tone grid, where the grid is
/// clear: a keyed carrier, FSK with a shift wider than its rate, or MFSK.
/// The width of such a signal is the span of its tones: the skirts of a
/// hard-keyed CW signal or the clicks of FSK made it hundreds of Hz.
pub(super) fn hf_tones(f: &mut Features, g: &ToneGrid) {
    f.tones = g.tones;
    f.tone_hz = g.spacing_hz;
    f.tone_baud = g.baud;
    match g.tones {
        // two tones with pauses: two CW stations, or one with its clicks
        1 | 2
            if f.duty < 0.9
                && f.bursts >= 2
                && f.burst_ms >= 20.0
                && !matches!(f.module, Mod::Bpsk | Mod::Qpsk) =>
        {
            f.module = Mod::Carrier;
            f.keyed = true;
            f.sym_rate = 0.0;
            // the keying sidebands of a hard-keyed transmitter are not its width
            f.obw_hz = f.obw_hz.min(g.width_hz.max(10.0) + 60.0);
        }
        2 if f.duty >= 0.9 => {
            f.module = Mod::Fsk2;
            f.fsk_levels = 2;
            f.dev_hz = [-0.5 * g.spacing_hz, 0.5 * g.spacing_hz, 0.0, 0.0];
            if !(f.sym_rate > 0.0 && f.sym_rate < g.spacing_hz) {
                f.sym_rate = 0.0;
            }
        }
        // speech has a comb of harmonics too, but a frame holds several
        // a 4FSK that the discriminator found already (ARDOP) stays one
        4 if f.module == Mod::Fsk4 => {}
        n if n >= 3 && g.concentration >= 0.55 => {
            f.module = Mod::Mfsk;
            f.fsk_levels = 0;
            f.sym_rate = g.baud;
            f.obw_hz = f.obw_hz.min(g.width_hz + g.baud);
        }
        _ => {}
    }
}

/// The frames of one symbol at `rate` Bd: the mean share of the energy in
/// the strongest tone (net of the noise) over the frames with signal, and
/// the peak of each frame that holds one tone, Hz.
fn frames(w: &Work, fs: f64, rate: f64, half: f64) -> Option<(f64, Vec<f64>)> {
    let len = (fs / rate).round() as usize;
    if len < 8 || len * 4 > w.y.len() {
        return None;
    }
    let nfft = (2 * len).next_power_of_two();
    let bin = fs / nfft as f64;
    let hop = (len / 4).max(1);
    let count = (w.y.len() - len) / hop + 1;
    let step = count.div_ceil(400).max(1);
    let fft = FftPlanner::new().plan_fft_forward(nfft);
    let mut b = vec![Complex32::default(); nfft];
    // the bins of the band and of one tone (+-half a tone around the peak)
    let kb = ((half + rate) / bin).ceil() as i64;
    let kt = ((0.5 * rate) / bin).round().max(0.0) as i64;
    let noise_bin = w.noise * len as f64;
    let (mut sum, mut used) = (0.0, 0usize);
    let mut peaks = Vec::new();
    let at = |b: &[Complex32], k: i64| b[k.rem_euclid(nfft as i64) as usize].norm_sqr() as f64;
    for f in (0..count).step_by(step) {
        let o = f * hop;
        if o + len > w.y.len() || !w.core[o + len / 2] {
            continue;
        }
        b.iter_mut().for_each(|v| *v = Complex32::default());
        b[..len].copy_from_slice(&w.y[o..o + len]);
        fft.process(&mut b);
        let mut band = 0.0;
        let (mut pk, mut pv) = (0i64, 0.0);
        for k in -kb..=kb {
            let v = at(&b, k);
            band += v;
            if v > pv {
                pv = v;
                pk = k;
            }
        }
        let nb = (2 * kb + 1) as f64;
        // too little over the noise of the band: a pause
        if band < 2.0 * noise_bin * nb {
            continue;
        }
        let tone: f64 = (pk - kt..=pk + kt).map(|k| at(&b, k)).sum();
        let nt = (2 * kt + 1) as f64;
        let c = ((tone - noise_bin * nt) / (band - noise_bin * nb).max(1e-30)).clamp(0.0, 1.0);
        sum += c;
        used += 1;
        if c >= HOLD {
            // the peak between the bins (parabola on dB)
            let (a, m, z) = (at(&b, pk - 1), pv, at(&b, pk + 1));
            let (a, m, z) = (a.max(1e-30).ln(), m.max(1e-30).ln(), z.max(1e-30).ln());
            let den = a - 2.0 * m + z;
            let off = if den.abs() > 1e-12 {
                (0.5 * (a - z) / den).clamp(-0.5, 0.5)
            } else {
                0.0
            };
            peaks.push((pk as f64 + off) * bin);
        }
    }
    if used < 6 || peaks.len() < 4 {
        return None;
    }
    Some((sum / used as f64, peaks))
}

/// The other tone of an FSK pair whose first tone is `a`: a narrow region of
/// about the same strength 60 to 1100 Hz away that is on when `a` is off.
/// Two CW stations side by side are keyed each on its own: their levels do
/// not go against each other.
pub(super) fn fsk_partner(z: &[Complex32], fs: f64, a: &Region, regs: &[Region]) -> Option<Region> {
    let narrow = |r: &Region, d: f64| r.bw_hz < 0.6 * d && r.bw_hz < 400.0;
    let la = levels(z, fs, a);
    if la.len() < 20 {
        return None;
    }
    regs.iter()
        .filter(|b| {
            let d = (b.centre_hz - a.centre_hz).abs();
            (60.0..=1100.0).contains(&d)
                && narrow(a, d)
                && narrow(b, d)
                && (b.power_db - a.power_db).abs() <= 8.0
        })
        .map(|b| {
            let lb = levels(z, fs, b);
            (corr(&la, &lb), steady_sum(&la, &lb) && flips(&la, &lb), *b)
        })
        .filter(|(c, steady, _)| *c < -0.3 && *steady)
        .min_by(|p, q| p.0.total_cmp(&q.0))
        .map(|(_, _, b)| b)
}

/// The energy of `r` (Hz from the centre of `z`) in frames of 20 ms, every 10 ms.
pub(super) fn levels(z: &[Complex32], fs: f64, r: &Region) -> Vec<f64> {
    let len = ((fs / 50.0).round() as usize).max(16);
    let nfft = len.next_power_of_two();
    let bin = fs / nfft as f64;
    let fft = FftPlanner::new().plan_fft_forward(nfft);
    let (k0, k1) = (
        (r.lo_hz / bin).floor() as i64,
        (r.hi_hz / bin).ceil() as i64,
    );
    let mut out = Vec::new();
    let mut b = vec![Complex32::default(); nfft];
    let mut o = 0;
    while o + len <= z.len() {
        b.iter_mut().for_each(|v| *v = Complex32::default());
        b[..len].copy_from_slice(&z[o..o + len]);
        fft.process(&mut b);
        out.push(
            (k0..=k1)
                .map(|k| b[k.rem_euclid(nfft as i64) as usize].norm_sqr() as f64)
                .sum(),
        );
        o += len / 2;
    }
    out
}

/// The correlation of two series.
pub(super) fn corr(x: &[f64], y: &[f64]) -> f64 {
    let n = x.len().min(y.len()).max(1) as f64;
    let (mx, my) = (x.iter().sum::<f64>() / n, y.iter().sum::<f64>() / n);
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (p, q) in x.iter().zip(y) {
        sxy += (p - mx) * (q - my);
        sxx += (p - mx).powi(2);
        syy += (q - my).powi(2);
    }
    sxy / (sxx * syy).sqrt().max(1e-30)
}

/// Two levels that each come and go while their sum stays: the tones of
/// one FSK signal (two stations in turn, one slot each, are each steady).
/// True when the louder of the two changes often, as the keying of FSK
/// does (at least 5 times a second in frames 10 ms apart), not once, as
/// two stations of the slot modes do where one slot ends and the next
/// begins.
fn flips(a: &[f64], b: &[f64]) -> bool {
    let up: Vec<bool> = a.iter().zip(b).map(|(p, q)| p > q).collect();
    let n = up.windows(2).filter(|w| w[0] != w[1]).count();
    n as f64 >= 0.05 * up.len() as f64
}

fn steady_sum(a: &[f64], b: &[f64]) -> bool {
    let cv = |v: &[f64]| {
        let n = v.len().max(1) as f64;
        let m = v.iter().sum::<f64>() / n;
        (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / n).sqrt() / m.max(1e-30)
    };
    let s: Vec<f64> = a.iter().zip(b).map(|(p, q)| p + q).collect();
    let threshold = 0.3 * quantile(&s, 0.9);
    let on: Vec<f64> = s.iter().copied().filter(|&v| v > threshold).collect();
    on.len() as f64 >= 0.6 * s.len() as f64 && cv(&on) < 0.4 && cv(a) > 0.5 && cv(b) > 0.5
}

#[cfg(test)]
mod steady_tests {
    use super::*;

    #[test]
    fn only_complementary_levels_make_a_steady_pair() {
        assert!(!steady_sum(&[], &[]));
        let a = [0.0, 1.0, 0.0, 1.0];
        let b = [1.0, 0.0, 1.0, 0.0];
        assert!(steady_sum(&a, &b));
        assert!(!steady_sum(&a, &a));
        assert!(!steady_sum(&a, &[0.0; 4]));
        assert!(!steady_sum(&[f64::NAN], &[1.0]));
    }

    #[test]
    #[ignore = "manual FSK level timings"]
    fn time_steady_sum() {
        for n in [200, 1000, 4000] {
            let a: Vec<_> = (0..n).map(|i| (i % 2) as f64).collect();
            let b: Vec<_> = a.iter().map(|x| 1.0 - x).collect();
            let mut times = Vec::new();
            for _ in 0..11 {
                let start = std::time::Instant::now();
                assert!(steady_sum(std::hint::black_box(&a), &b));
                times.push(start.elapsed().as_nanos());
            }
            times.sort_unstable();
            println!("{n} windows, median {} ns", times[5]);
        }
    }
}
