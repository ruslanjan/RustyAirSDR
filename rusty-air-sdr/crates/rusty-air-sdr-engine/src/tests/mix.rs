// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The second mode and the Scan channels that play at the same time: the
//! sound card gets one mixed stream, one second of sound for each second of
//! signal, however the receivers cut their sound into pieces.

use super::*;
use crate::audio::{AudioOut, RingReader};
use crate::tap::{Tap, TapCtx, TapEvent, TapMask};
use crate::{ListenSpec, SecondSpec};
use std::sync::Mutex;

/// The levels of the first mode, the second mode and the two channels.
const FIRST: f32 = 0.4;
const SECOND: f32 = 0.05;
// Each level fits. Their sum exceeds one, so this also checks that
// the mix preserves peaks until the device applies playback volume.
const CHANNELS: [f32; 2] = [0.55, 0.60];

/// As much sound as signal, at a level of its own; held back until `burst` samples are there.
struct LevelRx {
    mode: ModeId,
    level: f32,
    burst: f64,
    held: f64,
}

impl Receiver for LevelRx {
    fn mode(&self) -> ModeId {
        self.mode
    }
    fn process(&mut self, iq: &[Complex32], out: &mut RxOutput) {
        self.held += iq.len() as f64 * 48_000.0 / info(self.mode).sample_rate;
        if self.held >= self.burst.max(1.0) {
            *out = self.flush();
        }
    }
    fn status(&self) -> RxStatus {
        RxStatus::default()
    }
    fn reset(&mut self) {}
    fn flush(&mut self) -> RxOutput {
        let n = self.held.floor();
        self.held -= n;
        let audio = AudioBlock { rate: 48_000, channels: 1, samples: vec![self.level; n as usize] };
        RxOutput { audio: Some(audio), ..RxOutput::default() }
    }
}

/// The levels that a recorder hears.
struct Levels(Arc<Mutex<Vec<f32>>>);

impl Tap for Levels {
    fn name(&self) -> &str {
        "levels"
    }
    fn wants(&self) -> TapMask {
        TapMask::AUDIO
    }
    fn event(&mut self, ev: &TapEvent<'_>, _ctx: &mut TapCtx) {
        if let TapEvent::Audio(a) = ev {
            self.0.lock().unwrap().extend(&a.samples);
        }
    }
}

type Slot = Arc<Mutex<Option<RingReader>>>;

/// The sound card of a radio: it takes, on the engine's thread, as much sound as the signal that came. So the
/// load of the computer does not change what is played.
struct Card {
    reader: Slot,
    /// The left side of what it played.
    played: Arc<Mutex<Vec<f32>>>,
    due: f64,
    /// The channels stop when it has played this much.
    channels_until: usize,
}

impl Tap for Card {
    fn name(&self) -> &str {
        "card"
    }
    fn wants(&self) -> TapMask {
        TapMask::IQ
    }
    fn event(&mut self, ev: &TapEvent<'_>, ctx: &mut TapCtx) {
        let mut reader = self.reader.lock().unwrap();
        let (TapEvent::Iq { samples, .. }, Some(r)) = (ev, reader.as_mut()) else { return };
        self.due += samples.len() as f64 / RATE * 48_000.0;
        let n = self.due.floor();
        self.due -= n;
        let mut played = self.played.lock().unwrap();
        let before = played.len();
        played.extend(r.take(n as usize).map(|f| f[0]));
        if (before..played.len()).contains(&self.channels_until) {
            assert!(ctx.send(channels(false)));
        }
    }
}

struct Setup {
    seconds: f64,
    /// A radio with a [`Card`]; else a file.
    realtime: bool,
    /// The channels give their sound in pieces of this many samples (0: in each block).
    bursts: [f64; 2],
    second: bool,
    /// The channels stop when the [`Card`] has played this many samples.
    channels_until: usize,
}

const FILE: Setup = Setup { seconds: 2.0, realtime: false, bursts: [0.0; 2], second: true, channels_until: usize::MAX };
const RADIO: Setup = Setup { seconds: 3.0, realtime: true, ..FILE };

fn channels(play: bool) -> Command {
    let one = |id, mode| ListenSpec { id, mode: ModeId(mode), freq: 100.01e6, play, audio_out: None };
    Command::SetListen(vec![one(1, "dmr"), one(2, "tetra")])
}

