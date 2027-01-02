// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The sound of the calls, held in a bounded replay buffer (as the C++ voice monitor, but for several calls at
//! once): the receiver's sound goes to the call it belongs to. A receiver that hears several calls at the same time
//! (the two time slots of DMR) gives the sound of each ([`rusty_air_sdr_core::codec::StreamAudio`], named by the slot);
//! the others give one sound, which belongs to their newest call. Which call each sound belongs to is said by the
//! recorder ([`super::call_rec`]) from the list of calls.
//!
//! A saved call is a 16-bit mono WAV or an MP3, with a JSON file of its details beside it. The silence before the
//! first word and after the last is cut; a call with no sound leaves no file. Runs on the recorder's worker: no egui.

use rusty_air_sdr_audio::recorder::Mp3Writer;
use rusty_air_sdr_audio::wav::{pcm16_header, to_i16};
use rusty_air_sdr_core::AudioBlock;
use crate::widgets::calls::desk::{Clip, Tape};
use std::sync::Arc;
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A sample above this (about -50 dBFS) is sound, not the silence of a decoder between frames.
const LOUD: u16 = 100;
/// Sound kept from before the call was known (its first decode comes a little after its first word), seconds.
const PRE_ROLL_S: f64 = 1.0;
/// The pre-roll is used only when its last sound came this recently: older sound is the end of the call before.
const PRE_FRESH: Duration = Duration::from_millis(1000);
/// Kept before the first and after the last loud sample, seconds.
const LEAD_S: f64 = 0.2;
const TAIL_S: f64 = 0.3;
/// The most sound held of one call, and of all, in samples (16 bits each): 64 MB in all.
const MAX_CALL: usize = 16 << 20;
const MAX_ALL: usize = 32 << 20;
/// The one sound of a receiver is not used for a call while the sound of its slots comes.
const STREAMS_FRESH: Duration = Duration::from_millis(1000);

/// The name of the receiver's one sound among the streams.
pub(super) const MAIN: &str = "";

/// The sound of one call.
#[derive(Default)]
struct Buf {
    rate: u32,
    pcm: Arc<Vec<i16>>,
    /// Samples of sound (not silence) in it.
    loud: usize,
    /// When the last block with sound came.
    heard: Option<Instant>,
}

#[derive(Default)]
struct Pre {
    rate: u32,
    pcm: VecDeque<i16>,
    at: Option<Instant>,
}

/// What a saved call left.
#[derive(Debug, PartialEq)]
pub(super) enum Done {
    /// The sound file and the length of its sound, seconds.
    Saved(PathBuf, f64),
    /// The call had no sound: no file.
    Silent,
}

/// The sound of the calls.
#[derive(Default)]
pub(super) struct Tapes {
    bufs: HashMap<u64, Buf>,
    /// Sum of the PCM lengths in `bufs`. Pre-roll counts only once a call claims it.
    retained_samples: usize,
    /// The calls in the order their sound started (the oldest goes first when memory is full).
    order: VecDeque<u64>,
    /// The call of each stream ([`MAIN`] or a slot).
    route: HashMap<String, u64>,
    pre: HashMap<String, Pre>,
    streams_at: Option<Instant>,
}

fn mono(b: &AudioBlock) -> Vec<i16> {
    let ch = usize::from(b.channels.max(1));
    b.samples.chunks_exact(ch).map(|f| to_i16(f.iter().sum::<f32>() / ch as f32)).collect()
}

fn loud(pcm: &[i16]) -> usize {
    pcm.iter().filter(|s| s.unsigned_abs() > LOUD).count()
}

impl Tapes {
    /// The calls of the streams, from the recorder. A stream with no call keeps its last second as the pre-roll.
    pub(super) fn set_route(&mut self, route: HashMap<String, u64>) {
        // A short transmission can finish before the UI first publishes its row.
        // Its unique key lets us claim that pre-roll without a later audio block.
        let now = Instant::now();
        for (key, &id) in &route {
            if key.starts_with("wide:") && let Some(mut pre) = self.pre.remove(key)
                && pre.at.is_some_and(|at| now.saturating_duration_since(at) <= PRE_FRESH)
            {
                self.append(id, pre.rate, pre.pcm.make_contiguous(), now);
            }
        }
        self.route = route;
        self.trim();
    }

