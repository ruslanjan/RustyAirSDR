// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The scan core (C++ `FastScanner::configure` and `processHop`): one block
//! of samples of one step goes in; the averaged FFT of the block, the step
//! shape correction, the floor, the detector, the hit tracker, the channel
//! qualifier and the traces of the whole range (current, average, max-hold,
//! min-hold, floor, coverage) are updated. No radio and no thread: the
//! engine tap ([`super::FastScanTap`]) feeds it.

use rusty_air_sdr_core::Complex32;
use rustfft::{Fft, FftPlanner};
use std::sync::Arc;

use super::floor::{DynamicFloor, HopCalibration};
use super::shape::CaptureShape;
use super::hits::{HitEvent, HitTracker, find_candidates};
use super::plan::{FastPlan, plan_fast};
use super::profile::FastScanConfig;
use super::qualify::{ChannelInfo, Qualifier};
use super::radio::RadioProfile;

/// The power traces of the whole range, one value per bin of the grid.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Traces {
    /// Frequency of bin 0 and the bin width.
    pub start_hz: f64,
    pub bin_hz: f64,
    /// Goes up at each step.
    pub seq: u64,
    /// The newest look (dBFS).
    pub cur: Vec<f32>,
    /// Running average of the looks.
    pub avg: Vec<f32>,
    /// Highest look (max-hold).
    pub max: Vec<f32>,
    /// Lowest look (min-hold).
    pub min: Vec<f32>,
    /// The noise floor.
    pub floor: Vec<f32>,
    /// 1: looked at in this pass, 0.5: in an earlier pass only, 0: never.
    pub coverage: Vec<f32>,
    /// True: excluded bin.
    pub mask: Vec<bool>,
}

impl Traces {
    pub fn bins(&self) -> usize {
        self.cur.len()
    }
    pub fn freq_of(&self, i: usize) -> f64 {
        self.start_hz + i as f64 * self.bin_hz
    }
}

/// No value yet.
pub const NO_DB: f32 = -150.0;

/// See the module text.
pub struct FastScanner {
    cfg: FastScanConfig,
    plan: FastPlan,
    fft: Arc<dyn Fft<f32>>,
    win: Vec<f32>,
    win_sum: f32,
    buf: Vec<Complex32>,
    pw: Vec<f32>,
    cal: HopCalibration,
    /// The smooth shape, where `cal` cannot be used.
    shape: CaptureShape,
    floor: DynamicFloor,
    tracker: HitTracker,
    qual: Qualifier,
    traces: Traces,
    last_t: Vec<f64>,
    pass: u64,
    visited: Vec<u64>,
    dc_frac: f64,
    /// The radio is tuned this far below the centre (the engine's tune
    /// beside the DC spike): its DC spot is not in the middle.
    lo_shift_hz: f64,
}

/// The fewest steps for the step-shape calibration (a signal must be at one
/// position of a minority of the steps).
const MIN_CAL_HOPS: usize = 5;

