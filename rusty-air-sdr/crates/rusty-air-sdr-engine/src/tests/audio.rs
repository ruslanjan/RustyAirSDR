// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The engine with a sound card that the test plays: a file waits for the
//! device and answers commands meanwhile; a radio never waits.

use super::*;
use crate::audio::AudioOut;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;

/// An engine on a fake FM source with a ring of 0.5 s and no device. The
/// result is the engine and the reader of the ring (the device's side).
fn engine(realtime: bool) -> (Engine, crate::audio::RingReader) {
    let mut src = tone_src(10e3);
    src.realtime = realtime;
    let (mut f, _) = factories(src, 0, None);
    let reader = Arc::new(Mutex::new(None));
    let r2 = reader.clone();
    f.open_audio = Box::new(move |_dev, _ctl| {
        let (out, r) = AudioOut::for_test(48_000, 24_000);
        *r2.lock().unwrap() = Some(r);
        Ok(out)
    });
    let mut c = cfg(ModeId("fm"), 0.0, false);
    c.audio = true;
    let e = Engine::spawn_with(c, true, f);
    wait_for(&e, 5.0, |_| reader.lock().unwrap().is_some());
    let r = reader.lock().unwrap().take().unwrap();
    (e, r)
}

#[test]
fn a_file_answers_commands_while_it_waits_for_a_stalled_device() {
    // the device takes nothing: the ring fills and the file waits for it
    let (e, _reader) = engine(false);
    let t0 = Instant::now();
    let mut slowest = Duration::ZERO;
    let mut n = 0;
    while t0.elapsed() < Duration::from_millis(1500) {
        n += 1;
        let offset = f64::from(n) * 100.0;
        let t = Instant::now();
        assert!(e.send(Command::SetOffset(offset)));
        wait_for(&e, 2.0, |s| s.offset == offset);
        slowest = slowest.max(t.elapsed());
        std::thread::sleep(Duration::from_millis(10));
    }
    // the wait for the device is 500 ms: an engine that sleeps through it
    // answers after that time
    assert!(slowest < Duration::from_millis(250), "{slowest:?}");
    // the stalled device made the engine drop sound, and it runs on
    let s = wait_for(&e, 2.0, |s| s.dropped > 0);
    assert!(s.running);
}

#[test]
fn a_file_is_paced_by_the_device_and_loses_no_sound() {
    let (e, mut reader) = engine(false);
    // the device plays 2 s of sound in 2 s
    let t0 = Instant::now();
    let (mut played, mut silent) = (0usize, 0usize);
    while played < 96_000 {
        let got = reader.take(480).count();
        played += got;
        if played > 0 {
            silent += 480 - got;
        }
        std::thread::sleep(Duration::from_millis(10));
        assert!(t0.elapsed() < Duration::from_secs(20), "{played} frames");
    }
    let s = e.snapshot();
    assert_eq!(s.dropped, 0);
    // a file gets no reserve of silence and its sound has few holes
    assert!(silent < 9600, "{silent} frames of silence");
}

#[test]
fn a_radio_gets_a_reserve_and_never_waits() {
    let (e, mut reader) = engine(true);
    // the device plays. Whether the engine has written sound yet is a race
    // (a slow runner, such as CI's macOS, often has): the start with an
    // underrun is checked exactly in audio::feed's tests
    let first = reader.take(480).count();
    assert!(first == 0 || first == 480, "{first} frames");
    let s0 = e.stream_seconds();
    std::thread::sleep(Duration::from_millis(300));
    // the device is stalled, but the engine reads on
    assert!(e.stream_seconds() > s0);
    // the ring holds the reserve of silence and then sound
    let got = reader.take(24_000).count();
    assert!(got >= 4800, "{got} frames");
}

