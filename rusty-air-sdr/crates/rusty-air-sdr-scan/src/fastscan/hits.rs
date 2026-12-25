// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The channel detector (C++ `fastscan/hits.cpp`): runs of bins over the
//! floor are candidates with a width ([`find_candidates`]); the
//! [`HitTracker`] makes hits of the candidates of the steps, with
//! hysteresis, a minimum time, a hang time, lockouts and priorities.

use serde::{Deserialize, Serialize};

use super::ranges::{FreqRange, in_ranges};

/// The second moment of the power kernel of a Hann window, in bins²
/// (its DFT bins are 1/16, 1/4, 1/16 of the peak). It does not depend on
/// where the signal falls between two bins.
const HANN_VAR_BINS: f64 = 1.0 / 3.0;

/// A run of bins over the floor.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Candidate {
    /// Power-weighted centre.
    pub freq_hz: f64,
    pub bw_hz: f64,
    pub peak_db: f32,
    /// The strongest bin over its floor.
    pub snr_db: f32,
}

/// Runs of bins over floor + `edge_db` that have one bin over floor +
/// `on_db` at least (gaps of `bridge` bins are joined). A true entry in
/// `mask` is ignored.
#[allow(clippy::too_many_arguments)]
pub fn find_candidates(
    db: &[f32],
    floor: &[f32],
    first_hz: f64,
    bin_hz: f64,
    on_db: f32,
    edge_db: f32,
    bridge: usize,
    mask: Option<&[bool]>,
) -> Vec<Candidate> {
    let n = db.len().min(floor.len());
    let edge = edge_db.min(on_db);
    let masked = |i: usize| mask.is_some_and(|m| m.get(i).copied().unwrap_or(false));
    let above = |i: usize| !masked(i) && db[i] >= floor[i] + edge;
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if !above(i) {
            i += 1;
            continue;
        }
        let (a, mut b, mut gap) = (i, i, 0);
        let (mut best, mut pk) = (f32::MIN, i);
        for j in i..n {
            if above(j) {
                b = j;
                gap = 0;
                let m = db[j] - floor[j];
                if m > best {
                    best = m;
                    pk = j;
                }
            } else {
                gap += 1;
                if gap > bridge {
                    break;
                }
            }
        }
        i = b + 1;
        if best < on_db {
            continue;
        }
        let (mut sw, mut sf, mut ss) = (0.0, 0.0, 0.0);
        for j in a..=b {
            if masked(j) {
                continue;
            }
            let w = (10f64.powf(f64::from(db[j]) / 10.0) - 10f64.powf(f64::from(floor[j]) / 10.0))
                .max(0.0);
            let d = (j - a) as f64;
            sw += w;
            sf += w * d;
            ss += w * d * d;
        }
        // The width: the run of bins over the floor (the C++ measure) is
        // 3-7 times too wide for a channel narrower than a few bins (window
        // leakage, the bridged gaps, the strong signal's skirts). The second
        // moment of the power over the floor, less the window's own, is the
        // signal's; a flat band W wide has W^2 / 12.
        let bw_hz = if sw > 0.0 {
            let mean = sf / sw;
            let var = (ss / sw - mean * mean - HANN_VAR_BINS).max(0.0);
            ((12.0 * var).sqrt() * bin_hz).min((b - a + 1) as f64 * bin_hz)
        } else {
            bin_hz
        };
        out.push(Candidate {
            freq_hz: first_hz
                + if sw > 0.0 {
                    a as f64 + sf / sw
                } else {
                    pk as f64
                } * bin_hz,
            bw_hz,
            peak_db: db[pk],
            snr_db: best,
        });
    }
    out
}

/// The FM broadcast band, Hz. Not the OIRT band (65.8 to 74 MHz): narrow channels share it with the stations.
const FM_BAND: (f64, f64) = (87.4e6, 108.1e6);

/// In it, looks within this distance are one station. A look of some milliseconds at a station shows the sound of
/// that moment, 18 to 180 kHz wide with a centre that moves up to 60 kHz, and one station made two or three rows.
/// Stations that can be received side by side are 200 kHz apart or more.
const FM_MERGE_HZ: f64 = 120e3;

/// The looks that the centre of an FM station is averaged over.
const FM_LOOKS: u32 = 16;

fn fm_station(hz: f64) -> bool {
    hz >= FM_BAND.0 && hz <= FM_BAND.1
}

/// Whether the look `hz` is at the channel `at` of a list (`tol` apart at most; in the FM band the same station).
fn at_channel(hz: f64, at: f64, tol: f64) -> bool {
    let tol = if fm_station(hz) && fm_station(at) { FM_MERGE_HZ.max(tol) } else { tol };
    (hz - at).abs() <= tol
}