    /// A block of sound of a stream ([`MAIN`]: the receiver's one sound).
    pub(super) fn audio(&mut self, stream: &str, b: &AudioBlock, now: Instant) {
        if b.rate == 0 || b.samples.is_empty() {
            return;
        }
        if stream == MAIN {
            if self.streams_at.is_some_and(|t| now.duration_since(t) < STREAMS_FRESH) {
                return;
            }
        } else if stream.starts_with("wide:") {
            // Background calls never displace the main receiver or own a bare slot.
            if let Some(&id) = self.route.get(stream) {
                self.append(id, b.rate, &mono(b), now);
                self.trim();
                return;
            }
            if !self.pre.contains_key(stream) {
                self.pre.retain(|key, p| !key.starts_with("wide:")
                    || p.at.is_some_and(|at| now.saturating_duration_since(at) <= PRE_FRESH));
                // At 8 kHz mono cap orphan pre-roll at 128 seconds of samples.
                if self.pre.len() >= 128 { return; }
            }
        } else {
            self.streams_at = Some(now);
        }
        let pcm = mono(b);
        let pre = self.pre.entry(stream.to_owned()).or_default();
        if pre.rate != b.rate || pre.at.is_none_or(|t| now.duration_since(t) > PRE_FRESH) {
            pre.pcm.clear();
            pre.rate = b.rate;
        }
        pre.at = Some(now);
        let Some(&id) = self.route.get(stream) else {
            pre.pcm.extend(&pcm);
            let extra = pre.pcm.len().saturating_sub((PRE_ROLL_S * f64::from(b.rate)) as usize);
            pre.pcm.drain(..extra);
            return;
        };
        if !pre.pcm.is_empty() {
            let held: Vec<_> = pre.pcm.drain(..).collect();
            self.append(id, b.rate, &held, now);
        }
        self.append(id, b.rate, &pcm, now);
        self.trim();
    }

    fn append(&mut self, id: u64, rate: u32, pcm: &[i16], now: Instant) {
        if !self.bufs.contains_key(&id) {
            self.order.push_back(id);
            self.bufs.insert(id, Buf { rate, ..Default::default() });
        }
        let buf = self.bufs.get_mut(&id).expect("just made");
        // the rate of a call does not change; a stray block of another rate is dropped
        if buf.rate != rate {
            return;
        }
        let room = MAX_CALL.saturating_sub(buf.pcm.len());
        let part = &pcm[..pcm.len().min(room)];
        if part.is_empty() {
            return; // Do not copy a shared clip just to append nothing.
        }
        let n = loud(part);
        buf.loud += n;
        if n > 0 {
            buf.heard = Some(now);
        }
        Arc::make_mut(&mut buf.pcm).extend_from_slice(part);
        self.retained_samples += part.len();
    }

    fn remove_buf(&mut self, id: u64) {
        if let Some(b) = self.bufs.remove(&id) {
            self.retained_samples -= b.pcm.len();
        }
    }

    /// Frees the oldest calls that no stream feeds when all the sound held is over [`MAX_ALL`].
    fn trim(&mut self) {
        let mut i = 0;
        while self.retained_samples > MAX_ALL && i < self.order.len() {
            let id = self.order[i];
            if self.route.values().any(|r| *r == id) {
                i += 1;
                continue;
            }
            self.order.remove(i);
            self.remove_buf(id);
        }
    }

    /// Share completed clips without copying the samples on every audio block.
    pub(super) fn held(&self) -> HashMap<u64, Tape> {
        self.bufs.iter().filter(|(_, b)| b.loud > 0 && b.rate > 0).map(|(&id, b)| {
            let clip = (!self.route.values().any(|&r| r == id)).then(|| Clip { rate: b.rate, pcm: b.pcm.clone() });
            (id, Tape { secs: b.pcm.len() as f64 / f64::from(b.rate), clip, ..Default::default() })
        }).collect()
    }

    /// When sound last came for each call that had some.
    pub(super) fn heard(&self) -> HashMap<u64, Instant> {
        self.bufs.iter().filter_map(|(id, b)| b.heard.map(|t| (*id, t))).collect()
    }

    /// The sound of a call is not wanted (it turned out encrypted).
    pub(super) fn drop_call(&mut self, id: u64) {
        self.remove_buf(id);
        self.order.retain(|x| *x != id);
    }

    /// Writes a call to `path` (.wav, or .mp3 when `mp3`) with `json` beside it (its `"file"` and `"audio_s"`,
    /// and a `"length_s"` of 0, are filled in here). Replay uses the same bounded cache after saving.
    pub(super) fn save(&mut self, id: u64, path: &Path, json: &str, mp3: bool) -> std::io::Result<Done> {
        let Some(b) = self.bufs.get(&id) else { return Ok(Done::Silent) };
        save_pcm(&b.pcm, b.rate, path, json, mp3)
    }
}

/// The sound between the first and the last word (with a lead and a tail), or nothing.
fn words(pcm: &[i16], rate: u32) -> &[i16] {
    let is_loud = |s: &i16| s.unsigned_abs() > LOUD;
    let (Some(first), Some(last)) = (pcm.iter().position(is_loud), pcm.iter().rposition(is_loud)) else { return &[] };
    let from = first.saturating_sub((LEAD_S * f64::from(rate)) as usize);
    let to = (last + 1 + (TAIL_S * f64::from(rate)) as usize).min(pcm.len());
    &pcm[from..to]
}