/// Runs all of the signal, with a ring of `ring` frames: what the sound card got and what a recorder heard.
fn play(s: &Setup, ring: usize) -> (Vec<f32>, Vec<f32>) {
    let mut src = tone_src(1000.0);
    src.len = Some((RATE * s.seconds) as u64);
    src.realtime = s.realtime;
    let (mut f, _) = factories(src, 0, None);
    let bursts = s.bursts;
    f.make_receiver = Box::new(move |mode| {
        let (level, burst) = match mode.0 {
            "fm" => (FIRST, 0.0),
            "nfm" => (SECOND, 0.0),
            "dmr" => (CHANNELS[0], bursts[0]),
            _ => (CHANNELS[1], bursts[1]),
        };
        // the second channel starts half a piece later than the first
        let held = if mode.0 == "tetra" { burst / 2.0 } else { 0.0 };
        Some(Box::new(LevelRx { mode, level, burst, held }) as Box<dyn Receiver>)
    });
    let reader = Slot::default();
    let r2 = reader.clone();
    f.open_audio = Arc::new(move |_dev, _ctl| {
        let (out, r) = AudioOut::for_test(48_000, ring);
        *r2.lock().unwrap() = Some(r);
        Ok(out)
    });
    let mut c = cfg(ModeId("fm"), 0.0, !s.realtime);
    c.audio = true;
    let e = Engine::spawn_with(c, false, f);
    let heard = Arc::new(Mutex::new(Vec::new()));
    e.add_tap(Box::new(Levels(heard.clone()))).unwrap();
    let played = Arc::new(Mutex::new(Vec::new()));
    if s.realtime {
        let card = Card { reader: reader.clone(), played: played.clone(), due: 0.0, channels_until: s.channels_until };
        e.add_tap(Box::new(card)).unwrap();
    }
    if s.second {
        assert!(e.send(Command::SetSecondMode(Some(SecondSpec { mode: ModeId("nfm"), freq: 100.02e6, audio: true, call: false }))));
    }
    assert!(e.send(channels(true)));
    assert!(e.send(Command::Start));
    wait_for(&e, 20.0, |s| s.finished);
    wait_idle(&e);
    assert_eq!(e.snapshot().dropped, 0, "{:?}", s.bursts);
    let mut played = played.lock().unwrap().clone();
    // a file, as fast as it goes: all of it is in the ring
    played.extend(reader.lock().unwrap().as_mut().unwrap().take(ring).map(|f| f[0]));
    let heard = heard.lock().unwrap().clone();
    (played, heard)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn the_second_mode_and_the_channels_play_as_one_sound() {
    let (played, heard) = play(&FILE, 480_000);
    assert!(played.len().abs_diff(96_000) < 1000, "{} frames for 2 s", played.len());
    let all = SECOND + CHANNELS[0] + CHANNELS[1];
    let good = played.iter().filter(|v| near(**v, all)).count();
    assert!(good > 94_000, "{good} of {} frames have the sum", played.len());
    // the recorder gets the second mode only, once (the first mode before the second one starts, at the first block)
    assert!(heard.len().abs_diff(96_000) < 1000, "{}", heard.len());
    assert!(heard.iter().skip_while(|v| **v == FIRST).all(|v| *v == SECOND) && heard[2000] == SECOND);
}

#[test]
fn channels_that_play_in_turns_do_not_play_one_after_the_other() {
    // pieces of 60 ms, as of a digital voice: each channel in other blocks
    let (played, _) = play(&Setup { bursts: [2880.0; 2], ..FILE }, 480_000);
    // the last piece of each channel ends the file; all of it is there
    assert!(played.len() >= 95_000 && played.len() < 96_000 + 2 * 2880, "{} frames for 2 s", played.len());
    let sum: f32 = played.iter().sum();
    let want = 96_000.0 * (SECOND + CHANNELS[0] + CHANNELS[1]);
    assert!((sum / want - 1.0).abs() < 0.03, "{sum} of {want}");
}

#[test]
fn a_radio_drops_no_sound() {
    for bursts in [[0.0; 2], [2880.0; 2]] {
        // `play` checks what was dropped
        let (played, _) = play(&Setup { bursts, ..RADIO }, 24_000);
        assert!(played.len() > 140_000, "{} frames for 3 s", played.len());
    }
}

/// The channels stop: what waits of their sound plays with the first mode's, and nothing waits for ever.
#[test]
fn the_sound_that_waits_plays_when_the_channels_stop() {
    // in the middle of the piece that came at 1 s
    let s = Setup { bursts: [24_000.0; 2], second: false, channels_until: 50_000, ..RADIO };
    let (levels, _) = play(&s, 24_000);
    let with = |v: f32| levels.iter().filter(|x| near(**x, v)).count();
    assert!(with(FIRST + CHANNELS[0]) + with(FIRST + CHANNELS[0] + CHANNELS[1]) > 5000, "the rest of the channels is heard");
    assert!(with(FIRST) > 48_000, "then the first mode alone");
}

/// Asks for another mode at its tenth block.
struct NewMode(u32);

impl Tap for NewMode {
    fn name(&self) -> &str {
        "new mode"
    }
    fn wants(&self) -> TapMask {
        TapMask::IQ
    }
    fn event(&mut self, _ev: &TapEvent<'_>, ctx: &mut TapCtx) {
        self.0 += 1;
        if self.0 == 10 {
            assert!(ctx.send(Command::SetMode(ModeId("nfm"))));
        }
    }
}

/// The sound card opens again at another rate while channels play: their sound has the new rate too.
#[test]
fn channels_follow_the_rate_of_the_sound_card() {
    let mut src = tone_src(1000.0);
    src.len = Some((RATE * 3.0) as u64);
    let (mut f, _) = factories(src, 0, None);
    f.make_receiver = Box::new(move |mode| {
        let level = if matches!(mode.0, "fm" | "nfm") { FIRST } else { CHANNELS[0] };
        Some(Box::new(LevelRx { mode, level, burst: 0.0, held: 0.0 }) as Box<dyn Receiver>)
    });
    let readers = Arc::new(Mutex::new(Vec::new()));
    let r2 = readers.clone();
    f.open_audio = Arc::new(move |_dev, _ctl| {
        let mut r = r2.lock().unwrap();
        let (out, reader) = AudioOut::for_test(if r.is_empty() { 48_000 } else { 44_100 }, 480_000);
        r.push(reader);
        Ok(out)
    });
    let mut c = cfg(ModeId("fm"), 0.0, true);
    c.audio = true;
    let e = Engine::spawn_with(c, false, f);
    e.add_tap(Box::new(NewMode(0))).unwrap();
    assert!(e.send(channels(true)));
    assert!(e.send(Command::Start));
    wait_for(&e, 20.0, |s| s.finished);
    wait_idle(&e);
    let mut r = readers.lock().unwrap();
    assert_eq!(r.len(), 2);
    let old = r[0].take(480_000).count() as f64 / 48_000.0;
    let new = r[1].take(480_000).count() as f64 / 44_100.0;
    assert!((old + new - 3.0).abs() < 0.05, "{old:.2} s and {new:.2} s of sound for 3 s of signal");
}