#[test]
fn another_sound_output_reopens_the_device_on_it() {
    let mut src = tone_src(10e3);
    src.realtime = true;
    let (mut f, _) = factories(src, 0, None);
    let opened = Arc::new(Mutex::new(Vec::<String>::new()));
    let o2 = opened.clone();
    f.open_audio = Box::new(move |dev, _ctl| {
        o2.lock().unwrap().push(dev.to_owned());
        let (out, r) = AudioOut::for_test(48_000, 24_000);
        std::mem::forget(r);
        Ok(out)
    });
    let mut c = cfg(ModeId("fm"), 0.0, false);
    c.audio = true;
    let e = Engine::spawn_with(c, true, f);
    let t0 = Instant::now();
    while opened.lock().unwrap().is_empty() {
        assert!(t0.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(opened.lock().unwrap()[0], "", "the default output first");
    assert!(e.send(Command::SetAudioDevice("wasapi:vac-line-2".into())));
    while opened.lock().unwrap().len() < 2 {
        assert!(t0.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    // the same output again: no reopen
    assert!(e.send(Command::SetAudioDevice("wasapi:vac-line-2".into())));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(*opened.lock().unwrap(), vec![String::new(), "wasapi:vac-line-2".to_owned()]);
}

#[test]
fn the_chosen_sound_output_opens_first() {
    // review B2: no moment of sound on the speakers before the cable
    let mut src = tone_src(10e3);
    src.realtime = true;
    let (mut f, _) = factories(src, 0, None);
    let opened = Arc::new(Mutex::new(Vec::<String>::new()));
    let o2 = opened.clone();
    f.open_audio = Box::new(move |dev, _ctl| {
        o2.lock().unwrap().push(dev.to_owned());
        let (out, r) = AudioOut::for_test(48_000, 24_000);
        std::mem::forget(r);
        Ok(out)
    });
    let mut c = cfg(ModeId("fm"), 0.0, false);
    c.audio = true;
    c.audio_device = "wasapi:vac-line-1".into();
    let e = Engine::spawn_with(c, true, f);
    let t0 = Instant::now();
    while opened.lock().unwrap().is_empty() {
        assert!(t0.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    // the app sends the same output again after the start: no reopen
    assert!(e.send(Command::SetAudioDevice("wasapi:vac-line-1".into())));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(*opened.lock().unwrap(), vec!["wasapi:vac-line-1".to_owned()]);
}

/// Asks for a new offset with each block, and tells which was the last.
struct OffsetTap(Arc<AtomicU64>);

impl Tap for OffsetTap {
    fn name(&self) -> &str {
        "offset"
    }
    fn wants(&self) -> TapMask {
        TapMask::IQ
    }
    fn event(&mut self, ev: &TapEvent<'_>, ctx: &mut TapCtx) {
        if let TapEvent::Iq { .. } = ev {
            let n = self.0.fetch_add(1, Ordering::Relaxed) + 1;
            ctx.send(Command::SetOffset(n as f64));
        }
    }
}

/// A command handled just before the block whose sound waits for the device: its answer does not wait too.
#[test]
fn a_command_just_before_the_wait_for_a_stalled_device_is_answered() {
    let (e, _reader) = engine(false);
    let sent = Arc::new(AtomicU64::new(0));
    e.add_tap(Box::new(OffsetTap(sent.clone()))).unwrap();
    // the ring is full after 0.5 s of sound, then one block waits 0.5 s
    // since when the command `last` waits for its answer; while the engine runs, the next one follows soon
    let (t0, mut since, mut last) = (Instant::now(), Instant::now(), 0);
    while t0.elapsed() < Duration::from_millis(1500) {
        // the command of the last block is not handled before the next one
        let handled = sent.load(Ordering::Relaxed).saturating_sub(1);
        if handled != last || e.snapshot().offset >= handled as f64 {
            (since, last) = (Instant::now(), handled);
        }
        assert!(since.elapsed() < Duration::from_millis(400), "{handled} is not shown: {}", e.snapshot().offset);
        std::thread::sleep(Duration::from_millis(1));
    }
}
