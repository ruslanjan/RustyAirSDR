// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What the taps are told of the engine: a start, a stop, a source that was
//! closed and opened again, and the tuning. All taps are told of a change;
//! a new tap is told how things are, and the others then hear nothing.

use super::*;

impl Worker {
    /// Poll subscribers before consuming file data. The regular service
    /// loop still drains injected wide decodes while a reader catches up.
    pub(super) fn replay_limit(&mut self) -> usize {
        let mut limit = self.buf.len();
        if self.tap_mask.contains(TapMask::IQ) {
            let first = !self.gave;
            let err = pipeline::notify(&mut self.taps, TapMask::IQ, |tap| {
                limit = limit.min(tap.replay_limit(limit, first));
            });
            self.after_dispatch(err);
        }
        limit
    }

    /// Service the decode queue first. A wideband receiver can still be
    /// flushing its last audio after the source has reached EOF.
    pub(super) fn take_injected(&mut self) {
        // Freeze the audio budget before taking decodes. A new stream
        // arriving during dispatch cannot overtake its announcement.
        let pending = self.q.stream_rx.len().min(64);
        let backlog = self.q.inject_rx.len() > INJECT_PER_LOOP;
        for _ in 0..INJECT_PER_LOOP {
            let Ok(d) = self.q.inject_rx.try_recv() else { break };
            self.injected += 1;
            self.deliver_decode(d);
        }
        if backlog {
            return;
        }
        for _ in 0..pending {
            let Ok(a) = self.q.stream_rx.try_recv() else { break };
            if self.tap_mask.contains(TapMask::STREAMS) {
                let err = dispatch(&mut self.taps, &TapEvent::StreamAudio(&a), &mut self.tap_commands);
                self.after_dispatch(err);
            }
        }
    }

    /// Tell the taps what changed, and the new taps what is. The loop calls this between two blocks, and
    /// `step` when an opened source gives its first samples: `Started` comes before that block. A source that is
    /// open but gave nothing yet is not told: it can fail at its first read, again and again.
    pub(super) fn tell_state(&mut self) {
        let open = self.running && self.source.is_some();
        let reading = open && self.gave;
        if reading || !open {
            let reopened = std::mem::take(&mut self.reopened);
            let state = if reading { TapEvent::Started } else { TapEvent::Stopped };
            if reading != self.was_reading || (reading && reopened) {
                self.was_reading = reading;
                self.emit_state(&state);
            } else if reading {
                self.emit_fresh(&state);
            }
        }
        let t = self.tuning();
        if self.last_tuning != Some(t) {
            self.last_tuning = Some(t);
            self.emit_state(&TapEvent::Tuned(&t));
        } else {
            self.emit_fresh(&TapEvent::Tuned(&t));
        }
        self.taps.iter_mut().for_each(|t| t.fresh = false);
    }
    /// An event for the new taps only (they are the last ones of the list).
    fn emit_fresh(&mut self, ev: &TapEvent<'_>) {
        let Some(at) = self.taps.iter().position(|t| t.fresh) else { return };
        let mut new = self.taps.split_off(at);
        let err = dispatch(&mut new, ev, &mut self.tap_commands);
        self.taps.append(&mut new);
        self.after_dispatch(err);
    }
    /// Give an event that does not borrow the worker to the taps.
    pub(super) fn emit_state(&mut self, ev: &TapEvent<'_>) {
        let mut taps = std::mem::take(&mut self.taps);
        let err = dispatch(&mut taps, ev, &mut self.tap_commands);
        self.taps = taps;
        self.after_dispatch(err);
    }
    pub(super) fn after_dispatch(&mut self, err: Option<String>) {
        if let Some(e) = err {
            self.error = Some(e);
            self.taps_changed();
        }
    }
}
