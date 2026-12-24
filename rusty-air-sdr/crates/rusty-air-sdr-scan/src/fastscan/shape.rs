// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The response of the radio over one capture, learned from few steps. The
//! tuner's filters ripple by some tenths of a dB over the capture; with the
//! colours of a waterfall starting at the noise, that is a wide dark band
//! at the same place of every step. [`super::HopCalibration`] takes the
//! shape away bin by bin, but it needs many steps, all tuned to their own
//! centre. This one is for the rest: it learns only a smooth shape (medians
//! of wide blocks of bins, so narrow signals do not count), keeps only what
//! the steps have in common, and never corrects by more than [`MOST_DB`], or
//! [`AGREED_DB`] where two steps show the same.

/// Blocks over the capture at most, and the fewest bins of one.
const BLOCKS: usize = 24;
const MIN_BINS: usize = 16;
/// Steps that are compared (more steps share these places).
const SLOTS: usize = 9;
/// The largest correction (dB). A block further off holds a signal, or the
/// lack of one: it is left out.
const MOST_DB: f32 = 1.5;
/// The largest correction (dB) where steps agree with each other: at a high
/// rate the filter of an RTL-SDR falls by more than [`MOST_DB`] from the
/// middle of the capture to the ends of a step. Signals are not alike in two
/// steps.
const AGREED_DB: f32 = 4.0;
/// Two steps agree at a place when they differ there by less than this (dB).
const ALIKE_DB: f32 = 0.5;
/// Looks that the mean of a slot goes over.
const LOOKS: u32 = 16;

#[derive(Debug, Clone, Default)]
struct Slot {
    /// The mean level of each block, over the noise of the capture (dB).
    mean: Vec<f32>,
    looks: u32,
    centre_hz: f64,
}

/// See the module text.
#[derive(Debug, Clone, Default)]
pub(super) struct CaptureShape {
    slots: Vec<Slot>,
    blocks: usize,
    /// The narrowest spread of the captures' centres (Hz) that still makes
    /// them different captures: all steps of a recording are the same one,
    /// whose signals would be taken for the filter.
    min_spread_hz: f64,
}

/// A smooth shape over a capture.
pub(super) struct Smooth {
    /// The level at the middle of each block (dB).
    db: Vec<f32>,
    /// Bins of a block.
    width: f32,
}

impl Smooth {
    /// The shape at bin `i` of the capture (dB).
    pub fn at(&self, i: usize) -> f32 {
        let x = ((i as f32 + 0.5) / self.width - 0.5).clamp(0.0, (self.db.len() - 1) as f32);
        let b = (x as usize).min(self.db.len() - 2);
        self.db[b] + (self.db[b + 1] - self.db[b]) * (x - b as f32)
    }
}

fn median(v: &mut [f32]) -> f32 {
    let mid = v.len() / 2;
    *v.select_nth_unstable_by(mid, f32::total_cmp).1
}

impl CaptureShape {
    pub fn new(fft: usize, hops: usize, rate_hz: f64) -> Self {
        CaptureShape { slots: vec![Slot::default(); hops.min(SLOTS)], blocks: (fft / MIN_BINS).min(BLOCKS), min_spread_hz: rate_hz / 4.0 }
    }

    /// Learn from the capture `pw` (dB) of step `hop`, tuned to
    /// `centre_hz`. The shape known so far; None: not known.
    pub fn learn(&mut self, pw: &[f32], hop: usize, centre_hz: f64) -> Option<Smooth> {
        if self.slots.len() < 2 || self.blocks < 4 {
            return None;
        }
        let n = pw.len();
        let at = |b: usize| b * n / self.blocks;
        let mut lv: Vec<f32> = (0..self.blocks).map(|b| median(&mut pw[at(b)..at(b + 1)].to_vec())).collect();
        // The level of the noise: the quarter of the blocks with the least in
        // them, as signals may fill more than half of a capture. The outer
        // blocks are the roll-off, which no step uses.
        let mut inner = lv[1..self.blocks - 1].to_vec();
        let q = inner.len() / 4;
        let noise = *inner.select_nth_unstable_by(q, f32::total_cmp).1;
        lv.iter_mut().for_each(|v| *v -= noise);
        let k = self.slots.len();
        let s = &mut self.slots[hop % k];
        s.looks = (s.looks + 1).min(LOOKS);
        s.centre_hz = centre_hz;
        if s.mean.is_empty() {
            s.mean = lv;
        } else {
            for (m, v) in s.mean.iter_mut().zip(&lv) {
                *m += (v - *m) / s.looks as f32;
            }
        }
        Some(Smooth { db: self.shape()?, width: n as f32 / self.blocks as f32 })
    }

    /// What the steps have in common; None until all were looked at.
    fn shape(&self) -> Option<Vec<f32>> {
        if self.slots.iter().any(|s| s.looks == 0) {
            return None;
        }
        let c = |f: fn(f64, f64) -> f64, from: f64| self.slots.iter().map(|s| s.centre_hz).fold(from, f);
        if c(f64::max, f64::MIN) - c(f64::min, f64::MAX) < self.min_spread_hz {
            return None;
        }
        // A signal only adds power, so the step with the least at a place
        // shows the filter best, however many of the others have a signal
        // there. A place where fewer than two steps are near the noise stays
        // as it is: nothing says what is filter there.
        // A step full of signals does not show its noise well enough: used are
        // the steps that are near the noise at most places, or that look like
        // another step at most places.
        let most = |n: usize| n * 3 >= self.blocks * 2;
        let quiet = |s: &&Slot| {
            let alike = |o: &Slot| most(s.mean.iter().zip(&o.mean).filter(|(a, b)| (*a - *b).abs() < ALIKE_DB).count());
            most(s.mean.iter().filter(|m| m.abs() <= MOST_DB).count()) || self.slots.iter().any(|o| !std::ptr::eq(*s, o) && alike(o))
        };
        let quiet: Vec<&Slot> = self.slots.iter().filter(quiet).collect();
        let least = |b: usize| {
            let v = || quiet.iter().map(|s| s.mean[b]);
            let near = v().filter(|m| m.abs() <= MOST_DB);
            let low = v().fold(f32::MAX, f32::min);
            let agreed = low.abs() <= AGREED_DB && v().filter(|m| m - low < ALIKE_DB).count() >= 2;
            if near.clone().count() >= 2 { Some(near.fold(f32::MAX, f32::min)) } else { agreed.then_some(low) }
        };
        let least: Vec<Option<f32>> = (0..self.blocks).map(least).collect();
        let mut known: Vec<f32> = least.iter().flatten().copied().collect();
        if known.is_empty() {
            return None;
        }
        let mid = median(&mut known);
        Some(least.iter().map(|v| v.map_or(0.0, |v| (v - mid).clamp(-AGREED_DB, AGREED_DB))).collect())
    }
}
