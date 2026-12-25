// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The one sound that the sound card gets while Scan channels play: the
//! playing channels and the second mode (or the first, for a rest that
//! still waits when the channels stop), added up.
//!
//! The receivers cut their sound into different pieces: FM gives some in
//! each block, a digital voice 60 ms at once, and two of them seldom in the
//! same block. So the sound waits here, and each source has the place where
//! its next piece goes. After each block of signal the sound card gets the
//! sound of that time and no more: then no source is played after another,
//! and the card gets one second of sound for each second of signal.

use super::*;
use crate::audio::Frame;

/// Most sound of a radio that waits, seconds: a longer piece is cut.
const LONGEST: f64 = 1.0;

/// The sound that waits for its time.
#[derive(Default)]
pub(super) struct OutMix {
    frames: Vec<Frame>,
    /// Where the next piece of the first or the second mode goes.
    main: usize,
    /// The part of a frame that the last blocks did not play.
    part: f64,
}

/// Add `b` to `mix` from the place `at`, which moves to the end of it.
fn add_at(mix: &mut Vec<Frame>, at: &mut usize, b: &[Frame]) {
    let end = *at + b.len();
    if mix.len() < end {
        mix.resize(end, [0.0; 2]);
    }
    for (m, x) in mix[*at..end].iter_mut().zip(b) {
        m[0] += x[0];
        m[1] += x[1];
    }
    *at = end;
}

impl OutMix {
    /// A piece of sound of a Scan channel; `at` is the channel's place.
    pub(super) fn add(&mut self, at: &mut usize, b: &[Frame]) {
        add_at(&mut self.frames, at, b);
    }

    /// A piece of sound of the first or the second mode.
    pub(super) fn add_main(&mut self, b: &[Frame]) {
        add_at(&mut self.frames, &mut self.main, b);
    }

    pub(super) fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }
}

impl Worker {
    /// True while the sound goes through the mix.
    pub(super) fn mixes(&self) -> bool {
        self.listen_plays() || !self.mix.is_empty()
    }

    /// After each block of `n` samples of signal: the sound of that time to the sound card.
    pub(super) fn mix_step(&mut self, n: usize) {
        if self.mix.is_empty() {
            return;
        }
        let Some((dev, _)) = self.audio.as_ref() else {
            return self.clear_mix();
        };
        // as the resamplers: with the clock correction of a radio
        let rate = f64::from(dev.rate());
        let due = self.mix.part + n as f64 / self.rate * rate / dev.feed.trim();
        self.mix.part = due.fract();
        let _ = self.play_mix(due as usize, false);
        let live = self.source.as_ref().is_some_and(|s| s.is_realtime());
        let most = (rate * LONGEST) as usize;
        if live && self.mix.frames.len() > most {
            self.mix.frames.truncate(most);
            self.move_places(|at| at.min(most));
            self.shared.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// The end of the input: all that waits (`whole`: as `push_frames`).
    pub(super) fn mix_flush(&mut self) -> Flow {
        self.play_mix(usize::MAX, true)
    }

    fn play_mix(&mut self, most: usize, whole: bool) -> Flow {
        let n = self.mix.frames.len().min(most);
        if n == 0 {
            return Flow::Go;
        }
        let mut frames = std::mem::take(&mut self.audio_frames);
        frames.clear();
        // Keep the floating-point sum. The device limits it after volume.
        frames.extend(self.mix.frames.drain(..n));
        self.move_places(|at| at.saturating_sub(n));
        if let Some(c) = self.cleanup.as_mut() {
            c.process(frames.as_flattened_mut());
        }
        let flow = self.push_frames(&frames, whole);
        self.audio_frames = frames;
        flow
    }

    fn move_places(&mut self, f: impl Fn(usize) -> usize) {
        self.mix.main = f(self.mix.main);
        for c in &mut self.listen {
            c.at = f(c.at);
        }
    }

    /// Another input or sound card, or a stop: what waits is not played.
    pub(super) fn clear_mix(&mut self) {
        self.mix = OutMix::default();
        for c in &mut self.listen {
            c.at = 0;
            c.rs = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_source_goes_on_where_it_ended() {
        let mut m = OutMix::default();
        let mut at = 0;
        m.add(&mut at, &[[0.5, 0.5], [0.5, 0.5]]);
        m.add_main(&[[0.7, -0.2]]);
        m.add_main(&[[0.1, 0.1], [0.2, 0.2]]);
        assert_eq!((at, m.main), (2, 3));
        assert_eq!(m.frames, vec![[1.2, 0.3], [0.6, 0.6], [0.2, 0.2]]);
    }
}
