// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The radio of this program as a pool radio. Its main receiver stays on
//! the control channel; one voice call at a time is decoded as the second
//! mode (`Command::SetSecondMode`) on the same capture.
//!
//! A call outside the captured band is followed only when the pool allows
//! it ([`crate::trunkpool::PoolConfig::leave_control`]) and the source can
//! retune (a radio, not a recording): the capture then moves so that the
//! voice channel sits where the control channel was (the main receiver
//! hears the voice channel too, the second mode decodes the call and plays
//! it), and moves back to the control channel when the call ends. The RF
//! amplifier and the gains are never touched. More radios come from the
//! radio pool of the Scan menu.

use super::voice_mode;
use crate::trunkpool::{Proto, RxState, TuneRequest, VoiceReceiver};
use rusty_air_sdr_core::ModeId;
use rusty_air_sdr_engine::{Command, SecondSpec, Snapshot};
use std::sync::{Arc, Mutex, MutexGuard};

/// The radio left the control channel for a call.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Away {
    /// The capture centre on the control channel (where it goes back).
    pub home_hz: f64,
    /// The capture centre for the call.
    pub call_centre_hz: f64,
    /// The voice channel.
    pub voice_hz: f64,
}

/// The voice of a followed TETRA call.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum TetraVoice {
    /// None came yet; the second mode is locked to the carrier since this time.
    Waiting(Option<f64>),
    On,
    /// It ended at this time: a pause between two talkers, or the end of the call.
    Off(f64),
}

/// The voice of a TETRA call must start within this time from the lock, s (the receiver tells it about 1.5 s late).
const TETRA_VOICE_S: f64 = 4.0;

/// The next talker of a TETRA call may start within this time from the end of the last one, s (then comes the hang time
/// of the pool). The set-up of a call is shown once, so a call that is let go in a pause does not come back; its
/// release, when it is heard, ends it at once.
const TETRA_PAUSE_S: f64 = 8.0;

/// What the radio knows of the engine, and the commands it asks for.
#[derive(Debug, Default)]
pub struct SliceView {
    pub running: bool,
    pub centre_hz: f64,
    pub span_hz: f64,
    /// The second mode runs on the capture now.
    pub second_active: bool,
    /// Its receiver hears the channel (locked, or a clear signal).
    pub second_hearing: bool,
    /// The second mode is locked to its carrier. Not the same as hearing the call on a carrier that is always on
    /// the air (TETRA).
    pub second_locked: bool,
    /// The slice is open (the second mode was asked for).
    pub open: bool,
    /// The source can retune (a radio; a recording cannot).
    pub can_retune: bool,
    /// The control channel the main receiver is tuned to (0: not known).
    pub control_hz: f64,
    /// Set while the capture is moved to a call outside it.
    pub away: Option<Away>,
    /// The capture was sent home from this centre and is still there: nothing is opened or tuned until it left.
    pub leaving: Option<f64>,
    /// The voice of the TETRA call that is followed, from the decodes of the second mode (see [`note_voice`]).
    pub(super) tetra_voice: Option<TetraVoice>,
    /// The commands. `Command::SetCenter` asks the host to move the capture
    /// (the app tunes as its top bar does).
    pub commands: Vec<Command>,
}

impl SliceView {
    /// Away, and the capture is at the call now.
    fn arrived(&self) -> bool {
        self.away
            .is_some_and(|a| (self.centre_hz - a.call_centre_hz).abs() < 1.0)
    }
}

fn lock(v: &Mutex<SliceView>) -> MutexGuard<'_, SliceView> {
    v.lock().unwrap_or_else(|e| e.into_inner())
}

/// Copy what the pool needs from the snapshot.
pub(super) fn update_view(v: &Mutex<SliceView>, s: &Snapshot, now: f64) {
    let mut v = lock(v);
    v.running = s.running;
    v.centre_hz = s.center;
    v.span_hz = s.sample_rate;
    v.second_active = s.second.active;
    v.second_locked = s.second.active
        && (s.second.status.locked || s.second.status.snr_db.is_some_and(|x| x >= 6.0));
    if v.second_locked && v.tetra_voice == Some(TetraVoice::Waiting(None)) {
        v.tetra_voice = Some(TetraVoice::Waiting(Some(now)));
    }
    v.second_hearing = v.second_locked
        && match v.tetra_voice {
            None | Some(TetraVoice::On) => true,
            Some(TetraVoice::Waiting(Some(t))) => now - t <= TETRA_VOICE_S,
            Some(TetraVoice::Off(t)) => now - t <= TETRA_PAUSE_S,
            Some(TetraVoice::Waiting(None)) => false,
        };
    if v.leaving.is_some_and(|c| !v.running || (v.centre_hz - c).abs() >= 1.0) {
        v.leaving = None;
    }
}

