// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The voice of every timeslot, for recording: the receiver plays one timeslot ([`Voice`] in `voice`), but calls on
//! the other timeslots of the carrier can be on the air at the same time. Each timeslot has a voice path of its own
//! here, whose sound goes to [`RxOutput::streams`] under its timeslot number ("1" to "4"), the way the call decodes
//! name it (`timeslot`), so that the app can save each call. A call that is not played is told in the decodes as
//! "not played", with its call identifier, so that the Calls tab lists it with its timeslot.

use super::rx::TetraReceiver;
use super::voice::{CallEncryption, Slot, Voice, VoiceEvent};
use rusty_air_sdr_core::codec::StreamAudio;
use rusty_air_sdr_core::{Decode, RxOutput};

/// The voice paths of the four timeslots.
pub struct SlotVoices {
    voice: [Voice; 4],
    call: [Option<i32>; 4],
}

impl Default for SlotVoices {
    fn default() -> Self {
        let voice = std::array::from_fn(|i| {
            let mut v = Voice::default();
            v.want_tn = i + 1;
            v
        });
        SlotVoices { voice, call: [None; 4] }
    }
}

impl SlotVoices {
    /// The timeslots whose voice is followed now.
    pub fn followed(&self, tn: usize) -> bool {
        tn >= 1 && self.voice.get(tn - 1).is_some_and(|v| v.timeslot() == tn)
    }

    /// The sound of `seconds` of input of each timeslot.
    pub fn take_audio(&mut self, seconds: f64, out: &mut RxOutput) {
        for (i, v) in self.voice.iter_mut().enumerate() {
            if let Some(block) = v.take_audio(seconds) {
                out.streams.push(StreamAudio { stream: (i + 1).to_string(), block });
            }
        }
    }

    /// The end of the input.
    pub fn flush(&mut self, out: &mut RxOutput) -> Vec<VoiceEvent> {
        let mut ev = Vec::new();
        for (i, v) in self.voice.iter_mut().enumerate() {
            let (e, a) = v.flush();
            ev.extend(e);
            if let Some(block) = a {
                out.streams.push(StreamAudio { stream: (i + 1).to_string(), block });
            }
        }
        ev
    }
}

impl TetraReceiver {
    /// One frame of timeslot `tn` for its own voice path (see `Voice::frame`).
    pub(super) fn slot_frame(&mut self, tn: usize, speech: i64, slot: Slot, enc: CallEncryption, scr: u32, now: f64) {
        let unknown = self.voice.play_unknown;
        let Some(v) = tn.checked_sub(1).and_then(|i| self.slots.voice.get_mut(i)) else { return };
        v.play_unknown = unknown;
        if let Some(e) = v.frame(tn, speech, slot, enc, scr, now) {
            self.slot_event(e, now);
        }
    }

    /// After each block: the timeslots that went quiet.
    pub(super) fn slots_end_of_block(&mut self, now: f64) {
        let played = self.voice.end_of_block(now);
        let ends = self.slots.voice.each_mut().map(|v| v.end_of_block(now));
        self.voice_ends(played, ends.into_iter().flatten(), now);
    }

    /// The end of the input.
    pub(super) fn slots_flush(&mut self, out: &mut RxOutput) {
        let (played, audio) = self.voice.flush();
        out.audio = audio;
        let ends = self.slots.flush(out);
        self.voice_ends(played, ends.into_iter(), f64::MAX);
    }

    /// Both paths reset their timeslot before returning the end event. Match the
    /// events themselves, keeping the full slot length even when Listen joined late.
    fn voice_ends(&mut self, mut played: Option<VoiceEvent>, ends: impl Iterator<Item = VoiceEvent>, now: f64) {
        for e in ends {
            if let VoiceEvent::End { tn, .. } = e
                && matches!(played, Some(VoiceEvent::End { tn: p, .. }) if tn == p)
            {
                self.voice_call = self.slots.call[tn - 1].take().or(self.voice_call);
                played = Some(e);
            } else {
                self.slot_event(e, now);
            }
        }
        if let Some(e) = played {
            self.voice_event(e, now);
        }
    }

