// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The recording of one listening channel ("Rec" on its card): the engine
//! copies the channel's sound into a bounded queue
//! (`ListenSpec::audio_out`); a thread writes it to a 16-bit WAV file
//! `hit_<time>_<MHz>_<mode>.wav` in the scan recordings folder. The engine
//! never waits: a full queue drops blocks.

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded};
use rusty_air_sdr_audio::storage::{self, Watch};
use rusty_air_sdr_audio::wav::WavWriter;
use rusty_air_sdr_core::AudioBlock;
use rusty_air_sdr_scan::hitlog::hit_file_name;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Blocks waiting for the writer (a few seconds of sound).
const QUEUE: usize = 256;

/// The folder of the scan recordings, for one that starts now.
pub(super) fn scan_recordings_dir() -> PathBuf {
    crate::filedlg::ask_shared_dir();
    crate::filedlg::recordings_or(crate::filedlg::SCAN, rusty_air_sdr_store::default_root().join("scan-recordings"))
}

pub(super) struct ChannelRecorder {
    tx: Option<Sender<AudioBlock>>,
    pub path: PathBuf,
    error: Arc<Mutex<String>>,
    thread: Option<JoinHandle<()>>,
    /// The writer writes what is in the queue and ends (the engine can hold its sender longer).
    stop: Arc<AtomicBool>,
}

impl ChannelRecorder {
    /// Start a recorder for the channel at `freq_hz` in `dir`.
    pub fn start(dir: &Path, freq_hz: f64, mode: &str) -> Result<ChannelRecorder, String> {
        let at_ms = (rusty_air_sdr_scan::util::wall_now() * 1000.0) as i64;
        let path = dir.join(hit_file_name(at_ms, freq_hz, mode));
        let (tx, rx) = bounded(QUEUE);
        let error = Arc::new(Mutex::new(String::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (p, e, s) = (path.clone(), error.clone(), stop.clone());
        let thread = std::thread::Builder::new().name("scan-channel-rec".into()).spawn(move || write(&p, &rx, &e, &s)).map_err(|e| e.to_string())?;
        Ok(ChannelRecorder { tx: Some(tx), path, error, thread: Some(thread), stop })
    }

    /// The queue for the engine.
    pub fn sender(&self) -> Option<Sender<AudioBlock>> {
        self.tx.clone()
    }

    pub fn error(&self) -> String {
        self.error.lock().map(|e| e.clone()).unwrap_or_default()
    }

    /// Close the file (waits for the writer: the queue is short) and give its error ("": none).
    pub fn finish(mut self) -> String {
        self.tx = None;
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.error()
    }
}

impl Drop for ChannelRecorder {
    fn drop(&mut self) {
        self.tx = None;
        self.stop.store(true, Ordering::Release);
        drop(self.thread.take());
    }
}

/// About once per second: the file is good up to now (the app can be ended
/// from outside), and an error of the storage is seen.
fn save(w: &mut Option<(WavWriter, Watch)>, saved: &mut Instant) -> Result<(), String> {
    let Some((x, watch)) = w else { return Ok(()) };
    if saved.elapsed() < storage::PERIOD {
        return Ok(());
    }
    *saved = Instant::now();
    watch.check().map_err(|e| e.to_string())?;
    if storage::LATE_ERRORS { x.sync_file() } else { x.sync() }.map_err(|e| e.to_string())
}

fn write(path: &Path, rx: &Receiver<AudioBlock>, error: &Mutex<String>, stop: &AtomicBool) {
    let mut w: Option<(WavWriter, Watch)> = None;
    let mut saved = Instant::now();
    let fail = |e: String| {
        crate::panels::late::not_saved(path, &e);
        if let Ok(mut x) = error.lock() {
            *x = e;
        }
    };
    // after the stop: the blocks that still go to the file (the engine can send more)
    let mut left: Option<usize> = None;
    loop {
        if left.is_none() && stop.load(Ordering::Acquire) {
            left = Some(rx.len());
        }
        match &mut left {
            Some(0) => break,
            Some(n) => *n -= 1,
            None => {}
        }
        let b = match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(b) => b,
            Err(RecvTimeoutError::Timeout) => {
                // the last sound before a silence
                if let Err(e) = save(&mut w, &mut saved) {
                    fail(e);
                    return;
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if b.rate == 0 || !(1..=2).contains(&b.channels) {
            continue;
        }
        if w.is_none() {
            match WavWriter::create(path, b.rate, b.channels) {
                Ok(x) => w = Some((x, Watch::new(path))),
                Err(e) => {
                    fail(format!("{}: {e}", path.display()));
                    return;
                }
            }
        }
        if let Some((x, _)) = w.as_mut()
            && (x.rate() != b.rate || x.channels() != b.channels)
        {
            continue; // the mode changed its rate: the file keeps the first one
        }
        if let Some(Err(e)) = w.as_mut().map(|(x, _)| x.write_f32(&b.samples)) {
            fail(e.to_string());
            return;
        }
        if let Err(e) = save(&mut w, &mut saved) {
            fail(e);
            return;
        }
    }
    if let Some(Err(e)) = w.map(|(x, _)| x.finish().and_then(|_| Ok(storage::check(path)?))) {
        fail(e.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_blocks_to_a_wav_file() {
        let dir = std::env::temp_dir().join(format!("scan-rec-{}", std::process::id()));
        let r = ChannelRecorder::start(&dir, 446.00625e6, "nfm").unwrap();
        let tx = r.sender().unwrap();
        for _ in 0..3 {
            tx.send(AudioBlock { rate: 8000, channels: 1, samples: vec![0.25; 800] }).unwrap();
        }
        tx.send(AudioBlock { rate: 16000, channels: 1, samples: vec![0.25; 800] }).unwrap();
        // the engine still holds its sender and sends: that must not keep the file open
        let engine = std::thread::spawn(move || while tx.send(AudioBlock { rate: 16000, channels: 1, samples: vec![0.25; 80] }).is_ok() {});
        let path = r.path.clone();
        assert!(path.file_name().unwrap().to_string_lossy().contains("446.006"));
        assert_eq!(r.finish(), "");
        engine.join().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 44 + 2400 * 2, "the block at another rate is left out");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
