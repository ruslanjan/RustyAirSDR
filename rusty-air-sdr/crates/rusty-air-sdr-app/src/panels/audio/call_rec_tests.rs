// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Saving calls (Record each call, Record / Save on a row) from the decodes and the sound of a receiver.

use super::call_file::MAIN;
use super::call_rec::CallRecorder;
use crate::widgets::calls::CallsPanel;
use crate::widgets::calls::desk::{CallDesk, RowAudio};
use rusty_air_sdr_audio::read_wav;
use rusty_air_sdr_core::{AudioBlock, Decode, ModeId};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rusty-call-rec-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// The app's list of calls and the recorder of its desk.
pub(super) struct Rig {
    pub(super) calls: CallsPanel,
    pub(super) rec: CallRecorder,
    pub(super) dir: String,
}

pub(super) const FREQ: f64 = 403_774_000.0;

impl Rig {
    pub(super) fn new(name: &str) -> Rig {
        let mut calls = CallsPanel::with_desk(CallDesk::default());
        calls.scope(true, Some(ModeId("dmr")), FREQ);
        let rec = CallRecorder::with_desk(calls.desk.clone().unwrap());
        Rig { calls, rec, dir: tmp(name).to_string_lossy().into_owned() }
    }

    /// A frame: the decodes go to the list, the list to the recorder.
    pub(super) fn frame(&mut self, auto: bool, decodes: &[Decode]) {
        self.calls.push(decodes);
        self.calls.tick(SystemTime::now());
        self.calls.publish(SystemTime::now());
        self.rec.flush();
        self.rec.tick(auto, &mut self.dir, false, FREQ);
        self.rec.flush();
    }

    fn id_of(&self, tg: u32) -> u64 {
        self.calls.calls().find(|c| c.to == tg.to_string()).expect("the call is listed").id
    }

    fn row(&self, tg: u32) -> RowAudio {
        let d = self.calls.desk.as_ref().unwrap();
        let c = self.calls.find(self.id_of(tg)).unwrap();
        d.lock().row(c)
    }

    pub(super) fn wait_end(&mut self, auto: bool) {
        std::thread::sleep(Duration::from_millis(600));
        self.frame(auto, &[]);
        self.frame(auto, &[]);
    }
}

fn dmr(slot: u32, src: u32, tg: u32) -> Decode {
    Decode::new(ModeId("dmr"), "group call").field("slot", slot).field("kind", "group").field("source", src).field("destination", tg)
}

fn end(slot: u32, src: u32, tg: u32, secs: f64) -> Decode {
    dmr(slot, src, tg).field("voice_frames", 25).field("duration_s", format!("{secs:.2}")).field("errors_pct", "0.4")
}

fn sound(secs: f64) -> AudioBlock {
    let samples = (0..(secs * 8000.0) as usize).map(|i| 0.4 * (i as f32 * 0.2).sin()).collect();
    AudioBlock { rate: 8000, channels: 1, samples }
}

pub(super) fn wavs(dir: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = walk(&PathBuf::from(dir)).into_iter().filter(|p| p.extension().is_some_and(|e| e == "wav")).collect();
    v.sort();
    v
}

fn walk(dir: &PathBuf) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    rd.flatten().flat_map(|e| if e.path().is_dir() { walk(&e.path()) } else { vec![e.path()] }).collect()
}

fn secs_of(p: &PathBuf) -> f64 {
    let a = read_wav(p).unwrap();
    a.frames() as f64 / 8000.0
}

#[test]
fn only_the_tuned_carrier_gets_the_slot_audio_for_replay() {
    let mut r = Rig::new("replay");
    let voice = |id| Decode::new(ModeId("tetra"), "voice").field("call_id", id).field("timeslot", 2);
    r.frame(false, &[voice(1).field("voice", "on"), voice(2).field("voice", "on").field("wide_freq_hz", 401_000_000)]);
    r.rec.feed("2", &sound(0.8));
    r.frame(false, &[]);
    let desk = r.calls.desk.clone().unwrap();
    assert!(desk.lock().tapes[&1].clip.is_none());
    r.frame(false, &[voice(1).field("duration_s", "0.8")]);
    r.frame(false, &[]);
    let d = desk.lock();
    let clip = d.tapes[&1].clip.as_ref().unwrap();
    assert_eq!((clip.rate, clip.words().len()), (8000, 6400));
    assert!(!d.tapes.contains_key(&2));
    assert!(wavs(&r.dir).is_empty());
}