impl FastScanner {
    /// A scanner for `c` on radio `r` (at `r.rate_hz`, the source's rate).
    pub fn new(c: &FastScanConfig, r: &RadioProfile) -> Result<FastScanner, String> {
        let plan = plan_fast(c, r);
        if plan.hops.is_empty() || plan.total_bins == 0 {
            return Err("nothing to scan: the bands are empty, excluded or too wide".into());
        }
        let n = plan.fft_size;
        let win: Vec<f32> = (0..n)
            .map(|i| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos()) as f32)
            .collect();
        let win_sum = win.iter().sum();
        let mut cal = HopCalibration::default();
        cal.configure(plan.bins_per_hop);
        let mut floor = DynamicFloor::default();
        floor.configure(plan.total_bins, c.floor);
        let tb = plan.total_bins;
        let traces = Traces {
            start_hz: plan.start_hz,
            bin_hz: plan.bin_hz,
            seq: 0,
            cur: vec![NO_DB; tb],
            avg: vec![NO_DB; tb],
            max: vec![NO_DB; tb],
            min: vec![NO_DB; tb],
            floor: vec![NO_DB; tb],
            coverage: vec![0.0; tb],
            mask: plan.mask.clone(),
        };
        Ok(FastScanner {
            cfg: c.clone(),
            fft: FftPlanner::new().plan_fft_forward(n),
            win,
            win_sum,
            buf: vec![Complex32::default(); n],
            pw: vec![0.0; n],
            cal,
            shape: CaptureShape::new(n, plan.hops.len(), plan.rate_hz),
            floor,
            tracker: HitTracker::new(c.hits),
            qual: Qualifier::new(c.qualify),
            traces,
            last_t: vec![0.0; plan.hops.len()],
            pass: 0,
            visited: vec![0; tb],
            dc_frac: r.dc_frac,
            lo_shift_hz: 0.0,
            plan,
        })
    }

    /// The engine tunes the radio `hz` below the centre of the capture and
    /// mixes the samples back (tune beside the DC spike; 0: not in use).
    /// The radio's DC spot, and the DC removal's leftover of a signal that
    /// sat on it in the step before, are then at -`hz`, not in the middle:
    /// that spot is filled in from the bins next to it.
    pub fn set_lo_shift(&mut self, hz: f64) {
        self.lo_shift_hz = if hz.is_finite() { hz } else { 0.0 };
    }

    pub fn plan(&self) -> &FastPlan {
        &self.plan
    }
    pub fn config(&self) -> &FastScanConfig {
        &self.cfg
    }
    pub fn traces(&self) -> &Traces {
        &self.traces
    }
    pub fn tracker(&self) -> &HitTracker {
        &self.tracker
    }
    pub fn tracker_mut(&mut self) -> &mut HitTracker {
        &mut self.tracker
    }
    /// The number of the pass now (from 1 after [`Self::begin_pass`]).
    pub fn pass(&self) -> u64 {
        self.pass
    }

    /// A new pass over the range begins.
    pub fn begin_pass(&mut self) {
        self.pass += 1;
        for (c, &v) in self.traces.coverage.iter_mut().zip(&self.visited) {
            *c = if v > 0 { 0.5 } else { 0.0 };
        }
    }

    /// The channel list (see [`Qualifier::channels`]).
    pub fn channels(&self, reliable_only: bool) -> Vec<ChannelInfo> {
        self.qual.channels(self.tracker.hits(), reliable_only)
    }

    pub fn remove_hit(&mut self, id: u64) {
        self.tracker.remove(id);
        self.qual.forget(id);
    }

    pub(super) fn clear_hits(&mut self) {
        self.tracker.clear();
        self.qual.clear();
    }

    /// Put the steps of a pass in a random order (from `seed`); the
    /// priority steps stay in it as often as before.
    pub fn shuffle_order(&mut self, seed: u64) {
        let mut x = seed | 1;
        let o = &mut self.plan.order;
        for i in (1..o.len()).rev() {
            // xorshift64*
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            let r = x.wrapping_mul(0x2545_F491_4F6C_DD1D);
            o.swap(i, (r % (i as u64 + 1)) as usize);
        }
    }

    /// Clear the average, max-hold and min-hold traces (not the floor).
    pub fn reset_traces(&mut self) {
        let t = &mut self.traces;
        for v in [&mut t.avg, &mut t.max, &mut t.min] {
            v.fill(NO_DB);
        }
        t.seq += 1;
    }

    /// Averaged power of the block into `pw`, DC in the middle (a full
    /// scale tone reads 1.0 on its bin). False when the block is too short.
    fn psd(&mut self, x: &[Complex32]) -> bool {
        let n = self.plan.fft_size;
        if x.len() < n {
            return false;
        }
        let step = (n / 2).max(1);
        let k = (x.len() - n) / step + 1;
        let mut acc = vec![0.0f32; n];
        for b in 0..k {
            for (o, (s, w)) in self.buf.iter_mut().zip(x[b * step..].iter().zip(&self.win)) {
                *o = s * *w;
            }
            self.fft.process(&mut self.buf);
            for (a, v) in acc.iter_mut().zip(&self.buf) {
                *a += v.norm_sqr();
            }
        }
        let norm = 1.0 / (k as f32 * self.win_sum * self.win_sum);
        for (i, a) in acc.iter().enumerate() {
            self.pw[(i + n / 2) % n] = (a * norm).max(1e-14).log10() * 10.0;
        }
        true
    }

    /// One block of step `hop`, taken at `centre_hz` (the step's own
    /// centre on a radio that retunes; the fixed centre of a file) at time
    /// `t`. Bins of the step outside the good part of the capture are
    /// left as they are. Returns the hit events.
    pub fn process_hop(
        &mut self,
        hop: usize,
        x: &[Complex32],
        centre_hz: f64,
        t: f64,
    ) -> Vec<HitEvent> {
        let mut ev = Vec::new();
        let Some(h) = self.plan.hops.get(hop).copied() else {
            return ev;
        };
        if !self.psd(x) {
            return ev;
        }
        let n = self.plan.fft_size as i64;
        let u = self.plan.bins_per_hop as i64;
        let bin = self.plan.bin_hz;
        // The DC spot of the radio is filled in from the bins next to it:
        // the middle of the capture, or with tune beside (`lo_shift_hz`)
        // the spot the radio is really tuned to. There, it is filled on any
        // radio: what the DC removal keeps of a signal that sat on the spot
        // in the step before is a carrier for the first few ms.
        let dc_frac = if h.dc_bin { self.dc_frac } else { 0.0 };
        let shift = (self.lo_shift_hz / bin).round() as i64;
        if dc_frac > 0.0 || shift != 0 {
            // a shifted spot is seldom on a bin: one more for the window's skirt
            let core = if shift != 0 { 3 } else { 2 };
            let most = (dc_frac * n as f64 * 0.5).ceil() as usize;
            super::dcspot::fill(&mut self.pw, n / 2 - shift, core, most);
        }
        let Some((j0, j1, base)) = self.hop_window(hop, centre_hz) else {
            return ev;
        };
        // The shape of the step is learned as the median over the steps: with
        // few steps it learns the signals themselves and takes away a steady
        // carrier (or makes a wide one flat), so it is not used then, nor
        // when the tuning beside the step's centre changes from visit to visit
        // (continuous partitioning). There, a smooth shape of the whole capture is taken
        // from the traces only: the detector judges what was received.
        let off = ((h.center_hz - centre_hz) / bin).round() as i64;
        // a step that does not fit at its centre always has the same tuning
        // beside it, so its bins lie at the same place of every capture too
        let moved = self.tune_offset(hop);
        let cal = off == -moved && self.plan.hops.len() >= MIN_CAL_HOPS;
        let smooth = if cal {
            None
        } else {
            self.shape.learn(&self.pw, hop, centre_hz)
        };
        // The middle `u` bins of the capture, which hold the step on a
        // radio tuned to it (and lie a little to one side of it for a file).
        let w0 = (n / 2 - u / 2 - if cal { moved } else { 0 }).clamp(0, n - u) as usize;
        let mut step = self.pw[w0..w0 + u as usize].to_vec();
        if cal {
            self.cal.apply(&mut step);
        }
        // The detector also looks past the step's own bins, as far as the
        // good part of the capture and the range go: a signal across the
        // border of two steps is then seen whole (from the step that holds
        // its centre) and not as two halves.
        let (good_lo, good_hi) = self.good_bins(n / 20);
        let first = h.first_bin as i64;
        let ja = (good_lo - base).max(-first).min(j0 as i64);
        let jb = (good_hi - base)
            .min(self.plan.total_bins as i64 - first)
            .max(j1 as i64);
        let wide: Vec<f32> = (ja..jb)
            .map(|j| {
                let k = (base + j).clamp(0, n - 1);
                let s = k - w0 as i64;
                if cal && (0..u).contains(&s) {
                    step[s as usize]
                } else {
                    self.pw[k as usize]
                }
            })
            .collect();
        let own = (j0 as i64 - ja) as usize..(j1 as i64 - ja) as usize;
        let part = &wide[own.clone()];
        let g0 = h.first_bin + j0;
        // The floor guide is the median of the whole capture, not of the
        // step's own bins: a narrow step (a short range) that a wide signal
        // fills would take the signal for the floor.
        let mid = step.len() / 2;
        let med = *step.select_nth_unstable_by(mid, f32::total_cmp).1;
        self.floor.update(g0, part, t, med - 1.0);
        let nb = part.len();
        let ga = (first + ja) as usize;
        let wfl: Vec<f32> = (0..wide.len())
            .map(|i| self.floor.floor_or(ga + i, med - 1.0))
            .collect();
        let fl = &wfl[own];
        let det = self.tracker.detect_db();
        let lo = self.plan.freq_of(g0) - bin * 0.5;
        let hi = self.plan.freq_of(g0 + nb - 1) + bin * 0.5;
        let mut cands = find_candidates(
            &wide,
            &wfl,
            self.plan.freq_of(ga),
            bin,
            det,
            det.min(4.0),
            1,
            Some(&self.plan.mask[ga..ga + wide.len()]),
        );
        // a file's centre is seldom on the grid of the range: up to half a bin
        let beside = centre_hz + off as f64 * bin - h.center_hz;
        for c in &mut cands {
            c.freq_hz += beside;
        }
        // between two bands no step measures: a signal there is nobody's
        let half = 0.5 * bin;
        let hops = &self.plan.hops;
        cands.retain(|c| hops.iter().any(|h| c.freq_hz >= h.lo_hz - half && c.freq_hz < h.hi_hz + half));
        self.tracker.observe(t, lo, hi, &cands, &mut ev);
        self.qual.look(&h, bin, self.pass, t, self.tracker.hits());
        let dt = if self.last_t[hop] > 0.0 {
            (t - self.last_t[hop]).max(0.0)
        } else {
            0.0
        };
        self.last_t[hop] = t;
        let fall = self.cfg.maxhold_fall_db_per_s * dt as f32;
        let al = self.cfg.avg_alpha;
        let tr = &mut self.traces;
        for (j, &v) in part.iter().enumerate() {
            let b = g0 + j;
            let k = (base + (j0 + j) as i64) as usize;
            let v = v - smooth.as_ref().map_or(0.0, |s| s.at(k));
            tr.cur[b] = v;
            tr.avg[b] = if tr.avg[b] <= NO_DB {
                v
            } else {
                tr.avg[b] + al * (v - tr.avg[b])
            };
            tr.max[b] = if tr.max[b] <= NO_DB {
                v
            } else {
                v.max(tr.max[b] - fall)
            };
            tr.min[b] = if tr.min[b] <= NO_DB {
                v
            } else {
                v.min(tr.min[b])
            };
            tr.floor[b] = fl[j];
            tr.coverage[b] = 1.0;
            self.visited[b] = self.pass.max(1);
        }
        tr.seq += 1;
        ev
    }

    /// The FFT bins [lo, hi) of a capture that are `edge` bins or more from
    /// both edges of what the radio received. Tuned beside (`lo_shift_hz`),
    /// the radio's band lies that far below the capture's: its lower end is
    /// wrapped to the capture's upper end, where it is no signal of that
    /// frequency (the engine's `valid_span`).
    fn good_bins(&self, edge: i64) -> (i64, i64) {
        let n = self.plan.fft_size as i64;
        let shift = (self.lo_shift_hz / self.plan.bin_hz).round() as i64;
        ((edge - shift).max(0), (n - edge - shift).min(n))
    }

    /// The bins [j0, j1) of step `hop` that a capture at `centre_hz` holds
    /// in its good part (5 % of the rate at each edge of the radio's band is
    /// not used), and the FFT index of bin 0 of the step. None: fewer than
    /// two bins.
    pub fn hop_window(&self, hop: usize, centre_hz: f64) -> Option<(usize, usize, i64)> {
        let h = self.plan.hops.get(hop)?;
        let n = self.plan.fft_size as i64;
        let off = ((h.center_hz - centre_hz) / self.plan.bin_hz).round() as i64;
        // bins of the step below its centre
        let lead = ((h.center_hz - h.lo_hz) / self.plan.bin_hz).round() as i64;
        let base = n / 2 - lead + off;
        let (lo, hi) = self.good_bins(n / 20);
        let j0 = (lo - base).max(0);
        let j1 = (hi - base).min(h.n_bins as i64);
        (j1 - j0 >= 2).then_some((j0 as usize, j1 as usize, base))
    }

    /// How far (in bins, inclusive) the radio may be tuned beside the
    /// centre of step `hop` for the continuous partitioning: +1 tunes one
    /// bin higher. The whole step stays 10 % of the rate off the edges of
    /// the radio's band, less when the step is too wide for that but never
    /// under the 5 % of [`Self::hop_window`]: at 5 % an RTL-SDR is some 4 dB
    /// down, at 10 % under 1 dB. A step that keeps the radio's DC spot off
    /// its bins keeps it off them. None: no room.
    pub fn tune_slack(&self, hop: usize) -> Option<(i64, i64)> {
        let n = self.plan.fft_size as i64;
        let nb = self.plan.hops.get(hop)?.n_bins as i64;
        self.tune_room(hop, ((n - nb) / 2 - n / 40).clamp(n / 20, n / 10))
    }

    /// The least tuning beside the centre of step `hop` (bins) that keeps
    /// the whole step in the good part of the capture: 0, unless the engine
    /// tunes the radio beside the DC spike and the step is wide. A step that
    /// must move goes as far off the roll-off as [`Self::tune_slack`] asks:
    /// moved, it has no calibration by bins, and the smooth shape takes away
    /// only a little of the roll-off.
    pub fn tune_offset(&self, hop: usize) -> i64 {
        match self.tune_room(hop, self.plan.fft_size as i64 / 20) {
            Some((lo, hi)) if lo > 0 || hi < 0 => {
                let (lo, hi) = self.tune_slack(hop).unwrap_or((lo, hi));
                0.clamp(lo, hi)
            }
            _ => 0,
        }
    }

    fn tune_room(&self, hop: usize, edge: i64) -> Option<(i64, i64)> {
        let h = self.plan.hops.get(hop)?;
        let n = self.plan.fft_size as i64;
        let nb = h.n_bins as i64;
        let lead = ((h.center_hz - h.lo_hz) / self.plan.bin_hz).round() as i64;
        let (good_lo, good_hi) = self.good_bins(edge);
        // FFT index of the step's bin 0 when tuned `d` bins higher:
        // n/2 - lead - d, from good_lo to good_hi - nb
        let mut lo = n / 2 - lead + nb - good_hi;
        let mut hi = n / 2 - lead - good_lo;
        // the DC spot sits at bin dc + d of the step
        const DC_GAP: i64 = 4;
        let dc = lead - (self.lo_shift_hz / self.plan.bin_hz).round() as i64;
        if dc >= nb {
            lo = lo.max(nb + DC_GAP - dc);
        } else if dc < 0 {
            hi = hi.min(-DC_GAP - dc);
        }
        (hi >= lo).then_some((lo, hi))
    }

    /// Stop: every active hit ends.
    pub fn end_all(&mut self) -> Vec<HitEvent> {
        let mut ev = Vec::new();
        self.tracker.end_all(&mut ev);
        ev
    }
}

#[cfg(test)]
#[path = "tests_pano.rs"]
mod tests_pano;
