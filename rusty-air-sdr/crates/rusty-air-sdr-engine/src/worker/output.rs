// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Which sound output is open: it opens when the receiver plays, and again when it is gone (a headset or a USB output
//! pulled out; Android closes the stream of the default output when the sound moves to another device). While the default
//! output plays in the place of the chosen one, the chosen one opens beside it: it can be there and still not open.

use super::*;

/// Least time between two opens of an output that is gone, or that does not come back.
const REOPEN_EVERY: Duration = Duration::from_secs(2);
/// The longest time between two tries of an output that does not come back.
const REOPEN_MAX: Duration = Duration::from_secs(30);
/// Deadline for reporting a slow open. Only non-realtime input can wait for it.
const OPEN_WAIT: Duration = Duration::from_secs(5);

/// An output that opens on a thread of its own: since when, and where its result comes. Without a reader of the result
/// (another output was chosen meanwhile) the output closes again.
pub(super) type Opening = (Instant, ChanRx<std::result::Result<AudioOut, String>>);

const TOO_LONG: &str = "the audio device did not open";

/// The time to the next try after `fails` failed ones: 2, 4, 8 ... 30 s.
fn reopen_wait(fails: u32) -> Duration {
    (REOPEN_EVERY * (1 << fails.saturating_sub(1).min(4))).min(REOPEN_MAX)
}

impl Worker {
    pub(super) fn ensure_audio(&mut self) {
        let audio = self.mode_info().is_some_and(|i| i.audio);
        if !self.cfg.audio || !audio {
            return;
        }
        if self.audio.as_ref().is_some_and(|(a, _)| a.lost.load(Ordering::Relaxed)) {
            self.audio = None;
            self.clear_mix();
            self.audio_gone = true;
        }
        // A switch from radio to file can inherit an outstanding first open.
        // Give a file only the remainder of the original deadline.
        let live = self.source.as_ref().is_some_and(|s| s.is_realtime());
        let wait = match &self.audio_opening {
            Some((at, _)) if !live && self.audio.is_none() && !self.audio_gone => OPEN_WAIT.saturating_sub(at.elapsed()),
            _ => Duration::ZERO,
        };
        if !self.opened_audio(wait) {
            let late = self.audio_opening.as_ref().is_some_and(|(t, _)| t.elapsed() >= OPEN_WAIT);
            if late && self.audio.is_none() && self.audio_error.is_none() {
                self.audio_failed(TOO_LONG);
            }
            return;
        }
        let back = self.audio.as_ref().is_some_and(|(a, _)| a.fallback && a.back.load(Ordering::Relaxed));
        let again = (self.audio_gone || back) && self.audio_at.is_none_or(|t| t.elapsed() >= reopen_wait(self.audio_fails));
        if self.audio_tried && !again {
            return;
        }
        if !self.audio_tried {
            // the user asked for it (a start, another mode or output)
            self.audio_fails = 0;
        }
        let asked = !std::mem::replace(&mut self.audio_tried, true);
        self.open_audio();
        // A radio keeps filling its IQ queue while a driver opens. Poll the
        // result between blocks, just like a reconnect. Taps keep receiving
        // audio immediately. Files can wait here to preserve the first words.
        if asked && !live && !self.audio_gone && !self.opened_audio(OPEN_WAIT) {
            // it can still open: then it plays
            self.audio_failed(TOO_LONG);
        }
    }

    /// Opens the output on a thread of its own: a driver can take seconds, and a radio does not wait.
    fn open_audio(&mut self) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        let (open, dev, ctl) = (self.f.open_audio.clone(), self.audio_device.clone(), self.audio_ctl.clone());
        let failed = tx.clone();
        let spawned = std::thread::Builder::new().name("rusty-air-sdr-audio-open".into()).spawn(move || {
            let _ = tx.send(open(&dev, ctl));
        });
        if let Err(e) = spawned {
            let _ = failed.send(Err(format!("cannot start the audio thread: {e}")));
        }
        self.audio_opening = Some((Instant::now(), rx));
    }

    /// Takes the result of the open that runs, waiting `wait` for it; false while it still runs.
    fn opened_audio(&mut self, wait: Duration) -> bool {
        let Some((_, rx)) = &self.audio_opening else {
            return true;
        };
        let res = match rx.recv_timeout(wait) {
            Ok(r) => r,
            Err(RecvTimeoutError::Timeout) => return false,
            Err(RecvTimeoutError::Disconnected) => Err("the audio thread stopped".into()),
        };
        self.audio_opening = None;
        self.audio_at = Some(Instant::now());
        match res {
            Ok(a) => {
                let rs = AudioResampler::new(a.rate());
                self.make_cleanup(a.rate());
                // the sound that waits, and the channels' resamplers, are at the rate of the output of before
                self.clear_mix();
                self.audio = Some((a, rs));
                self.audio_error = None;
                self.audio_tried = true;
                self.audio_gone = false;
                self.audio_fails = 0;
                self.dirty = true;
            }
            Err(e) => {
                // a lost output stays lost: the tries go on
                self.audio_fails += 1;
                self.audio_failed(&e);
            }
        }
        true
    }

    fn audio_failed(&mut self, e: &str) {
        let e = format!("audio: {e}");
        if self.audio.is_some() {
            log::warn!("{e}; the output of before plays on");
            return;
        }
        if self.audio_error.as_ref() != Some(&e) {
            log::warn!("{e}");
        }
        self.audio_error = Some(e);
        self.dirty = true;
    }

    /// Another sound output: it opens when the receiver next plays.
    pub(super) fn set_audio_device(&mut self, d: String) {
        if d != self.audio_device {
            self.audio_device = d;
            // one that hangs in its driver does not keep this one waiting
            self.audio_opening = None;
            // close the old output first: some drivers open one stream at a time
            self.audio = None;
            self.clear_mix();
            self.audio_tried = false;
            self.audio_error = None;
            self.dirty = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::reopen_wait;

    #[test]
    fn the_tries_of_a_lost_output_get_seldom() {
        let s: Vec<u64> = (0..8).map(|n| reopen_wait(n).as_secs()).collect();
        assert_eq!(s, [2, 2, 4, 8, 16, 30, 30, 30]);
        assert_eq!(reopen_wait(u32::MAX).as_secs(), 30);
    }
}
