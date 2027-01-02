// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Sound to the taps and the sound card. A radio never waits for the
//! device: the clock correction of `crate::audio` holds the ring at its
//! target. A file loses no sound: it waits for the device, and the engine
//! answers commands during that wait. While Scan channels play, their sound
//! and that of the second mode go to the card as one (mix.rs).

use super::*;
use crate::audio::Wait;
use rusty_air_sdr_core::AudioBlock;

/// The engine looks at the ring this often while a file waits for it.
const WAIT_SLICE: Duration = Duration::from_millis(2);

impl Worker {
    /// Send a block of sound to the taps and the speakers.
    pub(super) fn play_audio(&mut self, a: &AudioBlock) {
        self.audio_taps(a);
        let _ = self.audio_out(a, false);
    }

    /// The last sound of a file (a receiver's flush): all of it to the taps,
    /// and all of it to the speakers, however long it is.
    pub(super) fn play_tail(&mut self, a: &AudioBlock) -> Flow {
        self.audio_taps(a);
        self.audio_out(a, true)
    }

    /// Take the first mode's sound out of `out` when something else plays in
    /// its place. While Scan channels play, the taps (the recorder, the call
    /// recorder, the network) still need it: the caller gives them what this
    /// returns, after the calls' own sound. A second mode that plays goes to
    /// the taps itself, so then nothing is returned: they must not get two
    /// sounds mixed up in one stream.
    pub(super) fn take_replaced_audio(&self, out: &mut RxOutput) -> Option<AudioBlock> {
        if self.second_plays() {
            out.audio = None;
            None
        } else if self.listen_plays() {
            out.audio.take()
        } else {
            None
        }
    }

    pub(super) fn audio_taps(&mut self, a: &AudioBlock) {
        if self.tap_mask.contains(TapMask::AUDIO) {
            let mut taps = std::mem::take(&mut self.taps);
            let err = dispatch(&mut taps, &TapEvent::Audio(a), &mut self.tap_commands);
            self.taps = taps;
            self.after_dispatch(err);
        }
    }

    /// Resample a block for the sound card and queue it (`push_frames`);
    /// while channels play it goes into their mix (mix.rs).
    fn audio_out(&mut self, a: &AudioBlock, whole: bool) -> Flow {
        let Some((dev, rs)) = self.audio.as_mut() else {
            return Flow::Go;
        };
        // the clock correction of a radio: a small change of the ratio
        rs.set_trim(dev.feed.trim());
        let mut frames = std::mem::take(&mut self.audio_frames);
        frames.clear();
        rs.process(a, &mut frames);
        if self.mixes() {
            self.mix.add_main(&frames);
            self.audio_frames = frames;
            return Flow::Go;
        }
        if let Some(c) = self.cleanup.as_mut() {
            c.process(frames.as_flattened_mut());
        }
        let flow = self.push_frames(&frames, whole);
        self.audio_frames = frames;
        flow
    }

    /// Queue frames for the sound card: a radio never waits, a file's
    /// frames with no room wait for `drain_audio`. With `whole` (the end of
    /// a file) a file waits for the card between pieces, so a block longer
    /// than the ring and its backlog loses nothing.
    pub(super) fn push_frames(&mut self, frames: &[[f32; 2]], whole: bool) -> Flow {
        let live = self.source.as_ref().is_none_or(|s| s.is_realtime());
        let unpaced = self.cfg.unpaced;
        let Some((dev, _)) = self.audio.as_mut() else {
            return Flow::Go;
        };
        if live {
            let rate = f64::from(dev.rate());
            let frames = self.bridge.play(frames, rate, || dev.feed.missing());
            if !dev.feed.push_live(frames) {
                self.audio_dropped = self.audio_dropped.saturating_add(1);
            }
            return Flow::Go;
        }
        let piece = if whole && !unpaced {
            dev.feed.capacity().max(1)
        } else {
            frames.len().max(1)
        };
        for part in frames.chunks(piece) {
            let Some((dev, _)) = self.audio.as_mut() else {
                return Flow::Go;
            };
            let ok = if unpaced {
                dev.feed.push_plain(part)
            } else {
                // the frames with no room wait for `drain_audio`
                dev.feed.push_file(part)
            };
            if !ok {
                self.audio_dropped = self.audio_dropped.saturating_add(1);
            }
            if whole && self.audio_waits() {
                if let Flow::Quit = self.drain_audio() {
                    return Flow::Quit;
                }
                if !self.running || self.source.is_none() {
                    return Flow::Go;
                }
            }
        }
        Flow::Go
    }

    /// True when sound of a file waits for room in the ring.
    pub(super) fn audio_waits(&self) -> bool {
        self.audio
            .as_ref()
            .is_some_and(|(d, _)| d.feed.backlog() > 0)
    }

    /// Wait until the sound card has taken the sound of a file that waits
    /// (at most `AUDIO_WAIT_MAX`), and handle the commands that arrive
    /// meanwhile. A stalled device drops the sound, as for a radio.
    pub(super) fn drain_audio(&mut self) -> Flow {
        let t0 = Instant::now();
        loop {
            let Some((dev, _)) = self.audio.as_mut() else {
                return Flow::Go;
            };
            match dev.feed.wait_step(t0.elapsed(), AUDIO_WAIT_MAX) {
                Wait::Done => return Flow::Go,
                Wait::GaveUp => {
                    self.audio_dropped = self.audio_dropped.saturating_add(1);
                    return Flow::Go;
                }
                Wait::Again => {}
            }
            if self.dirty {
                self.publish(); // the answer to a command does not wait for the device
            }
            match self.cmd_rx.recv_timeout(WAIT_SLICE) {
                Ok(c) => {
                    if let Flow::Quit = self.user_command(c) {
                        return Flow::Quit;
                    }
                    if !self.running || self.source.is_none() {
                        self.forget_audio_backlog();
                        return Flow::Go;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Flow::Quit,
            }
        }
    }

    /// The source stopped or changed: its sound that waits is not played.
    pub(super) fn forget_audio_backlog(&mut self) {
        if let Some((dev, _)) = self.audio.as_mut() {
            dev.feed.clear_backlog();
        }
    }
}
