// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Project merged call observations onto a common time axis. No UI or audio IO.
use super::Call;
use std::time::SystemTime;

/// What the receiver observed for a call. Voice frames alone do not
/// guarantee that a decoder produced a playable clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reception {
    Signalling,
    Voice,
    Replay,
    Encrypted,
}

impl Call {
    pub fn reception(&self, replay: bool) -> Reception {
        if self.encrypted {
            Reception::Encrypted
        } else if replay {
            Reception::Replay
        } else if self.voice_seen {
            Reception::Voice
        } else {
            Reception::Signalling
        }
    }
}

pub struct Axis {
    pub start: SystemTime,
    pub span: f64,
}

fn elapsed(start: SystemTime, t: SystemTime) -> f64 {
    t.duration_since(start).unwrap_or_default().as_secs_f64()
}

impl Axis {
    pub fn of(calls: &[&Call]) -> Option<Self> {
        let start = calls.iter().map(|c| c.start).min()?;
        let span = calls
            .iter()
            .map(|c| elapsed(start, c.start) + c.length_s().unwrap_or(0.0))
            .fold(1.0, f64::max);
        Some(Self { start, span })
    }

    pub fn interval(&self, c: &Call) -> (f32, Option<f32>) {
        let at = elapsed(self.start, c.start);
        (
            (at / self.span) as f32,
            c.length_s()
                .map(|seconds| ((at + seconds) / self.span).min(1.) as f32),
        )
    }
}

/// A sampled waveform, never scan an entire recording on the display thread.
/// At most 32 evenly spaced samples in each of 96 columns.
pub fn amplitude(pcm: &[i16], columns: usize) -> Vec<f32> {
    let n = columns.min(96).min(pcm.len());
    let mut levels: Vec<_> = (0..n)
        .map(|i| {
            // Keep long recordings safe on 32-bit targets.
            let at = |k| (pcm.len() / n) * k + (pcm.len() % n) * k / n;
            let slice = &pcm[at(i)..at(i + 1)];
            slice
                .iter()
                .step_by(slice.len().div_ceil(32))
                .map(|v| v.unsigned_abs())
                .max()
                .unwrap_or(0) as f32
        })
        .collect();
    let peak = levels.iter().copied().fold(1.0, f32::max);
    levels.iter_mut().for_each(|x| *x /= peak);
    levels
}