#[test]
fn two_calls_at_once_on_two_slots_each_get_their_own_file() {
    let mut r = Rig::new("slots");
    r.frame(true, &[dmr(1, 2620001, 9), dmr(2, 2620002, 262)]);
    assert!(r.rec.busy());
    assert_eq!(r.row(9), RowAudio::Recording);
    // slot 1 plays (the one sound) and both slots give their own
    for _ in 0..10 {
        r.rec.feed("1", &sound(0.15));
        r.rec.feed("2", &sound(0.1));
        r.rec.feed(MAIN, &sound(0.15));
    }
    r.frame(true, &[end(1, 2620001, 9, 1.5), end(2, 2620002, 262, 1.0)]);
    r.wait_end(true);
    assert!(!r.rec.busy());
    let w = wavs(&r.dir);
    assert_eq!(w.len(), 2, "{w:?}");
    let a = w.iter().find(|p| p.to_string_lossy().contains("TG9_")).unwrap();
    let b = w.iter().find(|p| p.to_string_lossy().contains("TG262_")).unwrap();
    assert!((secs_of(a) - 1.5).abs() < 0.02 && (secs_of(b) - 1.0).abs() < 0.02, "{} {}", secs_of(a), secs_of(b));
    let name = a.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.ends_with("_dmr_403.774MHz_slot1_TG9_from_2620001.wav"), "{name}");
    assert_eq!(a.parent().unwrap().parent().unwrap().file_name().unwrap(), "Calls");
    let j = std::fs::read_to_string(a.with_extension("json")).unwrap();
    for want in ["\"mode\": \"dmr\"", "\"frequency_hz\": 403774000", "\"to\": \"9\"", "\"from\": \"2620001\"", "\"group\": true", "\"slot\": \"1\"", "\"errors_pct\": 0.4", "\"audio_s\": 1.50"] {
        assert!(j.contains(want), "{want} not in {j}");
    }
    assert_eq!(r.rec.status().0, 2);
    assert!(matches!(r.row(262), RowAudio::Saved(_)));
}

#[test]
fn a_call_is_saved_from_its_row_after_it_ended() {
    let mut r = Rig::new("row");
    r.frame(false, &[dmr(1, 7, 91)]);
    assert_eq!(r.row(91), RowAudio::Record);
    assert!(!r.rec.busy());
    r.rec.feed(MAIN, &sound(0.8));
    r.frame(false, &[end(1, 7, 91, 0.8)]);
    r.wait_end(false);
    assert!(wavs(&r.dir).is_empty(), "nothing is saved unasked");
    let RowAudio::Save(secs) = r.row(91) else { panic!("{:?}", r.row(91)) };
    assert!((secs - 0.8).abs() < 0.01, "{secs}");
    // Save on the row
    let id = r.id_of(91);
    r.calls.desk.as_ref().unwrap().lock().save.insert(id);
    r.frame(false, &[]);
    r.frame(false, &[]);
    assert_eq!(wavs(&r.dir).len(), 1);
    assert!(matches!(r.row(91), RowAudio::Saved(_)));
    // Record on the row of a call on the air: saved when it ends
    r.frame(false, &[dmr(2, 8, 92)]);
    let id = r.id_of(92);
    r.calls.desk.as_ref().unwrap().lock().save.insert(id);
    r.frame(false, &[]);
    assert_eq!(r.row(92), RowAudio::Recording);
    r.rec.feed("2", &sound(0.5));
    r.frame(false, &[end(2, 8, 92, 0.5)]);
    r.wait_end(false);
    assert_eq!(wavs(&r.dir).len(), 2);
}

#[test]
fn encrypted_and_silent_calls_leave_no_file() {
    let mut r = Rig::new("none");
    r.frame(true, &[dmr(2, 1, 2).field("encrypted", "yes")]);
    assert_eq!(r.row(2), RowAudio::None);
    r.rec.feed("2", &sound(0.5));
    r.frame(true, &[end(2, 1, 2, 0.5).field("encrypted", "yes")]);
    // a call with no sound (no codec)
    r.frame(true, &[dmr(1, 5, 6)]);
    r.rec.feed(MAIN, &AudioBlock { rate: 8000, channels: 1, samples: vec![0.0; 4000] });
    r.frame(true, &[end(1, 5, 6, 0.5)]);
    r.wait_end(true);
    assert!(wavs(&r.dir).is_empty(), "{:?}", wavs(&r.dir));
}

