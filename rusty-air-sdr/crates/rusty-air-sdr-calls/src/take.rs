// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Which decodes of a frame are of the calls before a stop or a retune, and which of the calls after it; the time that
//! passes for a call on the air; and which grants are of one call.

use super::{CHANNEL_KEYS, Call, CallHistory, End, REJOIN, REJOIN_NO_ID, RETUNE_HZ, SLOT_KEYS, field, get, known};
use rusty_air_sdr_core::{Decode, ModeId};
use std::time::{Duration, SystemTime};

impl Call {
    /// The length, seconds: the receiver's own; on the air the time until now; when the end did not come (a silence,
    /// a stop, a retune) that of the sound the recorder got. None: not known, also for a call on another channel.
    pub fn length_s(&self) -> Option<f64> {
        if self.elsewhere() {
            return None;
        }
        self.duration_s.or_else(|| match self.active {
            true => Some(self.last.duration_since(self.start).map_or(0.0, |d| d.as_secs_f64()).max(self.live_s)),
            false => (self.sound_s > 0.0).then_some(self.sound_s),
        })
    }
}

impl CallHistory {
    /// The decodes of a frame, and what the receiver listens to at its end. What came at a stop, and the ends of calls
    /// that came with a new frequency (the receiver gives them before it leaves), are of the calls of before.
    pub fn take(&mut self, d: &[Decode], running: bool, mode: Option<ModeId>, tuned_hz: f64) {
        let left = |t: (Option<ModeId>, f64)| t.0 == mode && (t.1 - tuned_hz).abs() > retune_hz(mode);
        let before = match running {
            false => d.len(),
            true if self.tuned.is_some_and(left) => ends_before(d),
            true => 0,
        };
        self.push(&d[..before]);
        self.scope(running, mode, tuned_hz);
        self.push(&d[before..]);
    }

    /// End the calls that have been silent, and count the others; `now` is the wall clock.
    pub fn tick(&mut self, now: SystemTime) {
        if let Some(d) = &self.desk {
            let d = d.lock();
            for c in self.calls.iter_mut().filter(|c| c.duration_s.is_none()) {
                // The final file may be shorter than the buffer. Keep its duration after eviction.
                if let Some(t) = d.tapes.get(&c.id) {
                    let seconds = t.saved.as_ref().map_or(t.secs.max(c.sound_s), |(_, secs)| *secs);
                    if c.sound_s != seconds {
                        self.view.take_if(|v| v.sort == super::Sort::Longest);
                        c.sound_s = seconds;
                    }
                }
            }
        }
        for c in self.calls.iter_mut().filter(|c| c.active) {
            if now.duration_since(c.last).is_ok_and(|d| d > c.idle_after()) {
                c.active = false;
                self.view = None;
            } else {
                let seconds = now.duration_since(c.start).map_or(0.0, |d| d.as_secs_f64());
                if c.live_s != seconds {
                    self.view.take_if(|v| v.sort == super::Sort::Longest);
                    c.live_s = seconds;
                }
            }
        }
        for c in self.calls.iter_mut().filter(|c| !c.active) {
            c.playing = false;
        }
        self.tick_listen(now);
    }
}

/// The grant `d`, which came `gap` after the last one and after a stop or a retune, is of the call `c`, of which only
/// grants came: the same two ends on the same channel. Without a call identifier only a short time ties the two.
pub(super) fn goes_on(c: &Call, d: &Decode, from: &str, to: &str, call_id: &str, gap: Duration) -> bool {
    let slot = field(d, &SLOT_KEYS).map_or("", |f| f.1);
    let channel = CHANNEL_KEYS.iter().find_map(|k| get(d, k)).unwrap_or("");
    let hz = get(d, "freq_hz").and_then(|v| v.parse::<f64>().ok()).filter(|f| f.is_finite() && *f > 0.0);
    let short = gap <= REJOIN_NO_ID;
    // P25 phase 1 names the source in the first grant only
    let source = if known(&c.from) && known(from) { c.from == from } else { short || known(&c.from) == known(from) };
    c.elsewhere()
        && c.end == End::Open
        && (short || (known(call_id) && gap <= REJOIN))
        && c.call_id == call_id
        && c.channel == channel
        && c.channel_hz.zip(hz).is_none_or(|(a, b)| (a - b).abs() < 1.0)
        && c.slot == slot
        && c.to == to
        && source
}

/// How many of the decodes, up to the last end of a call of before. The first end of each slot can be of such a call;
/// a second one is of a call that began in this frame.
fn ends_before(d: &[Decode]) -> usize {
    let (mut slots, mut n) = (Vec::new(), 0);
    // Another receiver's end says nothing about when the main receiver retuned.
    for (i, d) in d.iter().enumerate().filter(|(_, d)| get(d, "duration_s").is_some() && get(d, "wide_freq_hz").is_none()) {
        let slot = (d.mode, field(d, &SLOT_KEYS).map(|f| f.1));
        if !slots.contains(&slot) {
            slots.push(slot);
            n = i + 1;
        }
    }
    n
}

/// Keep a voice call and its trailing end event in the same session for exactly
/// the corrections the engine allows. Other modes can carry secondary calls.
pub(super) fn retune_hz(mode: Option<ModeId>) -> f64 {
    mode.filter(|&id| rusty_air_sdr_modes::outputs::of(id).calls)
        .and_then(rusty_air_sdr_modes::registry::info)
        .map_or(RETUNE_HZ, rusty_air_sdr_engine::same_signal_hz)
}
