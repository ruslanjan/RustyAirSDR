// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The end of a file during speech: the sound that the receivers still hold
//! (a TETRA voice queue, for example) reaches the taps, the recording queues
//! and the sound card before `EndOfInput`, for every receiver that runs.

use super::*;
use crate::audio::AudioOut;
use crate::tap::{Tap, TapCtx, TapEvent, TapMask};
use rusty_air_sdr_core::codec::StreamAudio;
use std::sync::Mutex;

/// Samples of speech that a receiver holds at the end (0.25 s at 48 kS/s).
const TAIL: usize = 12_000;
const LEVEL: f32 = 0.25;

/// A voice receiver in the middle of a call: no sound while the file runs
/// (its queue fills), the whole queue and a decode at `flush`.
struct TalkingRx {
    mode: ModeId,
}

impl Receiver for TalkingRx {
    fn mode(&self) -> ModeId {
        self.mode
    }
    fn process(&mut self, _iq: &[Complex32], _out: &mut RxOutput) {}
    fn status(&self) -> RxStatus {
        RxStatus::default()
    }
    fn reset(&mut self) {}
    fn voice_active(&self) -> bool {
        true
    }
    fn flush(&mut self) -> RxOutput {
        let block = AudioBlock {
            rate: 48_000,
            channels: 1,
            samples: vec![LEVEL; TAIL],
        };
        let mut o = RxOutput::default();
        o.streams.push(StreamAudio {
            stream: "2".into(),
            block: block.clone(),
        });
        o.audio = Some(block);
        o.decodes.push(Decode::new(self.mode, "call ended"));
        o
    }
}

/// What a recording tap saw, in order: "audio N", "stream S N", "end".
struct RecTap(Arc<Mutex<Vec<String>>>);

impl Tap for RecTap {
    fn name(&self) -> &str {
        "rec"
    }
    fn wants(&self) -> TapMask {
        TapMask::AUDIO | TapMask::STREAMS | TapMask::STATE
    }
    fn event(&mut self, ev: &TapEvent<'_>, _ctx: &mut TapCtx) {
        let s = match ev {
            TapEvent::Audio(a) => format!("audio {}", a.samples.len()),
            TapEvent::StreamAudio(a) => format!("stream {} {}", a.stream, a.block.samples.len()),
            TapEvent::EndOfInput => "end".into(),
            _ => return,
        };
        self.0.lock().unwrap().push(s);
    }
}

fn talking(src_len: f64, unpaced: bool) -> (Factories, EngineConfig) {
    let mut src = tone_src(1000.0);
    src.len = Some((RATE * src_len) as u64);
    let (mut f, _) = factories(src, 0, None);
    f.make_receiver = Box::new(|mode| {
        registry::info(mode)?;
        Some(Box::new(TalkingRx { mode }) as Box<dyn Receiver>)
    });
    (f, cfg(ModeId("tetra"), 0.0, unpaced))
}

#[test]
fn end_of_file_during_speech_gives_the_tail_to_the_taps() {
    let (f, c) = talking(0.25, true);
    let e = Engine::spawn_with(c, false, f);
    let seen = Arc::new(Mutex::new(Vec::new()));
    e.add_tap(Box::new(RecTap(seen.clone()))).unwrap();
    assert!(e.send(Command::Start));
    wait_for(&e, 10.0, |s| s.finished);
    wait_for(&e, 5.0, |_| seen.lock().unwrap().iter().any(|s| s == "end"));
    let seen = seen.lock().unwrap().clone();
    // the call's own sound first (the recorder of each call), then the played sound, then the end
    assert_eq!(
        seen,
        vec![
            format!("stream 2 {TAIL}"),
            format!("audio {TAIL}"),
            "end".to_owned()
        ]
    );
    let d = e.take_decodes(10);
    assert!(d.iter().any(|d| d.summary == "call ended"), "{d:?}");
}