    /// A call on a timeslot that is not played: told in the decodes (the played one has its own).
    fn slot_event(&mut self, e: VoiceEvent, now: f64) {
        let tn = match e {
            VoiceEvent::Start { tn } | VoiceEvent::End { tn, .. } => tn,
        };
        let i = tn.saturating_sub(1).min(3);
        if let VoiceEvent::Start { .. } = e {
            self.slots.call[i] = self.calls.slot_call(tn, now);
        }
        let call = self.slots.call[i];
        if matches!(e, VoiceEvent::End { .. }) {
            self.slots.call[i] = None;
        }
        if self.voice.timeslot() == tn {
            return;
        }
        let mut d = match e {
            VoiceEvent::Start { .. } => {
                Decode::new(super::ID, format!("TETRA clear voice on timeslot {tn} (not played)"))
                    .field("timeslot", tn)
                    .field("voice", "on")
            }
            VoiceEvent::End { sec, frames, .. } => Decode::new(
                super::ID,
                format!("TETRA end of voice on timeslot {tn} (not played), {sec:.1} s, {frames} speech frames"),
            )
            .field("timeslot", tn)
            .field("duration_s", format!("{sec:.2}"))
            .field("voice_frames", frames),
        };
        if let Some(id) = call {
            d = d.field("call_id", id);
        }
        let d = self.with_network(d);
        self.decodes += 1;
        self.out.push(d);
    }
}

#[cfg(test)]
mod tests {
    use super::super::voice::Slot;
    use super::super::voice_tests::{CLEAR, SCR, Set, burst};
    use rusty_air_sdr_core::codec::install_local;
    use std::sync::Arc;

    #[test]
    fn listen_changes_the_speaker_but_each_slot_has_one_full_length_end() {
        let _g = install_local(Arc::new(Set));
        let b = burst();
        for flush in [false, true] {
            let mut rx = super::TetraReceiver::new();
            for n in 0..20 {
                let now = f64::from(n) * 0.060;
                if n == 10 {
                    rx.voice.want_tn = 2;
                }
                for tn in [1, 2] {
                    if let Some(e) = rx.voice.frame(tn, i64::from(n), Slot::Traffic(&b), CLEAR, SCR, now) {
                        rx.voice_event(e, now);
                    }
                    rx.slot_frame(tn, i64::from(n), Slot::Traffic(&b), CLEAR, SCR, now);
                }
            }
            assert_eq!(rx.voice.timeslot(), 2);
            assert!(!rx.out.iter().any(|d| d.fields.iter().any(|f| f.0 == "duration_s")));
            let decodes = if flush {
                rx.flush().decodes
            } else {
                rx.slots_end_of_block(4.0);
                rx.out
            };
            let field = |d: &super::Decode, key: &str| d.fields.iter().find(|f| f.0 == key).map(|f| f.1.clone());
            let ends: Vec<_> = decodes.iter().filter(|d| field(d, "duration_s").is_some()).collect();
            assert_eq!(ends.len(), 2);
            for tn in ["1", "2"] {
                let end = ends.iter().find(|d| field(d, "timeslot").as_deref() == Some(tn)).unwrap();
                assert_eq!(field(end, "duration_s").as_deref(), Some("1.20"));
                assert_eq!(field(end, "audio").as_deref(), (tn == "2").then_some("end"));
            }
        }
    }

    #[test]
    fn calls_on_two_timeslots_at_once_each_give_their_sound() {
        let _g = install_local(Arc::new(Set));
        let mut rx = super::TetraReceiver::new();
        let b = burst();
        for n in 0..20 {
            let now = f64::from(n) * 0.056;
            for tn in [1, 2] {
                if let Some(e) = rx.voice.frame(tn, i64::from(n), Slot::Traffic(&b), CLEAR, SCR, now) {
                    rx.voice_event(e, now);
                }
                rx.slot_frame(tn, i64::from(n), Slot::Traffic(&b), CLEAR, SCR, now);
            }
        }
        // one timeslot plays; both give their own sound
        assert_eq!(rx.voice.timeslot(), 1);
        let mut out = rusty_air_sdr_core::RxOutput::default();
        rx.slots.take_audio(2.0, &mut out);
        let mut got: Vec<(String, usize)> = out.streams.iter().map(|s| (s.stream.clone(), s.block.samples.len())).collect();
        got.sort();
        assert_eq!(got.len(), 2, "{got:?}");
        assert_eq!((got[0].0.as_str(), got[1].0.as_str()), ("1", "2"));
        assert!(got.iter().all(|g| g.1 > 8000), "{got:?}");
        // the timeslot that is not played is told once, as not played; the played one by the receiver's own decode
        let summaries: Vec<&str> = rx.out.iter().map(|d| d.summary.as_str()).collect();
        assert_eq!(summaries, ["TETRA clear voice on timeslot 1", "TETRA clear voice on timeslot 2 (not played)"]);
    }
}