impl Clip {
    pub(crate) fn words(&self) -> &[i16] {
        words(&self.pcm, self.rate)
    }
}

/// Writes the words of `pcm` to `path` (its extension becomes .mp3 when `mp3`), and `json` beside it.
pub(super) fn save_pcm(pcm: &[i16], rate: u32, path: &Path, json: &str, mp3: bool) -> std::io::Result<Done> {
    let w = words(pcm, rate);
    if w.is_empty() || rate == 0 {
        return Ok(Done::Silent);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let path = claim(&if mp3 { path.with_extension("mp3") } else { path.with_extension("wav") })?;
    if let Err(e) = write_words(w, rate, &path, mp3) {
        // the name was taken for this call: give it back
        let _ = std::fs::remove_file(&path);
        return Err(e);
    }
    let secs = w.len() as f64 / f64::from(rate);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let j = json.replace("\"file\": \"\"", &format!("\"file\": {}", json_str(&name)));
    let j = j.replace("\"audio_s\": 0", &format!("\"audio_s\": {secs:.2}"));
    let j = j.replace("\"length_s\": 0,", &format!("\"length_s\": {secs:.2},"));
    std::fs::write(path.with_extension("json"), j)?;
    Ok(Done::Saved(path, secs))
}

fn write_words(w: &[i16], rate: u32, path: &Path, mp3: bool) -> std::io::Result<()> {
    if mp3 {
        let mut m = Mp3Writer::create(path, rate, 1)?;
        let f: Vec<f32> = w.iter().map(|s| f32::from(*s) / 32768.0).collect();
        m.write_f32(&f)?;
        m.finish()?;
    } else {
        let bytes = (w.len() * 2).min(u32::MAX as usize - 64) as u32;
        let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
        out.write_all(&pcm16_header(rate, 1, bytes))?;
        let b: Vec<u8> = w.iter().flat_map(|s| s.to_le_bytes()).collect();
        out.write_all(&b)?;
        out.flush()?;
    }
    rusty_air_sdr_audio::storage::check(path)
}

/// Takes the first free name of `path`, `<stem>_2`, `<stem>_3` ... (the sound file and its JSON both free): the file
/// is made here, so two calls saved at once with the same name parts never write one file.
fn claim(path: &Path) -> std::io::Result<PathBuf> {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = path.parent().unwrap_or(Path::new(""));
    for k in 1..10_000 {
        let name = if k == 1 { stem.clone() } else { format!("{stem}_{k}") };
        let p = dir.join(format!("{name}.{ext}"));
        if p.with_extension("json").exists() {
            continue;
        }
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(_) => return Ok(p),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, format!("no free file name for {}", path.display())))
}