#[test]
fn end_of_file_during_speech_plays_the_whole_tail() {
    // a paced file with a sound card whose ring is smaller than the tail:
    // the end waits until the card has taken all of it
    let (mut f, mut c) = talking(0.1, false);
    let reader = Arc::new(Mutex::new(None));
    let r2 = reader.clone();
    f.open_audio = Box::new(move |_dev, _ctl| {
        let (out, r) = AudioOut::for_test(48_000, 2_400);
        *r2.lock().unwrap() = Some(r);
        Ok(out)
    });
    c.audio = true;
    let e = Engine::spawn_with(c, true, f);
    let t0 = Instant::now();
    let mut reader = loop {
        if let Some(r) = reader.lock().unwrap().take() {
            break r;
        }
        assert!(t0.elapsed() < Duration::from_secs(5), "no sound card");
        std::thread::sleep(Duration::from_millis(2));
    };
    // the device plays until the file has ended and the ring stays empty
    let (mut speech, mut empty) = (0usize, 0);
    while !e.snapshot().finished || empty < 20 {
        let before = speech;
        speech += reader
            .take(480)
            .filter(|fr| (fr[0] - LEVEL).abs() < 0.05)
            .count();
        empty = if speech == before { empty + 1 } else { 0 };
        std::thread::sleep(Duration::from_millis(5));
        assert!(
            t0.elapsed() < Duration::from_secs(10),
            "{speech} of {TAIL} frames played"
        );
    }
    // the resampler can keep a few frames back; the rest all played
    assert!(speech + 64 >= TAIL, "{speech} of {TAIL} frames played");
    assert_eq!(e.snapshot().dropped, 0);
}

#[test]
fn end_of_file_flushes_the_second_mode_and_the_channels() {
    let (f, c) = talking(0.25, false);
    let e = Engine::spawn_with(c, false, f);
    let seen = Arc::new(Mutex::new(Vec::new()));
    e.add_tap(Box::new(RecTap(seen.clone()))).unwrap();
    assert!(e.send(Command::SetSecondMode(Some(crate::SecondSpec {
        mode: ModeId("dmr"),
        freq: 100.02e6,
        audio: false,
    }))));
    let (tx, rx) = crossbeam_channel::bounded(4);
    assert!(e.send(Command::SetListen(vec![crate::ListenSpec {
        id: 1,
        mode: ModeId("tetra"),
        freq: 100.01e6,
        play: false,
        audio_out: Some(tx),
    }])));
    assert!(e.send(Command::Start));
    wait_for(&e, 10.0, |s| s.finished);
    // the first mode, the second mode and the channel each end their call
    let mut d = Vec::new();
    let t0 = Instant::now();
    while d.len() < 3 && t0.elapsed() < Duration::from_secs(5) {
        d.extend(e.take_decodes(10));
        std::thread::sleep(Duration::from_millis(5));
    }
    let modes: Vec<_> = d
        .iter()
        .filter(|d| d.summary == "call ended")
        .map(|d| d.mode.0)
        .collect();
    assert_eq!(modes.len(), 3, "{d:?}");
    assert!(modes.contains(&"dmr"), "{modes:?}");
    // the channel's recording queue gets its tail
    let a = rx.try_recv().expect("the channel's tail");
    assert_eq!(a.samples.len(), TAIL);
    // the taps get the first mode's call stream and sound only: the streams of the second mode and the channel are
    // named by their slot alone, so they would be filed under the first mode's call (as during the file)
    wait_for(&e, 5.0, |_| seen.lock().unwrap().iter().any(|s| s == "end"));
    let seen = seen.lock().unwrap().clone();
    assert_eq!(
        seen,
        vec![
            format!("stream 2 {TAIL}"),
            format!("audio {TAIL}"),
            "end".to_owned()
        ]
    );
}

/// Sound in every block: the first mode (TETRA) at 48 kS/s, the channel (DMR) at 16.
struct SteadyRx(ModeId);