/// The second mode said that a voice starts (`true`) or ends on its carrier. Only for a followed TETRA call: a TETRA
/// carrier stays on the air between calls, so its lock says nothing about the call.
pub(super) fn note_voice(v: &Mutex<SliceView>, on: bool, now: f64) {
    let mut v = lock(v);
    if v.tetra_voice.is_some() {
        v.tetra_voice = Some(if on { TetraVoice::On } else { TetraVoice::Off(now) });
        v.second_hearing = v.second_locked;
    }
}

pub(super) fn take_commands(v: &Mutex<SliceView>) -> Vec<Command> {
    std::mem::take(&mut lock(v).commands)
}

/// The radio of this program (see the module text).
pub struct SliceRadio {
    name: String,
    v: Arc<Mutex<SliceView>>,
}

impl SliceRadio {
    pub fn new(name: &str, v: Arc<Mutex<SliceView>>) -> Self {
        SliceRadio {
            name: name.into(),
            v,
        }
    }
}

fn second(v: &mut SliceView, r: &TuneRequest) {
    v.tetra_voice = (r.proto == Proto::Tetra).then_some(TetraVoice::Waiting(None));
    v.second_hearing = false;
    v.second_locked = false;
    v.commands.push(Command::SetSecondMode(Some(SecondSpec {
        mode: ModeId(voice_mode(r.proto)),
        freq: r.freq_hz,
        audio: true,
    })));
    if !r.keys.is_empty() {
        v.commands.push(Command::SetSecondParams(r.keys.clone()));
    }
}

impl VoiceReceiver for SliceRadio {
    fn name(&self) -> String {
        self.name.clone()
    }
    fn present(&self) -> bool {
        lock(&self.v).running
    }
    fn capture_centre_hz(&self) -> f64 {
        lock(&self.v).centre_hz
    }
    fn capture_span_hz(&self) -> f64 {
        lock(&self.v).span_hz
    }
    fn max_slices(&self) -> usize {
        1
    }
    /// The control channel is where the main receiver is already. A voice
    /// channel: the capture moves to it (see the module text), when the
    /// source can retune and nothing else is open.
    fn tune(&mut self, r: &TuneRequest) -> bool {
        if r.control {
            return true;
        }
        let mut v = lock(&self.v);
        if !v.can_retune
            || !v.running
            || v.open
            || v.away.is_some()
            || v.leaving.is_some()
            || r.freq_hz <= 0.0
        {
            return false;
        }
        // The voice channel goes where the control channel was in the capture.
        let off = if v.control_hz > 0.0 {
            v.control_hz - v.centre_hz
        } else {
            0.0
        };
        let a = Away {
            home_hz: v.centre_hz,
            call_centre_hz: r.freq_hz - off,
            voice_hz: r.freq_hz,
        };
        v.away = Some(a);
        v.commands.push(Command::SetCenter(a.call_centre_hz));
        second(&mut v, r);
        true
    }
    fn state(&self) -> RxState {
        let v = lock(&self.v);
        match (v.running, v.away.is_some()) {
            (false, true) => RxState::Failed,
            (false, false) => RxState::Idle,
            (true, false) => RxState::Locked,
            (true, true) if v.arrived() && v.second_locked => RxState::Locked,
            (true, true) => RxState::Tuning,
        }
    }
    fn hearing_voice(&self) -> bool {
        let v = lock(&self.v);
        v.arrived() && v.second_hearing
    }
    /// Back to the control channel.
    fn release(&mut self) {
        let mut v = lock(&self.v);
        if let Some(a) = v.away.take() {
            v.commands.push(Command::SetSecondMode(None));
            v.commands.push(Command::SetCenter(a.home_hz));
            v.leaving = Some(a.call_centre_hz);
            v.tetra_voice = None;
        }
    }
    /// The radio stopped during a call: nothing is open any more, and the next start is on the control channel.
    fn lost(&mut self) {
        let mut v = lock(&self.v);
        let away = v.away.take();
        if away.is_some() || v.open {
            v.commands.push(Command::SetSecondMode(None));
        }
        if let Some(a) = away
            && v.can_retune
        {
            v.commands.push(Command::SetCenter(a.home_hz));
        }
        v.open = false;
        v.leaving = None;
        v.tetra_voice = None;
    }
    fn open_slice(&mut self, r: &TuneRequest) -> Option<usize> {
        let mut v = lock(&self.v);
        if v.open || v.away.is_some() || v.leaving.is_some() {
            return None;
        }
        v.open = true;
        second(&mut v, r);
        Some(0)
    }
    fn close_slice(&mut self, _slice: usize) {
        let mut v = lock(&self.v);
        if v.open {
            v.open = false;
            v.tetra_voice = None;
            v.commands.push(Command::SetSecondMode(None));
        }
    }
    fn slice_hearing(&self, _slice: usize) -> bool {
        lock(&self.v).second_hearing
    }
}