/// A JSON string.
pub(super) fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_air_sdr_audio::wav::read_wav;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rusty-call-file-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn block(samples: Vec<f32>) -> AudioBlock {
        AudioBlock { rate: 8000, channels: 1, samples }
    }

    fn tone(n: usize) -> AudioBlock {
        block((0..n).map(|i| 0.5 * (i as f32 * 0.3).sin()).collect())
    }

    fn quiet(n: usize) -> AudioBlock {
        block(vec![0.0; n])
    }

    fn route(v: &[(&str, u64)]) -> HashMap<String, u64> {
        v.iter().map(|(k, id)| ((*k).to_owned(), *id)).collect()
    }

    #[test]
    fn a_call_keeps_its_words_and_cuts_the_silence_around_them() {
        let dir = tmp("words");
        let p = dir.join("day").join("call.wav");
        let mut t = Tapes::default();
        let now = Instant::now();
        // silence, then the first word before the call is known
        t.audio(MAIN, &quiet(8000), now);
        t.audio(MAIN, &tone(800), now);
        assert_eq!(t.retained_samples, 0);
        t.set_route(route(&[(MAIN, 1)]));
        t.audio(MAIN, &tone(8000), now);
        // three seconds of silence after the last word
        t.audio(MAIN, &quiet(24000), now);
        assert!(t.held()[&1].secs > 4.0);
        assert!(t.held()[&1].clip.is_none());
        t.set_route(HashMap::new());
        let json = "{\n  \"audio_s\": 0,\n  \"file\": \"\"\n}\n";
        let Done::Saved(path, secs) = t.save(1, &p, json, false).unwrap() else { panic!("no file") };
        assert_eq!(t.retained_samples, 8000 + 8000 + 24000, "save keeps the entire replay buffer");
        // 0.2 s lead (the pre-roll is silent before the word) + 0.1 + 1 s of words + 0.3 s tail
        let want = (1600 + 800 + 8000 + 2400) as f64 / 8000.0;
        assert!((secs - want).abs() < 0.01, "{secs} s");
        let w = read_wav(&path).unwrap();
        assert_eq!(w.rate, 8000);
        assert!(w.frames().abs_diff(12800) < 80, "{} frames", w.frames());
        let j = std::fs::read_to_string(path.with_extension("json")).unwrap();
        assert!(j.contains("\"file\": \"call.wav\"") && j.contains("\"audio_s\": 1."), "{j}");
        let clip = t.held()[&1].clip.clone().expect("saved sound can still be played");
        assert_eq!(words(&clip.pcm, clip.rate).len(), w.frames());
    }

    #[test]
    fn a_call_with_no_sound_leaves_no_file() {
        let dir = tmp("silent");
        let p = dir.join("silent.wav");
        let mut t = Tapes::default();
        t.set_route(route(&[(MAIN, 3)]));
        t.audio(MAIN, &block(vec![0.0; 16000]), Instant::now());
        assert!(!t.held().contains_key(&3));
        assert_eq!(t.save(3, &p, "{}", false).unwrap(), Done::Silent);
        assert!(!p.exists() && !p.with_extension("json").exists());
    }

    #[test]
    fn calls_on_two_slots_at_once_each_keep_their_own_sound() {
        let dir = tmp("slots");
        let mut t = Tapes::default();
        let now = Instant::now();
        t.set_route(route(&[("1", 10), ("2", 11)]));
        // slot 1 talks for 1 s, slot 2 for 2 s, at the same time; the played sound (slot 1) is not taken again
        for i in 0..20 {
            if i < 10 {
                t.audio("1", &tone(800), now);
                t.audio(MAIN, &tone(800), now);
            }
            t.audio("2", &tone(800), now);
        }
        let held = t.held();
        assert!((held[&10].secs - 1.0).abs() < 0.01 && (held[&11].secs - 2.0).abs() < 0.01, "{held:?}");
        let Done::Saved(a, sa) = t.save(10, &dir.join("a.wav"), "{}", false).unwrap() else { panic!() };
        let Done::Saved(b, sb) = t.save(11, &dir.join("b.wav"), "{}", false).unwrap() else { panic!() };
        assert!(a.exists() && b.exists());
        assert!((sa - 1.0).abs() < 0.02 && (sb - 2.0).abs() < 0.02, "{sa} {sb}");
    }

    #[test]
    fn the_end_of_the_call_before_is_no_pre_roll() {
        let mut t = Tapes::default();
        let now = Instant::now();
        t.audio("1", &tone(4000), now);
        // the next call on the slot starts two seconds later
        t.set_route(route(&[("1", 5)]));
        t.audio("1", &quiet(800), now + Duration::from_secs(2));
        assert!(!t.held().contains_key(&5), "the old words stay out");
    }

    #[test]
    fn dropping_a_call_releases_its_samples_only_once() {
        let mut t = Tapes::default();
        let now = Instant::now();
        t.audio("wide:tetra:1:3:7", &tone(800), now);
        assert_eq!(t.retained_samples, 0);
        t.set_route(route(&[("wide:tetra:1:3:7", 1), (MAIN, 2)]));
        t.audio(MAIN, &quiet(400), now);
        t.append(2, 16000, &[10; 5], now);
        assert_eq!(t.retained_samples, 1200, "count silence but ignore wrong-rate blocks");
        t.drop_call(1);
        t.drop_call(1);
        assert_eq!(t.retained_samples, 400);
        t.drop_call(2);
        assert_eq!(t.retained_samples, 0);
    }

    #[test]
    fn memory_is_kept_for_the_calls_on_the_air() {
        let mut t = Tapes::default();
        let now = Instant::now();
        let big = vec![500; MAX_CALL];
        t.set_route(route(&[("1", 1), ("2", 2), ("3", 3)]));
        t.append(1, 8000, &[500], now);
        t.append(1, 8000, &big, now);
        assert_eq!(t.retained_samples, MAX_CALL, "only the part that fits counts");
        let full = t.bufs[&1].pcm.clone();
        t.append(1, 8000, &[500], now);
        assert!(Arc::ptr_eq(&full, &t.bufs[&1].pcm));
        t.append(2, 8000, &big, now);
        t.audio("3", &tone(80), now);
        assert_eq!(t.retained_samples, MAX_ALL + 80, "all calls are still active");

        // Release two calls. Keep the oldest active call and evict only the oldest released one.
        t.set_route(route(&[("1", 1)]));
        assert_eq!(t.retained_samples, MAX_CALL + 80);
        assert_eq!(t.retained_samples, t.bufs.values().map(|b| b.pcm.len()).sum::<usize>());
        assert!(t.bufs.contains_key(&1) && !t.bufs.contains_key(&2) && t.bufs.contains_key(&3));
    }
}