/// The rules of the tracker.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HitParams {
    /// A hit starts this far over the floor ...
    pub on_db: f32,
    /// ... and once active it holds while over this (hysteresis).
    pub off_db: f32,
    pub min_dur_s: f64,
    pub hang_s: f64,
    /// An active hit that is not looked at ends after this time.
    pub stale_s: f64,
    /// Candidates this near a hit are that hit (a wide one: 0.6 x width).
    pub merge_hz: f64,
    /// > 0: candidates snap to this raster from `grid_origin_hz`.
    pub grid_step_hz: f64,
    pub grid_origin_hz: f64,
    pub max_hits: usize,
}

impl Default for HitParams {
    fn default() -> Self {
        HitParams {
            on_db: 8.0,
            off_db: 5.0,
            min_dur_s: 0.0,
            hang_s: 2.0,
            stale_s: 30.0,
            merge_hz: 5000.0,
            grid_step_hz: 0.0,
            grid_origin_hz: 0.0,
            max_hits: 2000,
        }
    }
}

/// One channel the scan found.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Hit {
    pub id: u64,
    pub freq_hz: f64,
    pub bw_hz: f64,
    pub peak_db: f32,
    pub snr_db: f32,
    pub max_snr_db: f32,
    /// Seconds (the scan clock: Unix time in the engine tap).
    pub first_seen: f64,
    /// The last time it was over the off level.
    pub last_seen: f64,
    pub started_at: f64,
    pub active_s: f64,
    /// Activations.
    pub count: u32,
    pub active: bool,
    pub priority: bool,
}

/// A hit started or ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HitEvent {
    Start(Hit),
    End(Hit),
}

#[derive(Debug, Clone, Copy, Default)]
struct St {
    pending: bool,
    pending_since: f64,
    last_above: f64,
    /// Looks at it so far (counted to [`FM_LOOKS`]).
    looks: u32,
}

/// See the module text.
#[derive(Debug, Clone, Default)]
pub struct HitTracker {
    p: HitParams,
    hits: Vec<Hit>,
    st: Vec<St>,
    excl: Vec<FreqRange>,
    locked: Vec<f64>,
    prio: Vec<f64>,
    tol_hz: f64,
    next_id: u64,
}

impl HitTracker {
    pub fn new(p: HitParams) -> HitTracker {
        HitTracker {
            p,
            tol_hz: 2500.0,
            next_id: 1,
            ..HitTracker::default()
        }
    }
    pub fn params(&self) -> &HitParams {
        &self.p
    }
    pub fn hits(&self) -> &[Hit] {
        &self.hits
    }
    /// The level the candidates are found at: the off level.
    pub fn detect_db(&self) -> f32 {
        self.p.off_db
    }
    pub fn set_filters(&mut self, excl: Vec<FreqRange>, locked: Vec<f64>, prio: Vec<f64>) {
        self.excl = excl;
        self.locked = locked;
        self.prio = prio;
        for h in &mut self.hits {
            h.priority = self
                .prio
                .iter()
                .any(|f| at_channel(h.freq_hz, *f, self.tol_hz));
        }
    }
    pub fn is_locked(&self, hz: f64) -> bool {
        self.locked.iter().any(|f| at_channel(hz, *f, self.tol_hz))
    }
    fn is_priority(&self, hz: f64) -> bool {
        self.prio.iter().any(|f| at_channel(hz, *f, self.tol_hz))
    }
    pub fn active_count(&self) -> usize {
        self.hits.iter().filter(|h| h.active).count()
    }
    /// A hit the user removed (it comes back as a new one).
    pub fn remove(&mut self, id: u64) {
        if let Some(k) = self.hits.iter().position(|h| h.id == id) {
            self.hits.remove(k);
            self.st.remove(k);
        }
    }
    pub fn clear(&mut self) {
        // Queued identifications still refer to these ids until drained.
        // Only a new scan (its own session) may reuse them.
        self.hits.clear();
        self.st.clear();
    }

    fn find(&self, hz: f64, bw: f64) -> Option<usize> {
        let mut best = None;
        let mut bd = f64::MAX;
        for (k, h) in self.hits.iter().enumerate() {
            let d = (h.freq_hz - hz).abs();
            let tol = if self.p.grid_step_hz > 0.0 {
                self.p.grid_step_hz * 0.5
            } else if fm_station(h.freq_hz) && fm_station(hz) {
                FM_MERGE_HZ.max(self.p.merge_hz)
            } else {
                self.p.merge_hz.max(0.6 * bw.max(h.bw_hz))
            };
            if d <= tol && d < bd {
                bd = d;
                best = Some(k);
            }
        }
        best
    }

