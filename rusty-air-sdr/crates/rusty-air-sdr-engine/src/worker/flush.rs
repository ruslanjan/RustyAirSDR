// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The end of the input: every receiver gives what it still holds back.

use super::*;

impl Worker {
    /// The input ended: take what every receiver still holds back (the
    /// decodes, and the sound of a call that was on the air at the end).
    /// The taps get all of it; a paced file waits until the sound card has it.
    pub(super) fn flush_receivers(&mut self) -> Flow {
        let steps: [fn(&mut Worker) -> Flow; 3] = [
            Worker::flush_receiver,
            Worker::second_flush,
            Worker::listen_flush,
        ];
        for f in steps {
            if let Flow::Quit = f(self) {
                return Flow::Quit;
            }
            if !self.running || self.source.is_none() {
                return Flow::Go;
            }
        }
        if self.audio_waits() {
            return self.drain_audio();
        }
        Flow::Go
    }
    fn flush_receiver(&mut self) -> Flow {
        let Some(p) = self.pipeline.as_mut() else {
            return Flow::Go;
        };
        let rx = &mut p.rx;
        match catch_unwind(AssertUnwindSafe(|| (rx.flush(), rx.status()))) {
            Ok((mut out, status)) => {
                self.status = status;
                self.status_stale = false;
                // as in `step`: a second mode or a channel plays in its place
                let replaced = self.take_replaced_audio(&mut out);
                let audio = out.audio.take();
                self.deliver(&mut out); // decodes, then each call's own sound
                if let Some(a) = replaced {
                    self.audio_taps(&a);
                }
                if let Some(a) = audio {
                    return self.play_tail(&a);
                }
            }
            Err(e) => {
                self.error = Some(format!(
                    "receiver {} failed in flush ({})",
                    registry::name(self.mode),
                    panic_text(e.as_ref())
                ));
            }
        }
        Flow::Go
    }
}