/// A decode of `ago` before now: a call that started that long ago.
fn ago(d: Decode, ago: Duration) -> Decode {
    Decode { time: SystemTime::now() - ago, ..d }
}

/// Feeds `secs` of sound to `stream` in pieces, a frame after each, as the engine and the app do in real time.
fn talk(r: &mut Rig, auto: bool, stream: &str, secs: f64) {
    for _ in 0..(secs / 0.1).round() as usize {
        r.rec.feed(stream, &sound(0.1));
        r.frame(auto, &[]);
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// DMR tells a call at its start and its end only. A call longer than the list's idle time (5 s) is saved whole,
/// when its end comes, as one file: not cut where the list would have let it go silent.
#[test]
fn a_call_longer_than_the_idle_time_is_saved_whole() {
    let mut r = Rig::new("long");
    // the call started 4.5 s ago (its start decode then), its sound goes on past 5 s
    r.frame(true, &[ago(dmr(1, 2620001, 9).field("voice", "on"), Duration::from_millis(4500))]);
    r.rec.feed("1", &sound(4.5));
    talk(&mut r, true, "1", 1.5);
    assert!(r.rec.busy(), "6 s in, the call is still on the air");
    assert!(wavs(&r.dir).is_empty(), "nothing saved before the end: {:?}", wavs(&r.dir));
    r.frame(true, &[end(1, 2620001, 9, 6.0)]);
    r.wait_end(true);
    let w = wavs(&r.dir);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!((secs_of(&w[0]) - 6.0).abs() < 0.05, "the whole call: {} s", secs_of(&w[0]));
    assert!(matches!(r.row(9), RowAudio::Saved(_)));
}

/// A mode that does not say it hears the voice: the list lets the call go silent 5 s after its decode, but the
/// recorder keeps it while its sound goes on, and ends it 2 s after the sound stops.
#[test]
fn a_call_goes_on_while_its_sound_does() {
    let mut r = Rig::new("sound");
    r.frame(false, &[ago(dmr(1, 5, 77), Duration::from_millis(4500))]);
    let id = r.id_of(77);
    r.calls.desk.as_ref().unwrap().lock().save.insert(id);
    r.rec.feed("1", &sound(4.5));
    talk(&mut r, false, "1", 1.5);
    assert!(!r.calls.find(id).unwrap().active, "the list let it go silent");
    assert!(r.rec.busy() && wavs(&r.dir).is_empty(), "the recorder did not: {:?}", wavs(&r.dir));
    // the sound stops: saved after the quiet time, with all its sound
    std::thread::sleep(Duration::from_millis(2100));
    r.frame(false, &[]);
    r.wait_end(false);
    let w = wavs(&r.dir);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!((secs_of(&w[0]) - 6.0).abs() < 0.05, "the whole call: {} s", secs_of(&w[0]));
}

/// Two calls with the same name parts (two slots to one talkgroup, no source heard) saved in the same frame: each
/// gets its own file, and a third saved later with the same name takes the next free one.
#[test]
fn calls_with_the_same_name_never_share_a_file() {
    let mut r = Rig::new("same");
    let call = |slot: u32| Decode::new(ModeId("dmr"), "group call").field("slot", slot).field("kind", "group").field("destination", 5);
    r.frame(true, &[call(1), call(2)]);
    for _ in 0..5 {
        r.rec.feed("1", &sound(0.2));
        r.rec.feed("2", &sound(0.1));
    }
    r.frame(true, &[call(1).field("duration_s", "1.0"), call(2).field("duration_s", "0.5")]);
    r.wait_end(true);
    let w = wavs(&r.dir);
    assert_eq!(w.len(), 2, "{w:?}");
    assert!(w.iter().any(|p| p.to_string_lossy().contains("_slot1_to_5") || p.to_string_lossy().contains("_slot1_TG5")), "{w:?}");
    assert_eq!(r.rec.status().0, 2);
    // the same name taken already on disk: the worker takes the next one
    let path = super::call_rec::call_path(std::path::Path::new(&r.dir), r.calls.find(r.id_of(5)).unwrap(), FREQ, "wav");
    let p2 = super::call_file::save_pcm(&[9000; 8000], 8000, &path, "{}", false).unwrap();
    let super::call_file::Done::Saved(p2, _) = p2 else { panic!("saved") };
    assert!(p2.to_string_lossy().ends_with("_2.wav"), "{}", p2.display());
    assert_eq!(wavs(&r.dir).len(), 3);
}

/// A recordings folder that cannot be made: the calls go to the default folder, as the other recordings, and the
/// note says so; a save that went through clears an error of before.
#[test]
fn a_folder_that_cannot_be_made_gives_way_to_the_default() {
    let mut r = Rig::new("nofolder");
    // a file where the folder should be: nothing can be made under it
    std::fs::create_dir_all(&r.dir).unwrap();
    let blocker = PathBuf::from(&r.dir).join("file");
    std::fs::write(&blocker, b"x").unwrap();
    let bad = blocker.join("rec").to_string_lossy().into_owned();
    let mut dir = bad.clone();
    let def = PathBuf::from(&r.dir).join("default").to_string_lossy().into_owned();
    super::call_rec::ready_for_test(&mut dir, &r.rec, &def);
    assert_eq!(dir, def, "moved to the default folder");
    assert!(r.rec.status().3.contains("cannot be used"), "{:?}", r.rec.status().3);
    // an error of before goes when a call is saved
    r.dir = PathBuf::from(&r.dir).join("good").to_string_lossy().into_owned();
    r.frame(true, &[dmr(1, 7, 8)]);
    r.rec.feed("1", &sound(0.5));
    r.frame(true, &[end(1, 7, 8, 0.5)]);
    r.wait_end(true);
    assert_eq!(wavs(&r.dir).len(), 1);
    assert_eq!(r.rec.status().3, "", "the old note is gone");
}

/// The app closes during a call with Record each call on: the call is saved with the sound it has, and the
/// worker has written it when `finish_by` returns.
#[test]
fn a_call_on_the_air_when_the_app_closes_is_saved() {
    let mut r = Rig::new("exit");
    r.frame(true, &[dmr(1, 2620001, 9).field("voice", "on")]);
    r.rec.feed("1", &sound(1.2));
    r.frame(true, &[]);
    assert!(r.rec.busy() && wavs(&r.dir).is_empty());
    r.rec.ask_finish();
    r.rec.ask_finish(); // told twice
    r.rec.finish_by(std::time::Instant::now() + std::time::Duration::from_secs(20));
    let w = wavs(&r.dir);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!((secs_of(&w[0]) - 1.2).abs() < 0.05, "{} s", secs_of(&w[0]));
    // the receiver gave no length: it is that of the sound
    let j = std::fs::read_to_string(w[0].with_extension("json")).unwrap();
    assert!(j.contains("\"length_s\": 1.2") && j.contains("\"audio_s\": 1.2"), "{j}");
}

/// A stop of the receiver, or an end that never comes: the file says how long its sound is.
#[test]
fn a_call_without_an_end_has_the_length_of_its_sound() {
    let mut r = Rig::new("no-end");
    r.frame(true, &[ago(dmr(1, 2620001, 9).field("voice", "on"), Duration::from_secs(1))]);
    // Four seconds held, but only one second of speech plus the 0.2 s lead and 0.3 s tail are saved.
    let mut block = sound(4.0);
    block.samples.fill(0.0);
    block.samples[8000..16000].fill(0.4);
    r.rec.feed("1", &block);
    r.frame(true, &[]);
    r.calls.scope(false, None, 0.0);
    std::thread::sleep(Duration::from_millis(2100));
    r.frame(true, &[]);
    r.wait_end(true);
    r.frame(true, &[]); // the list reads the writer's result from the desk
    let w = wavs(&r.dir);
    let j = std::fs::read_to_string(w[0].with_extension("json")).unwrap();
    assert!(j.contains("\"length_s\": 1.50"), "{j}");
    assert_eq!(secs_of(&w[0]), 1.5);
    assert_eq!(r.calls.calls().next().unwrap().length_s(), Some(1.5));
    assert_eq!(r.calls.csv().lines().nth(1).unwrap().split(',').nth(5), Some("1.50"));
}

/// Each receiver of the window has its own desk: a call of RX 2 does not show or save on RX 1's call of the same id.
#[test]
fn two_receivers_do_not_share_their_calls() {
    let mut a = Rig::new("rx1");
    let mut b = Rig::new("rx2");
    assert!(!a.calls.desk.as_ref().unwrap().same(b.calls.desk.as_ref().unwrap()));
    a.frame(false, &[dmr(1, 1, 10)]);
    b.frame(false, &[dmr(1, 2, 20)]);
    assert_eq!(a.id_of(10), b.id_of(20), "ids start at 1 in each list");
    b.calls.desk.as_ref().unwrap().lock().save.insert(b.id_of(20));
    a.rec.feed("1", &sound(0.5));
    b.rec.feed("1", &sound(0.5));
    a.frame(false, &[end(1, 1, 10, 0.5)]);
    b.frame(false, &[end(1, 2, 20, 0.5)]);
    a.wait_end(false);
    b.wait_end(false);
    assert!(wavs(&a.dir).is_empty(), "RX 1 saved nothing: {:?}", wavs(&a.dir));
    assert_eq!(wavs(&b.dir).len(), 1);
    assert!(matches!(a.row(10), RowAudio::Save(_)), "{:?}", a.row(10));
}

/// A real recording (or the test signal), paced as the radio would give it:
/// `CALLREC_FILE=x.sigmf-data CALLREC_OFFSET=<Hz> CALLREC_CODECS=<folder of rusty-air-sdr-codec-ambe2>
/// RUSTYAIRSDR_CODEC_HOST=<rusty-air-sdr-codec-host> cargo test -p rusty-air-sdr-app --lib on_a_recording -- --ignored --nocapture`
#[test]
#[ignore = "needs a recording and a codec"]
fn on_a_recording() {
    use rusty_air_sdr_core::SourceKind;
    use rusty_air_sdr_engine::{Engine, EngineConfig};
    // no file: the built-in DMR test signal (a clear call, an encrypted call, messages), 20 s
    let file = std::env::var("CALLREC_FILE").ok();
    let offset: f64 = std::env::var("CALLREC_OFFSET").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let _codecs = rusty_air_sdr_codecs::install_system(std::env::var_os("CALLREC_CODECS").map(PathBuf::from));
    let dir = tmp("real");
    let mut d = dir.to_string_lossy().into_owned();
    let cfg = EngineConfig {
        source: match &file {
            Some(f) => SourceKind::File { path: f.clone(), rate: None, center: None, looped: false },
            None => SourceKind::TestSignal(ModeId("dmr")),
        },
        mode: ModeId("dmr"),
        offset,
        audio: false,
        unpaced: false,
        ..EngineConfig::default()
    };
    let engine = Engine::spawn(cfg, true);
    let mut list = CallsPanel::with_desk(CallDesk::default());
    let mut rec = CallRecorder::with_desk(list.desk.clone().unwrap());
    engine.add_tap(rec.tap());
    let mut calls = 0;
    loop {
        let idle = engine.is_idle() || (file.is_none() && engine.stream_seconds() > 20.0);
        let decodes = engine.take_decodes(10_000);
        for x in decodes.iter().filter(|x| x.fields.iter().any(|f| f.0 == "source")) {
            calls += 1;
            println!("{:>6.2} s  {}", engine.stream_seconds(), x.summary);
        }
        let snap = engine.snapshot();
        list.scope(snap.running, snap.mode, snap.center + snap.offset);
        list.push(&decodes);
        list.tick(SystemTime::now());
        list.publish(SystemTime::now());
        let was = rec.status().1;
        rec.tick(true, &mut d, false, snap.center + snap.offset);
        if was != rec.status().1 {
            println!("{:>6.2} s  recording {:?}", engine.stream_seconds(), rec.status().1);
        }
        if idle {
            break;
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    // the receiver stopped: the last calls end
    list.scope(false, None, 0.0);
    list.publish(SystemTime::now());
    rec.tick(true, &mut d, false, 0.0);
    std::thread::sleep(Duration::from_millis(600));
    rec.tick(true, &mut d, false, 0.0);
    rec.flush();
    println!("{calls} call decodes");
    for w in wavs(&d) {
        let a = read_wav(&w).unwrap();
        println!("{}  {:.2} s", w.display(), a.frames() as f64 / f64::from(a.rate.max(1)));
        println!("{}", std::fs::read_to_string(w.with_extension("json")).unwrap_or_default());
    }
}

/// The time for the last files is over and the queue was full: the save still goes to the worker.
#[test]
fn a_save_that_waits_is_handed_over_after_the_deadline() {
    let mut r = Rig::new("late");
    r.frame(true, &[dmr(1, 2620001, 9).field("voice", "on")]);
    r.rec.feed("1", &sound(1.2));
    r.frame(true, &[]);
    r.rec.with_full_queue(CallRecorder::ask_finish);
    r.rec.finish_by(std::time::Instant::now());
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while wavs(&r.dir).is_empty() {
        assert!(std::time::Instant::now() < end, "the call is lost");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[path = "wide_call_tests.rs"]
mod wide;
