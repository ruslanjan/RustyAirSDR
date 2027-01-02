// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The call recorder: the sound of every call of the Calls tab is held in memory while it is on the air and a while
//! after, so that any call can be saved, also two at once (the two DMR time slots, trunked calls), as a WAV or MP3
//! file with a JSON file of its details, in `<recordings>/Calls/<date>/`, named by the time (UTC), the mode, the
//! frequency, the talkgroup or destination and the source (as the C++ voice monitor's "Record calls").
//!
//! A call is on the air while the Calls list has it on the air, and also while its stream still gives sound (a call
//! the list ended because no decode came for a while, but whose voice goes on): it ends [`QUIET`] after its last
//! sound. A call is saved when it ends if "Record each call" is on or the user pressed Record on its row; an ended call
//! whose sound is still held is saved when the user presses Save. Encrypted calls are never decoded, so never saved.
//!
//! The calls are the app's list ([`crate::widgets::calls::desk`]). An engine tap copies the sound to a worker
//! thread, which holds it and writes the files ([`super::call_file`]); this side says which call each sound belongs
//! to and when a call is to be saved. The window never waits for the worker: what it has to say waits in a queue
//! while the worker is busy (a slow disk), and the worker picks a free file name when it writes.
//!
//! Each receiver of the window (RX 1, RX 2 ...) has its own list, so its own desk and its own recorder. When the
//! receiver or the app closes, the calls on the air that are to be saved are saved with the sound they have so far.

use super::call_file::{Done, MAIN, Tapes, json_str};
use crate::widgets::calls::desk::{CallDesk, Tape};
use crate::widgets::calls::{Call, End};
use rusty_air_sdr_audio::timefmt::Utc;
use rusty_air_sdr_core::AudioBlock;
use rusty_air_sdr_engine::{Tap, TapCtx, TapEvent, TapMask};
use rusty_air_sdr_modes::registry;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// After the end of a call, the sound still in the pipeline goes into its file for this long.
const END_TAIL: Duration = Duration::from_millis(500);
/// A call the list no longer has on the air (and whose end did not come) is still recorded until its sound has been
/// quiet this long.
const QUIET: Duration = Duration::from_secs(2);

enum Msg {
    Audio(String, AudioBlock),
    Route(HashMap<String, u64>),
    Save { id: u64, path: PathBuf, json: String, mp3: bool },
    Drop(u64),
    /// Everything before is done: say so and stop.
    Quit(SyncSender<()>),
    #[cfg(test)]
    Sync(SyncSender<()>),
}

type SaveResult = Result<(PathBuf, f64), String>;