impl Receiver for SteadyRx {
    fn mode(&self) -> ModeId {
        self.0
    }
    fn process(&mut self, _iq: &[Complex32], out: &mut RxOutput) {
        let (rate, n) = if self.0.0 == "dmr" {
            (16_000, 160)
        } else {
            (48_000, 480)
        };
        out.audio = Some(AudioBlock {
            rate,
            channels: 1,
            samples: vec![LEVEL; n],
        });
    }
    fn status(&self) -> RxStatus {
        RxStatus::default()
    }
    fn reset(&mut self) {}
    fn flush(&mut self) -> RxOutput {
        RxOutput::default()
    }
}

/// The same while the file runs: the sound of the first mode goes on in the taps with no gap.
#[test]
fn a_channel_that_plays_does_not_stop_the_recorder() {
    let sizes = |play: bool| {
        let (mut f, c) = talking(0.5, true);
        f.make_receiver = Box::new(|mode| Some(Box::new(SteadyRx(mode)) as Box<dyn Receiver>));
        let e = Engine::spawn_with(c, false, f);
        let seen = Arc::new(Mutex::new(Vec::new()));
        e.add_tap(Box::new(RecTap(seen.clone()))).unwrap();
        let (tx, rx) = crossbeam_channel::unbounded();
        assert!(e.send(Command::SetListen(vec![crate::ListenSpec {
            id: 1,
            mode: ModeId("dmr"),
            freq: 100.01e6,
            play,
            audio_out: Some(tx),
        }])));
        assert!(e.send(Command::Start));
        wait_for(&e, 10.0, |s| s.finished);
        wait_for(&e, 5.0, |_| seen.lock().unwrap().iter().any(|s| s == "end"));
        assert!(rx.try_iter().count() > 10, "the channel ran");
        seen.lock().unwrap().clone()
    };
    let quiet = sizes(false);
    assert!(quiet.len() > 10);
    assert!(
        quiet[..quiet.len() - 1].iter().all(|s| s == "audio 480"),
        "{quiet:?}"
    );
    assert_eq!(sizes(true), quiet);
}

/// A Scan channel that plays takes the speakers, not the recorder: the taps still get the first mode's sound
/// at the end of the file, and never the channel's.
#[test]
fn a_channel_that_plays_leaves_the_first_modes_sound_to_the_taps() {
    let (f, c) = talking(0.25, true);
    let e = Engine::spawn_with(c, false, f);
    let seen = Arc::new(Mutex::new(Vec::new()));
    e.add_tap(Box::new(RecTap(seen.clone()))).unwrap();
    assert!(e.send(Command::SetListen(vec![crate::ListenSpec {
        id: 1,
        mode: ModeId("tetra"),
        freq: 100.01e6,
        play: true,
        audio_out: None,
    }])));
    assert!(e.send(Command::Start));
    wait_for(&e, 10.0, |s| s.finished);
    wait_for(&e, 5.0, |_| seen.lock().unwrap().iter().any(|s| s == "end"));
    let seen = seen.lock().unwrap().clone();
    assert_eq!(
        seen,
        vec![
            format!("stream 2 {TAIL}"),
            format!("audio {TAIL}"),
            "end".to_owned()
        ]
    );
}

#[test]
fn end_of_file_plays_the_tail_of_a_second_mode_that_plays() {
    let (f, c) = talking(0.25, true);
    let e = Engine::spawn_with(c, false, f);
    let seen = Arc::new(Mutex::new(Vec::new()));
    e.add_tap(Box::new(RecTap(seen.clone()))).unwrap();
    assert!(e.send(Command::SetSecondMode(Some(crate::SecondSpec {
        mode: ModeId("dmr"),
        freq: 100.02e6,
        audio: true,
    }))));
    assert!(e.send(Command::Start));
    wait_for(&e, 10.0, |s| s.finished);
    wait_for(&e, 5.0, |_| seen.lock().unwrap().iter().any(|s| s == "end"));
    let seen = seen.lock().unwrap().clone();
    // the first mode's call stream, then the second mode's sound in place of the first's, then the end
    assert_eq!(
        seen,
        vec![
            format!("stream 2 {TAIL}"),
            format!("audio {TAIL}"),
            "end".to_owned()
        ]
    );
}
