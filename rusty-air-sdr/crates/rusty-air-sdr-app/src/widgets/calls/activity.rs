// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Project merged call observations onto a common time axis. No UI or audio IO.
use super::Call;
use std::time::SystemTime;

pub(super) const PAGE: usize = 8;

pub(super) struct Axis {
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
pub(super) fn amplitude(pcm: &[i16], columns: usize) -> Vec<f32> {
    let n = columns.min(96).min(pcm.len());
    let mut levels: Vec<_> = (0..n)
        .map(|i| {
            let slice = &pcm[i * pcm.len() / n..(i + 1) * pcm.len() / n];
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::calls::CallsPanel;
    use rusty_air_sdr_core::{Decode, ModeId};
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn timeline_aligns_calls_in_any_order_and_leaves_missing_durations_unknown() {
        let mut calls = CallsPanel::default();
        let call = |id: u32| Decode::new(ModeId("tetra"), "event").field("call_id", id);
        let mut grant = call(1).field("type", "grant").field("channel", 12);
        grant.time = UNIX_EPOCH;
        let mut voice = call(2).field("voice", "on");
        voice.time = UNIX_EPOCH + Duration::from_secs(3);
        let mut end = call(2).field("duration_s", "1.0");
        end.time = UNIX_EPOCH + Duration::from_secs(4);
        calls.push(&[grant, voice, end]);
        let rows = [calls.find(2).unwrap(), calls.find(1).unwrap()];
        let axis = Axis::of(&rows).unwrap();
        assert_eq!(axis.interval(rows[0]), (0.75, Some(1.0)));
        assert_eq!(axis.interval(rows[1]), (0.0, None));
        assert!(Axis::of(&[]).is_none());
    }

    #[test]
    fn mixed_receivers_do_not_put_other_modes_on_the_tetra_timeline() {
        let mut calls = CallsPanel::default();
        calls.show_mode(ModeId("tetra"));
        calls.scope(true, Some(ModeId("tetra")), 390e6);
        for mode in ["dmr", "tetra"] {
            calls.push(&[Decode::new(ModeId(mode), "call").field("talkgroup", 11)]);
        }
        assert_eq!(calls.visible().len(), 2);
        calls.timeline = true;
        assert_eq!(calls.visible(), [2]);
        calls.clear();
        calls.timeline = false;
        assert_eq!(calls.visible(), [1]);
    }

    #[test]
    fn waveform_handles_short_and_silent_audio_with_bounded_work() {
        assert_eq!(
            amplitude(&[0, -123, i16::MIN], 100),
            vec![0., 123. / 32768., 1.]
        );
        assert_eq!(amplitude(&[0; 10000], 200), vec![0.; 96]);
        assert!(amplitude(&[], 80).is_empty());
    }
}