#[derive(Default)]
struct Shared {
    files: AtomicU64,
    last_file: Mutex<String>,
    error: Mutex<String>,
    /// A save failed since the folder was last checked.
    failed: AtomicBool,
    /// Duration and completed audio of each buffered call.
    held: Mutex<HashMap<u64, Tape>>,
    /// When sound last came for each call.
    heard: Mutex<HashMap<u64, Instant>>,
    /// What saving each call gave.
    results: Mutex<HashMap<u64, SaveResult>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The recorder of the calls. Keep it for the life of the app.
pub(super) struct CallRecorder {
    tx: SyncSender<Msg>,
    shared: Arc<Shared>,
    desk: CallDesk,
    /// The frequency each call was heard on.
    freq: HashMap<u64, f64>,
    /// When each call was first seen over.
    ending: HashMap<u64, Instant>,
    /// The calls handed to the writer or dropped.
    done: HashSet<u64>,
    route: HashMap<String, u64>,
    /// The calls being recorded now (they are saved when they end).
    recording: Vec<String>,
    /// What waits for room in the worker's queue, in order.
    pending: VecDeque<Msg>,
    /// The recordings folder that was last made ready for a save.
    checked: Option<String>,
    /// The last settings of [`Self::tick`]: "Record each call", the folder, MP3, the frequency.
    last: (bool, String, bool, f64),
    worker: Option<std::thread::JoinHandle<()>>,
    /// After [`Self::ask_finish`]: the worker says here that it has done all.
    quit: Option<Receiver<()>>,
}

impl Default for CallRecorder {
    /// A recorder with a desk of its own (the app hands it the desk of its Calls tab, [`Self::set_desk`]).
    fn default() -> Self {
        CallRecorder::with_desk(CallDesk::default())
    }
}

fn work(rx: &Receiver<Msg>, s: &Shared) {
    let mut t = Tapes::default();
    while let Ok(m) = rx.recv() {
        let mut next = Some(m);
        let mut changed = false;
        // a batch: the sound of a frame, then what is held is told once
        while let Some(m) = next.take() {
            match m {
                Msg::Audio(stream, b) => {
                    t.audio(&stream, &b, Instant::now());
                    changed = true;
                }
                Msg::Route(r) => {
                    t.set_route(r);
                    changed = true;
                }
                Msg::Save { id, path, json, mp3 } => {
                    let r = match t.save(id, &path, &json, mp3) {
                        Ok(Done::Saved(p, secs)) => {
                            s.files.fetch_add(1, Ordering::Relaxed);
                            // a save went through: an error of before is over
                            lock(&s.error).clear();
                            *lock(&s.last_file) = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            Ok((p, secs))
                        }
                        Ok(Done::Silent) => Err("no sound".to_owned()),
                        Err(e) => {
                            *lock(&s.error) = format!("call recording: {e}");
                            s.failed.store(true, Ordering::Relaxed);
                            Err(e.to_string())
                        }
                    };
                    lock(&s.results).insert(id, r);
                    changed = true;
                }
                Msg::Drop(id) => {
                    t.drop_call(id);
                    changed = true;
                }
                Msg::Quit(ack) => {
                    let _ = ack.send(());
                    return;
                }
                #[cfg(test)]
                Msg::Sync(tx) => {
                    *lock(&s.held) = t.held();
                    *lock(&s.heard) = t.heard();
                    let _ = tx.send(());
                }
            }
            next = rx.try_recv().ok();
        }
        if changed {
            *lock(&s.held) = t.held();
            *lock(&s.heard) = t.heard();
        }
    }
}

struct CallTap {
    tx: SyncSender<Msg>,
}

impl Tap for CallTap {
    fn name(&self) -> &str {
        "call recorder"
    }
    fn wants(&self) -> TapMask {
        TapMask::AUDIO | TapMask::STREAMS
    }
    fn event(&mut self, ev: &TapEvent<'_>, _ctx: &mut TapCtx) {
        // lost quietly when the worker is behind (a slow disk): the call goes on
        match ev {
            TapEvent::Audio(a) => {
                let _ = self.tx.try_send(Msg::Audio(MAIN.to_owned(), (*a).clone()));
            }
            TapEvent::StreamAudio(a) => {
                let _ = self.tx.try_send(Msg::Audio(a.stream.clone(), a.block.clone()));
            }
            _ => {}
        }
    }
}

/// A file-name part: letters, digits and '-', the rest '_'.
fn part(s: &str) -> String {
    s.trim().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

fn known(v: &str) -> bool {
    !matches!(v.trim(), "" | "?" | "-1" | "-")
}

/// `<dir>/Calls/2026-12-11/180700_dmr_403.775MHz_slot1_TG9_from_2620001.wav` (UTC; `ext` is wav or mp3). The worker
/// adds `_2`, `_3` ... when the name is taken.
pub(super) fn call_path(dir: &Path, c: &Call, freq_hz: f64, ext: &str) -> PathBuf {
    let t = Utc::from_system(c.start);
    let mut stem = format!("{}_{}", t.time_compact(), part(c.mode.0));
    if freq_hz > 0.0 && freq_hz.is_finite() {
        stem += &format!("_{:.3}MHz", freq_hz / 1e6);
    }
    if known(&c.slot) {
        stem += &format!("_slot{}", part(&c.slot));
    }
    if known(&c.to) {
        stem += &if c.group { format!("_TG{}", part(&c.to)) } else { format!("_to_{}", part(&c.to)) };
    } else if known(&c.call_id) {
        stem += &format!("_call{}", part(&c.call_id));
    }
    if known(&c.from) {
        stem += &format!("_from_{}", part(&c.from));
    }
    dir.join("Calls").join(t.date_iso()).join(format!("{stem}.{ext}"))
}

/// Makes the recordings folder ready before a save: once per folder, and again after a save failed. A folder that
/// cannot be made (a drive that is gone, a read-only folder of an older version on Android) or an empty field gives
/// way to the default folder, as for the other recordings.
fn ready(dir: &mut String, checked: &mut Option<String>, s: &Shared) {
    if crate::filedlg::ask_shared_dir().is_some() {
        super::use_shared(dir);
    }
    ready_or(dir, checked, s, || super::default_dir("Recordings"));
}

fn ready_or(dir: &mut String, checked: &mut Option<String>, s: &Shared, def: impl Fn() -> String) {
    let failed = s.failed.swap(false, Ordering::Relaxed);
    if !failed && checked.as_deref() == Some(dir.as_str()) {
        return;
    }
    if dir.trim().is_empty() {
        *dir = def();
    }
    match super::ready_dir_or(dir, def()) {
        Ok(Some(moved)) => *lock(&s.error) = moved,
        Ok(None) => {}
        Err(e) => *lock(&s.error) = format!("call recording: {e}"),
    }
    *checked = Some(dir.clone());
}

/// [`ready`] for a test.
#[cfg(test)]
pub(super) fn ready_for_test(dir: &mut String, r: &CallRecorder, def: &str) {
    ready_or(dir, &mut None, &r.shared, || def.to_owned());
}

/// The details of a call, for the JSON file (`audio_s` and `file`, and a `length_s` of 0, are filled in by the writer).
pub(super) fn call_json(c: &Call, freq_hz: f64, end: SystemTime) -> String {
    let opt = |v: &str| if known(v) { json_str(v) } else { "null".into() };
    let mut j = String::from("{\n");
    j += &format!("  \"mode\": {},\n  \"mode_name\": {},\n", json_str(c.mode.0), json_str(registry::name(c.mode)));
    j += &format!("  \"frequency_hz\": {freq_hz:.0},\n");
    j += &format!("  \"name\": {},\n  \"to\": {},\n  \"from\": {},\n  \"group\": {},\n", json_str(&c.name()), opt(&c.to), opt(&c.from), c.group);
    j += &format!("  \"slot\": {},\n  \"call_id\": {},\n  \"network\": {},\n", opt(&c.slot), opt(&c.call_id), opt(&c.network));
    j += &format!("  \"emergency\": {},\n", c.emergency);
    j += &format!("  \"start_utc\": {},\n  \"end_utc\": {},\n", json_str(&crate::format::iso_utc(c.start)), json_str(&crate::format::iso_utc(end)));
    // without a length from the receiver it is that of the sound, which the writer knows
    j += &c.duration_s.map_or("  \"length_s\": 0,\n".into(), |s| format!("  \"length_s\": {s:.2},\n"));
    if let Some(e) = c.errors_pct {
        j += &format!("  \"errors_pct\": {e:.1},\n");
    }
    j += "  \"details\": {";
    let d: Vec<String> = c.details.iter().map(|(k, v)| format!("{}: {}", json_str(k), json_str(v))).collect();
    j += &d.join(", ");
    j += "},\n  \"audio_s\": 0,\n  \"file\": \"\"\n}\n";
    j
}

/// A call whose sound is heard here now (`now`: the wall clock; a list that is not updated any more ends its calls).
/// `sounding`: its stream gave sound in the last [`QUIET`], so a call the list let go silent goes on until its end.
fn on_air(c: &Call, now: SystemTime, sounding: bool) -> bool {
    let recent = now.duration_since(c.last).map_or(true, |t| t <= c.idle_after());
    c.end == End::Open && !c.encrypted && !c.elsewhere() && ((c.active && recent) || sounding)
}

impl CallRecorder {
    /// A recorder of the calls of `desk`.
    pub(super) fn with_desk(desk: CallDesk) -> Self {
        let (tx, rx) = sync_channel(1024);
        let shared = Arc::new(Shared::default());
        let s = shared.clone();
        let worker = std::thread::Builder::new().name("rusty-air-sdr-callrec".into()).spawn(move || work(&rx, &s)).ok();
        CallRecorder {
            tx,
            shared,
            desk,
            freq: HashMap::new(),
            ending: HashMap::new(),
            done: HashSet::new(),
            route: HashMap::new(),
            recording: Vec::new(),
            pending: VecDeque::new(),
            checked: None,
            last: (false, String::new(), false, 0.0),
            worker,
            quit: None,
        }
    }

    /// Reads the calls of `desk` from now on (the desk of the app's Calls tab: one per receiver).
    pub(super) fn set_desk(&mut self, desk: CallDesk) {
        self.desk = desk;
    }

    /// Hands what waits to the worker, as far as its queue has room; the rest waits for the next frame.
    fn deliver(&mut self) {
        while let Some(m) = self.pending.pop_front() {
            match self.tx.try_send(m) {
                Ok(()) => {}
                Err(TrySendError::Full(m)) => {
                    self.pending.push_front(m);
                    return;
                }
                Err(TrySendError::Disconnected(_)) => {
                    self.pending.clear();
                    return;
                }
            }
        }
    }

    pub(super) fn tap(&self) -> Box<dyn Tap> {
        Box::new(CallTap { tx: self.tx.clone() })
    }

    pub(super) fn desk(&self) -> &CallDesk {
        &self.desk
    }

    /// Files saved, the calls being recorded, the last file, the last error.
    pub(super) fn status(&self) -> (u64, Vec<String>, String, String) {
        (self.shared.files.load(Ordering::Relaxed), self.recording.clone(), lock(&self.shared.last_file).clone(), lock(&self.shared.error).clone())
    }

    /// A call is being recorded now.
    pub(super) fn busy(&self) -> bool {
        !self.recording.is_empty()
    }

    /// A new engine: the calls of before end by themselves (the list ends them).
    pub(super) fn reset(&mut self) {
        self.route.clear();
        self.pending.push_back(Msg::Route(HashMap::new()));
        self.deliver();
    }

    /// The app or the receiver closes: the calls on the air that are to be saved (Record each call, Record on the
    /// row) and those that just ended are saved now with the sound they have. Does not wait for the worker.
    pub(super) fn ask_finish(&mut self) {
        if self.worker.is_none() || self.quit.is_some() {
            return;
        }
        self.recording.clear();
        let (auto, mut dir, mp3, freq_hz) = self.last.clone();
        {
            let d = self.desk.lock();
            let mut checked = self.checked.clone();
            for c in &d.calls {
                let wanted = (auto && !c.elsewhere()) || d.save.contains(&c.id);
                if !wanted || c.encrypted || c.elsewhere() || !c.has_audio_route() || self.done.contains(&c.id) {
                    continue;
                }
                ready(&mut dir, &mut checked, &self.shared);
                let f = self.freq.get(&c.id).copied().unwrap_or(freq_hz);
                let path = call_path(Path::new(&dir), c, f, if mp3 { "mp3" } else { "wav" });
                self.pending.push_back(Msg::Save { id: c.id, path, json: call_json(c, f, SystemTime::now()), mp3 });
                self.done.insert(c.id);
            }
        }
        let (ack, done) = sync_channel(1);
        self.pending.push_back(Msg::Quit(ack));
        self.quit = Some(done);
        self.deliver();
    }

    /// [`Self::ask_finish`], and waits at most until `until` for the files (what waits is handed over once more
    /// also when that is past). After that the worker is left alone: a
    /// call that it did not write by the end of the process is lost.
    pub(super) fn finish_by(&mut self, until: Instant) {
        self.ask_finish();
        let (Some(worker), Some(done)) = (self.worker.take(), self.quit.take()) else { return };
        self.deliver();
        while !self.pending.is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
            self.deliver();
        }
        if done.recv_timeout(until.saturating_duration_since(Instant::now())).is_ok() {
            let _ = worker.join();
        }
    }

    /// Each frame. `auto`: "Record each call"; `dir`: the recordings folder; `mp3`: save as MP3; `freq_hz`: where
    /// the receiver listens.
    /// The folder may be changed to the default one when it cannot be made.
    pub(super) fn tick(&mut self, auto: bool, dir: &mut String, mp3: bool, freq_hz: f64) {
        self.last = (auto, dir.clone(), mp3, freq_hz);
        let now = Instant::now();
        let wall = SystemTime::now();
        let mut msgs = Vec::new();
        {
            let mut d = self.desk.lock();
            d.attached = true;
            d.auto = auto;
            d.dir.clone_from(dir);
            let heard = lock(&self.shared.heard).clone();
            let sounding = |c: &Call| heard.get(&c.id).is_some_and(|t| now.saturating_duration_since(*t) < QUIET);
            let live = |c: &Call| c.has_audio_route() && on_air(c, wall, sounding(c));
            // the call of each stream: the newest call on the air of each slot, and the newest of all for the one sound
            let mut route: HashMap<String, (u64, SystemTime)> = HashMap::new();
            for c in &d.calls {
                if let Some(hz) = c.wide_freq_hz {
                    // One wide stream belongs only to this transmission. Allow queued audio
                    // to arrive after release, even if start and end came in the same frame.
                    if let Some(key) = &c.wide_stream
                        && !c.encrypted && !c.elsewhere()
                        && (live(c) || self.ending.get(&c.id).is_none_or(|t| now.duration_since(*t) < END_TAIL))
                    {
                        self.freq.insert(c.id, hz);
                        route.insert(key.clone(), (c.id, c.last));
                    }
                    continue;
                }
                if !live(c) { continue; }
                self.freq.entry(c.id).or_insert(freq_hz);
                // A TETRA setup or grant alone doesn't own the slot. Wait for
                // its voice start, with the first samples kept in pre-roll.
                if c.mode.0 == "tetra" && !c.voice {
                    continue;
                }
                let keys = if c.slot.is_empty() { vec![MAIN.to_owned()] } else { vec![MAIN.to_owned(), c.slot.clone()] };
                for k in keys {
                    let e = route.entry(k).or_insert((c.id, c.last));
                    if c.last > e.1 {
                        *e = (c.id, c.last);
                    }
                }
            }
            let route: HashMap<String, u64> = route.into_iter().map(|(k, v)| (k, v.0)).collect();
            if route != self.route {
                self.route.clone_from(&route);
                msgs.push(Msg::Route(route));
            }
            self.recording.clear();
            let ids: HashSet<u64> = d.calls.iter().map(|c| c.id).collect();
            for c in &d.calls {
                let id = c.id;
                let wanted = c.has_audio_route() && ((auto && !c.elsewhere()) || d.save.contains(&id));
                if self.done.contains(&id) {
                    continue;
                }
                if c.encrypted {
                    msgs.push(Msg::Drop(id));
                    self.done.insert(id);
                    continue;
                }
                if live(c) {
                    self.ending.remove(&id);
                    if wanted {
                        self.recording.push(c.name());
                    }
                    continue;
                }
                let t = *self.ending.entry(id).or_insert(now);
                if !wanted {
                    continue;
                }
                if now.duration_since(t) < END_TAIL {
                    self.recording.push(c.name());
                    continue;
                }
                ready(dir, &mut self.checked, &self.shared);
                let f = self.freq.get(&id).copied().unwrap_or(freq_hz);
                let path = call_path(Path::new(dir.as_str()), c, f, if mp3 { "mp3" } else { "wav" });
                msgs.push(Msg::Save { id, path, json: call_json(c, f, SystemTime::now()), mp3 });
                self.done.insert(id);
            }
            d.dir.clone_from(dir);
            self.last.1.clone_from(dir);
            // what is held of each call, for the rows of the Calls tab
            let mut tapes = lock(&self.shared.held).clone();
            let mut results = lock(&self.shared.results);
            results.retain(|id, _| ids.contains(id));
            for (&id, result) in results.iter() {
                let tape = tapes.entry(id).or_default();
                match result {
                    Ok(saved) => tape.saved = Some(saved.clone()),
                    Err(e) => tape.error = Some(e.clone()),
                }
            }
            d.tapes = tapes;
            d.save.retain(|id| ids.contains(id));
            self.freq.retain(|id, _| ids.contains(id));
            self.ending.retain(|id, _| ids.contains(id));
            self.done.retain(|id| ids.contains(id));
        }
        // the routes and the saves are never dropped, and the window never waits for room: they wait in order
        self.pending.extend(msgs);
        self.deliver();
    }
}

#[cfg(test)]
#[path = "call_rec_probe.rs"]
mod probe;