    /// The candidates of the span [lo, hi) at time `t`. Hits in the span
    /// that are not among them are absent. A candidate beside the span (a signal
    /// past the border of the step) changes nothing: its own step measures it.
    /// It only keeps its hit from being taken by noise on this side.
    pub fn observe(
        &mut self,
        t: f64,
        lo: f64,
        hi: f64,
        cands: &[Candidate],
        ev: &mut Vec<HitEvent>,
    ) {
        let p = self.p;
        let mut seen = vec![false; self.hits.len()];
        // the strongest first: each hit is taken by its own signal, and a
        // piece of it or noise beside it does not pull it away
        let mut order: Vec<&Candidate> = cands.iter().collect();
        order.sort_by(|a, b| b.snr_db.total_cmp(&a.snr_db));
        for c in order {
            let mut f = c.freq_hz;
            let beside = f < lo || f >= hi;
            if p.grid_step_hz > 0.0 {
                f = p.grid_origin_hz
                    + ((f - p.grid_origin_hz) / p.grid_step_hz).round() * p.grid_step_hz;
            }
            if in_ranges(&self.excl, f) || self.is_locked(f) {
                continue;
            }
            let k = match self.find(f, c.bw_hz) {
                Some(k) => k,
                None => {
                    if beside || c.snr_db < p.on_db {
                        continue;
                    }
                    self.hits.push(Hit {
                        id: self.next_id,
                        freq_hz: f,
                        bw_hz: c.bw_hz,
                        peak_db: c.peak_db,
                        snr_db: c.snr_db,
                        max_snr_db: c.snr_db,
                        first_seen: t,
                        last_seen: t,
                        priority: self.is_priority(f),
                        ..Hit::default()
                    });
                    self.next_id += 1;
                    self.st.push(St::default());
                    seen.push(false);
                    self.hits.len() - 1
                }
            };
            let fm = p.grid_step_hz <= 0.0 && fm_station(f);
            if seen[k] {
                continue; // a weaker piece of the same signal in this look
            }
            if beside {
                seen[k] = true;
                continue;
            }
            seen[k] = true;
            let prio = self.is_priority(f);
            let (h, s) = (&mut self.hits[k], &mut self.st[k]);
            h.peak_db = c.peak_db;
            h.snr_db = c.snr_db;
            h.max_snr_db = h.max_snr_db.max(c.snr_db);
            if p.grid_step_hz <= 0.0 && c.snr_db >= p.off_db {
                if fm {
                    s.looks = (s.looks + 1).min(FM_LOOKS);
                    h.freq_hz += (f - h.freq_hz) / f64::from(s.looks);
                } else {
                    h.freq_hz = f; // a drifting carrier is followed
                }
            }
            if !h.active {
                if c.snr_db >= p.on_db {
                    if !s.pending {
                        s.pending = true;
                        s.pending_since = t;
                    }
                    h.bw_hz = c.bw_hz;
                    if t - s.pending_since >= p.min_dur_s {
                        h.active = true;
                        h.count += 1;
                        h.started_at = s.pending_since;
                        s.pending = false;
                        h.last_seen = t;
                        s.last_above = t;
                        h.priority = prio;
                        ev.push(HitEvent::Start(*h));
                    } else {
                        s.last_above = t;
                    }
                } else {
                    s.pending = false;
                }
            } else if c.snr_db >= p.off_db {
                h.last_seen = t;
                s.last_above = t;
                // the width is smoothed (the C++ keeps the widest look with
                // a slow fall, so one bad look stays for many passes)
                h.bw_hz += 0.3 * (c.bw_hz - h.bw_hz);
            }
        }
        for (k, (h, s)) in self.hits.iter_mut().zip(self.st.iter_mut()).enumerate() {
            let covered = h.freq_hz >= lo && h.freq_hz <= hi;
            let saw = seen.get(k).copied().unwrap_or(false);
            if covered && !saw {
                s.pending = false;
            }
            if h.active
                && (covered || t - s.last_above >= p.stale_s)
                && !(saw && h.snr_db >= p.off_db)
                && t - s.last_above >= p.hang_s
            {
                h.active = false;
                h.active_s += (s.last_above - h.started_at).max(0.0);
                ev.push(HitEvent::End(*h));
            }
        }
        // hits that never started and are gone leave no row
        let mut k = self.hits.len();
        while k > 0 {
            k -= 1;
            if !self.hits[k].active && self.hits[k].count == 0 && !self.st[k].pending {
                self.hits.remove(k);
                self.st.remove(k);
            }
        }
        while self.hits.len() > p.max_hits {
            let old = (0..self.hits.len())
                .filter(|&k| !self.hits[k].active)
                .min_by(|&a, &b| self.hits[a].last_seen.total_cmp(&self.hits[b].last_seen));
            let Some(old) = old else { break };
            self.hits.remove(old);
            self.st.remove(old);
        }
    }

    /// Stop: every active hit ends.
    pub fn end_all(&mut self, ev: &mut Vec<HitEvent>) {
        for (h, s) in self.hits.iter_mut().zip(&self.st) {
            if h.active {
                h.active = false;
                h.active_s += (s.last_above - h.started_at).max(0.0);
                ev.push(HitEvent::End(*h));
            }
        }
    }
}
