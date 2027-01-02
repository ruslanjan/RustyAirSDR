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
    f.open_audio = Arc::new(move |_dev, _ctl| {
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
    assert_eq!(s.audio_dropped, s.dropped);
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
    f.open_audio = Arc::new(move |dev, _ctl| {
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
    f.open_audio = Arc::new(move |dev, _ctl| {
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

/// Each open of the sound card: when, its flag "the output is gone", and the reader of its ring.
type Opens = Arc<Mutex<Vec<(Instant, Arc<std::sync::atomic::AtomicBool>, Option<crate::audio::RingReader>)>>>;

/// An engine whose sound card the test can pull out; from the second open on, `fail` of them do not work.
fn unpluggable(realtime: bool, fail: usize) -> (Engine, Opens) {
    let mut src = tone_src(10e3);
    src.realtime = realtime;
    let (mut f, _) = factories(src, 0, None);
    let opens = Opens::default();
    let o2 = opens.clone();
    f.open_audio = Arc::new(move |_dev, _ctl| {
        let (out, r) = AudioOut::for_test(48_000, 24_000);
        let mut o = o2.lock().unwrap();
        let works = o.is_empty() || o.len() > fail;
        o.push((Instant::now(), out.lost.clone(), works.then_some(r)));
        if works { Ok(out) } else { Err("no audio output device".into()) }
    });
    let mut c = cfg(ModeId("fm"), 0.0, false);
    c.audio = true;
    let e = Engine::spawn_with(c, true, f);
    until(&opens, 1);
    (e, opens)
}

fn until(opens: &Opens, n: usize) {
    let t0 = Instant::now();
    while opens.lock().unwrap().len() < n {
        assert!(t0.elapsed() < Duration::from_secs(20), "opened {} times", opens.lock().unwrap().len());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn an_output_that_is_gone_opens_again_and_plays() {
    for realtime in [true, false] {
        let (e, opens) = unpluggable(realtime, 0);
        std::thread::sleep(Duration::from_millis(700)); // a file waits for the card, which takes nothing
        assert_eq!(opens.lock().unwrap().len(), 1, "a card that only stalls stays open");
        opens.lock().unwrap()[0].1.store(true, Ordering::Relaxed);
        until(&opens, 2);
        let mut reader = opens.lock().unwrap()[1].2.take().unwrap();
        let t0 = Instant::now();
        while reader.take(480).count() == 0 {
            assert!(t0.elapsed() < Duration::from_secs(5), "no sound on the new output (radio: {realtime})");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(e.snapshot().running);
    }
}

#[test]
fn an_output_that_stays_away_is_tried_seldom() {
    for realtime in [true, false] {
        let (e, opens) = unpluggable(realtime, 1);
        opens.lock().unwrap()[0].1.store(true, Ordering::Relaxed);
        until(&opens, 2);
        wait_for(&e, 2.0, |s| s.error.is_some());
        until(&opens, 3);
        wait_for(&e, 2.0, |s| s.error.is_none());
        // and gone at once each time it opens
        opens.lock().unwrap()[2].1.store(true, Ordering::Relaxed);
        until(&opens, 4);
        let o = opens.lock().unwrap();
        for w in o.windows(2) {
            assert!(w[1].0 - w[0].0 >= Duration::from_millis(1900), "{:?}", w[1].0 - w[0].0);
        }
    }
}

/// A radio whose lost output does not come back and whose driver takes long to say so: the radio reads on, one open
/// runs at a time, and a new start or another mode does not end the tries.
#[test]
fn a_slow_open_of_a_lost_output_does_not_stop_the_radio() {
    let mut src = tone_src(10e3);
    src.realtime = true;
    let (mut f, _) = factories(src, 0, None);
    let opens = Opens::default();
    let busy = Arc::new(AtomicU64::new(0));
    let held = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let (o2, b2, h2) = (opens.clone(), busy.clone(), held.clone());
    f.open_audio = Arc::new(move |_dev, _ctl| {
        assert_eq!(b2.fetch_add(1, Ordering::SeqCst), 0, "two opens at a time");
        let (out, r) = AudioOut::for_test(48_000, 24_000);
        let n = {
            let mut o = o2.lock().unwrap();
            o.push((Instant::now(), out.lost.clone(), Some(r)));
            o.len()
        };
        let first = n == 1;
        let t0 = Instant::now();
        while n == 2 && h2.load(Ordering::SeqCst) && t0.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(5));
        }
        if n > 2 {
            std::thread::sleep(Duration::from_millis(1500));
        }
        b2.fetch_sub(1, Ordering::SeqCst);
        if first { Ok(out) } else { Err("the audio device did not open".into()) }
    });
    let mut c = cfg(ModeId("fm"), 0.0, false);
    c.audio = true;
    let e = Engine::spawn_with(c, true, f);
    until(&opens, 1);
    opens.lock().unwrap()[0].1.store(true, Ordering::Relaxed);
    until(&opens, 2);
    std::thread::sleep(Duration::from_millis(100));
    // the open runs until `held` ends; a receiver that waited for it would stand still for 5 s (`OPEN_WAIT`)
    let (t0, s0) = (Instant::now(), e.stream_seconds());
    while e.stream_seconds() - s0 < 0.2 {
        let read = e.stream_seconds() - s0;
        assert!(t0.elapsed() < Duration::from_secs(4), "the radio gave {read:.2} s in 4 s");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(busy.load(Ordering::SeqCst), 1, "the open still runs");
    // a new start and another mode while the output is away
    assert!(e.send(Command::Stop));
    wait_for(&e, 20.0, |s| !s.running);
    assert!(e.send(Command::Start));
    wait_for(&e, 20.0, |s| s.running);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(busy.load(Ordering::SeqCst), 1, "the open still runs after the new start");
    held.store(false, Ordering::SeqCst);
    until(&opens, 3);
    assert!(e.send(Command::SetMode(ModeId("am"))));
    until(&opens, 5);
    assert!(e.snapshot().running);
}

/// An engine on a radio whose sound outputs `open` opens.
fn with_outputs(open: impl Fn(&str) -> std::result::Result<AudioOut, String> + Send + Sync + 'static, device: &str) -> Engine {
    let mut src = tone_src(10e3);
    src.realtime = true;
    let (mut f, _) = factories(src, 0, None);
    f.open_audio = Arc::new(move |dev, _ctl| open(dev));
    let mut c = cfg(ModeId("fm"), 0.0, false);
    c.audio = true;
    c.audio_device = device.into();
    Engine::spawn_with(c, true, f)
}

/// The driver of a lost output hangs: another one opens at once, also when it hangs too, and then the user is told.
#[test]
fn a_hung_output_does_not_keep_the_next_choice_waiting() {
    let opened = Arc::new(Mutex::new(Vec::new()));
    let o2 = opened.clone();
    let e = with_outputs(
        move |dev| {
            let first = {
                let mut o = o2.lock().unwrap();
                o.push(dev.to_owned());
                o.len() == 1
            };
            if !first && dev != "good" {
                std::thread::sleep(Duration::from_secs(12));
            }
            let (out, r) = AudioOut::for_test(48_000, 24_000);
            std::mem::forget(r);
            out.lost.store(first, Ordering::Relaxed);
            Ok(out)
        },
        "a",
    );
    let until = |n: usize| {
        let t0 = Instant::now();
        while opened.lock().unwrap().len() < n {
            assert!(t0.elapsed() < Duration::from_secs(4), "{:?}", opened.lock().unwrap());
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    until(2);
    assert!(e.send(Command::SetAudioDevice("b".into())));
    until(3);
    let s = wait_for(&e, 7.0, |s| s.error.is_some());
    assert_eq!(s.error.as_deref(), Some("audio: the audio device did not open"));
    assert!(e.send(Command::SetAudioDevice("good".into())));
    until(4);
    wait_for(&e, 2.0, |s| s.error.is_none());
    assert_eq!(*opened.lock().unwrap(), ["a", "a", "b", "good"]);
}

/// The chosen output is there again but does not open: the default one plays on, and the tries get seldom.
#[test]
fn the_default_output_plays_until_the_chosen_one_opens() {
    let opens = Arc::new(Mutex::new(Vec::new()));
    let reader = Arc::new(Mutex::new(None));
    let (o2, r2) = (opens.clone(), reader.clone());
    let e = with_outputs(
        move |_| {
            let mut o = o2.lock().unwrap();
            o.push(Instant::now());
            let (mut out, r) = AudioOut::for_test(48_000, 24_000);
            match o.len() {
                1 => {
                    out.fallback = true;
                    out.back.store(true, Ordering::Relaxed);
                    *r2.lock().unwrap() = Some(r);
                }
                2 | 3 => return Err("busy".into()),
                _ => std::mem::forget(r),
            }
            Ok(out)
        },
        "usb",
    );
    let t0 = Instant::now();
    let mut last = Instant::now();
    while opens.lock().unwrap().len() < 4 {
        assert!(t0.elapsed() < Duration::from_secs(12));
        if reader.lock().unwrap().as_mut().is_some_and(|r| r.take(4800).count() > 0) {
            last = Instant::now();
        }
        assert!(last.elapsed() < Duration::from_secs(1), "the default output is silent");
        let s = e.snapshot();
        assert!(s.error.is_none(), "{:?}", s.error);
        std::thread::sleep(Duration::from_millis(20));
    }
    wait_for(&e, 2.0, |s| !s.audio_fallback);
    let o = opens.lock().unwrap();
    assert!(o[2] - o[1] >= Duration::from_millis(1900) && o[3] - o[2] >= Duration::from_millis(3900));
}

/// After Stop the output stays open; the app still said that the sound plays on the default one.
#[test]
fn a_stopped_receiver_plays_on_no_output() {
    let e = with_outputs(
        |_| {
            let (mut out, r) = AudioOut::for_test(48_000, 24_000);
            out.fallback = true;
            std::mem::forget(r);
            Ok(out)
        },
        "usb",
    );
    wait_for(&e, 10.0, |s| s.running && s.audio_fallback);
    assert!(e.send(Command::Stop));
    wait_for(&e, 10.0, |s| !s.running && !s.audio_fallback);
    assert!(e.send(Command::Start));
    wait_for(&e, 10.0, |s| s.running && s.audio_fallback);
}

/// Hold both the initial driver open and the explicit output switch. IQ
/// processing and control replies must continue before either driver returns.
#[test]
fn radio_reads_while_the_requested_speaker_is_opening() {
    let (started, opened) = crossbeam_channel::bounded(1);
    let (release, gate) = crossbeam_channel::bounded(1);
    let (readers, ready) = crossbeam_channel::bounded(1);
    let e = with_outputs(move |name| {
        started.send(name.to_owned()).unwrap();
        gate.recv_timeout(Duration::from_secs(4)).map_err(|_| "test timeout".to_owned())?;
        let (out, reader) = AudioOut::for_test(48_000, 24_000);
        readers.send(reader).unwrap();
        Ok(out)
    }, "first");
    for (name, offset) in [("first", 100.), ("second", 200.)] {
        if name == "second" {
            assert!(e.send(Command::SetAudioDevice(name.into())));
        }
        assert_eq!(opened.recv_timeout(Duration::from_secs(5)).unwrap(), name);
        let before = e.stream_seconds();
        assert!(e.send(Command::SetOffset(offset)));
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(2) {
            if e.stream_seconds() > before && e.snapshot().offset == offset { break; }
            std::thread::sleep(Duration::from_millis(2));
        }
        let progressed = e.stream_seconds() > before && e.snapshot().offset == offset;
        release.send(()).unwrap();
        assert!(progressed, "radio waited for {name} speaker");
        let mut reader = ready.recv_timeout(Duration::from_secs(2)).unwrap();
        let t = Instant::now();
        while reader.take(480).count() == 0 {
            assert!(t.elapsed() < Duration::from_secs(3), "no sound after open");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}
