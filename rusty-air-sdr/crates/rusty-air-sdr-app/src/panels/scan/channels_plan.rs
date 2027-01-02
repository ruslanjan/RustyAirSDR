// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Reconcile receiver and recording requests without drawing a frame.

use super::super::channels_rec::{ChannelRecorder, scan_recordings_dir};
use rusty_air_sdr_core::ModeId;
use rusty_air_sdr_engine::{ListenSpec, MAX_LISTEN};
use rusty_air_sdr_scan::channels::ChannelSet;
use std::collections::HashMap;
use std::time::Instant;

/// One line under the cards.
pub(super) struct Line {
    pub(super) freq_hz: f64,
    /// A problem (not the name of a saved file).
    pub(super) bad: bool,
    pub(super) text: String,
}

/// The most lines under the cards.
pub(super) const LINES: usize = 4;
const OUTSIDE: &str = "Recording stopped because the channel is outside the received band.";

struct Closing {
    freq_hz: f64,
    recorder: ChannelRecorder,
    outside: bool,
}

struct Active {
    freq_hz: f64,
    recorder: ChannelRecorder,
    keep: bool,
    generation: u64,
}

#[derive(Default)]
pub(super) struct RecorderBank {
    active: HashMap<u32, Active>,
    closing: Vec<Closing>,
    generation: u64,
}

impl RecorderBank {
    /// Show a line in place of the one of the same frequency. Lines of other frequencies stay.
    pub(super) fn tell(lines: &mut Vec<Line>, freq_hz: f64, bad: bool, text: &str) {
        lines.retain(|l| l.freq_hz != freq_hz);
        lines.push(Line { freq_hz, bad, text: format!("{:.5} MHz: {text}", freq_hz / 1e6) });
        if lines.len() > LINES {
            // the oldest saved file goes first, a problem only when there is nothing else
            let i = lines.iter().position(|l| !l.bad).unwrap_or(0);
            lines.remove(i);
        }
    }

    /// Poll finished threads even if the last card disappeared.
    pub(super) fn sync(&mut self, set: &mut ChannelSet, span_known: bool, lines: &mut Vec<Line>) {
        for (&id, r) in &self.active {
            if r.recorder.done() && let Some(c) = set.find_mut(id) {
                c.recording = false;
            }
        }
        // Leave armed switches alone until the source knows its band.
        let mut outside = Vec::new();
        let mut start = Vec::new();
        for c in set.channels().iter().filter(|c| c.recording) {
            if span_known && !set.in_span(c.freq_hz, c.bandwidth_hz) {
                outside.push((c.id, c.freq_hz));
            } else if let Some(active) = self.active.get_mut(&c.id) {
                active.keep = true;
            } else {
                start.push((c.id, c.freq_hz, c.mode.clone()));
            }
        }
        for &(id, f) in &outside {
            if let Some(c) = set.find_mut(id) {
                c.recording = false;
            }
            Self::tell(lines, f, true, OUTSIDE);
        }
        // Only move the writers that are stopping. A returning channel starts a new WAV.
        for (id, mut r) in self.active.extract_if(|_, r| !std::mem::take(&mut r.keep)) {
            r.recorder.stop();
            self.closing.push(Closing {
                freq_hz: r.freq_hz,
                recorder: r.recorder,
                outside: outside.iter().any(|c| c.0 == id),
            });
        }
        for item in self.closing.extract_if(.., |item| item.recorder.done()) {
            let (bad, text) = match item.recorder.result() {
                Ok(t) => (false, t),
                Err(t) => (true, t),
            };
            let text = if item.outside { format!("{OUTSIDE} {text}") } else { text };
            Self::tell(lines, item.freq_hz, bad || item.outside, &text);
        }
        for (id, f, mode) in start {
            if self.active.contains_key(&id) {
                continue;
            }
            match ChannelRecorder::start(&scan_recordings_dir(), f, &mode) {
                Ok(recorder) => {
                    lines.retain(|l| l.bad && l.freq_hz != f);
                    self.insert(id, f, recorder);
                }
                Err(e) => {
                    Self::tell(lines, f, true, &format!("Cannot record: {e}"));
                    if let Some(c) = set.find_mut(id) {
                        c.recording = false;
                    }
                }
            }
        }
    }

    pub(super) fn recording(&self, running: bool) -> bool {
        (running && !self.active.is_empty()) || self.closing.iter().any(|item| !item.recorder.done())
    }

    pub(super) fn exit_wait(&mut self, end: Instant) {
        self.closing.iter_mut().for_each(|item| item.recorder.finish_by(end));
    }

    pub(super) fn insert(&mut self, id: u32, freq_hz: f64, recorder: ChannelRecorder) {
        // A stop command can be rejected just before the user starts a replacement.
        // Its new sender must reach the engine even if every other setting matches.
        self.generation = self.generation.wrapping_add(1);
        self.active.insert(id, Active { freq_hz, recorder, keep: false, generation: self.generation });
    }
}

type ListenKey = (u32, ModeId, i64, bool, Option<u64>);

#[derive(Default)]
pub(super) struct ListenPlan {
    sent: Vec<ListenKey>,
}

impl ListenPlan {
    /// A stable frame compares borrowed data and leaves all queues untouched.
    /// A rejected command must be retried on the next tick.
    pub(super) fn update(&mut self, set: &ChannelSet, bank: &RecorderBank, submit: impl FnOnce(Vec<ListenSpec>) -> bool) {
        let desired = || set.channels().iter()
            .filter(|c| set.in_span(c.freq_hz, c.bandwidth_hz))
            .filter_map(|c| {
                let mode = rusty_air_sdr_modes::registry::lookup(&c.mode)?.info.id;
                let recorder = bank.active.get(&c.id);
                let key = (c.id, mode, c.freq_hz.round() as i64, set.audible(c.id), recorder.map(|r| r.generation));
                Some((key, c.freq_hz, recorder))
            })
            .take(MAX_LISTEN);
        if desired().map(|(key, ..)| key).eq(self.sent.iter().copied()) {
            return;
        }
        let mut keys = Vec::new();
        let specs = desired().map(|(key, freq, recorder)| {
            keys.push(key);
            ListenSpec {
                id: key.0,
                mode: key.1,
                freq,
                play: key.3,
                audio_out: recorder.map(|r| r.recorder.sender()),
            }
        }).collect();
        if submit(specs) {
            self.sent = keys;
        }
    }
}
