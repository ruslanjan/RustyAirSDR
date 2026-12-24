// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The writer thread of an IQ recording. The file must be good at each
//! moment, because the app can be ended from outside (Android does that): the
//! SigMF meta file is there from the first block, and the samples go to the
//! file at least once per second.

use super::*;
use crate::storage::{LATE_ERRORS, PERIOD, Syncer, Watch};
use std::time::Instant;

pub(super) struct Job {
    pub w: IqWriter,
    pub rx: Receiver<Blk>,
    pub shared: Arc<Shared>,
    pub stop: Arc<AtomicBool>,
    pub path: PathBuf,
    pub o: IqRecOptions,
    /// The start, for the meta file.
    pub when: String,
    pub clock: crate::pause::Clock,
}

impl Job {
    fn set(&self, f: impl FnOnce(&mut IqRecStats)) {
        f(&mut self.shared.stats.lock().unwrap_or_else(|e| e.into_inner()));
    }

    fn end(&self) {
        self.shared.active.store(false, Ordering::Release);
    }

    /// The recording ends by itself: the user sees why at once.
    fn fail(&self, error: &mut String, why: String) {
        self.set(|s| s.error.clone_from(&why));
        *error = why;
        self.end();
    }

    /// All samples are in the file.
    fn save(&mut self, sync: &mut Syncer) -> rusty_air_sdr_core::Result<()> {
        if !LATE_ERRORS {
            return self.w.flush();
        }
        sync.wait()?;
        self.w.sync()
    }

    pub fn run(mut self) {
        let bps = self.o.format.bytes_per_sample() as u64;
        let mut info = SigmfInfo {
            format: Some(self.o.format),
            datetime: self.when.clone(),
            description: self.o.description.clone(),
            hw: self.o.hw.clone(),
            position: self.o.position,
            ..Default::default()
        };
        let mut error = String::new();
        let mut sync = Syncer::new(if LATE_ERRORS { self.w.file() } else { None });
        let watch = Watch::new(&self.path);
        let mut cap = false;
        let mut closed = false;
        // the first block goes to the file at once
        let mut flushed: Option<Instant> = None;
        let mut paused = 0.0;
        // a pause since the last block
        let mut resumed = false;
        loop {
            let stopping = self.stop.load(Ordering::Relaxed);
            let (got, pause) = crate::pause::recv(&self.rx, Duration::from_millis(20), self.clock);
            let over = closed;
            if pause > 0.0 && info.rate > 0.0 && !over {
                paused += pause;
                resumed = true;
                self.set(|s| s.paused = paused);
            }
            if let Ok(b) = got {
                self.shared.queued.fetch_sub(std::mem::size_of_val(&b.samples[..]), Ordering::Relaxed);
                if over {
                    continue; // the recording has ended: empty the queue
                }
                let first = info.rate == 0.0;
                if first {
                    info.rate = b.rate;
                    info.center = b.center;
                } else if (b.rate - info.rate).abs() > 1e-6 * info.rate {
                    self.fail(&mut error, "the sample rate changed: the recording ends here".into());
                    self.close(&mut info, &mut error, &mut sync, &watch);
                    closed = true;
                    continue;
                }
                if std::mem::take(&mut resumed) {
                    info.resumed.push(Resumed { sample_start: self.w.samples_written(), datetime: Utc::now().iso(), center: b.center });
                }
                if self.o.sigmf && (first || info.resumed.last().is_some_and(|r| r.sample_start == self.w.samples_written())) {
                    // not an error yet: the end of the recording tries again and tells
                    if let Err(e) = write_sigmf_beside(&self.path, info.clone()) {
                        log::warn!("the SigMF file of a running recording: {e}");
                    }
                }
                let room = self.o.max_bytes.saturating_sub(self.w.samples_written() * bps) / bps;
                let n = (b.samples.len() as u64).min(room) as usize;
                if let Err(e) = self.w.write(&b.samples[..n]) {
                    self.fail(&mut error, format!("cannot write (disk full?): {e}"));
                }
                if n < b.samples.len() {
                    cap = true;
                    self.end();
                }
                let written = self.w.samples_written();
                let q = self.shared.queued.load(Ordering::Relaxed) as u64;
                self.set(|s| {
                    s.seconds = if info.rate > 0.0 { written as f64 / info.rate } else { 0.0 };
                    s.bytes = written * bps + q / 8 * bps;
                    s.rate = info.rate;
                    s.center = info.center;
                    s.cap_reached = cap;
                });
                if stopping && self.rx.is_empty() {
                    break;
                }
            } else if stopping {
                break;
            }
            if error.is_empty() && info.rate > 0.0 && !closed {
                let mut r = sync.poll().map_err(Into::into);
                if r.is_ok() && flushed.is_none_or(|t| t.elapsed() >= PERIOD) {
                    flushed = Some(Instant::now());
                    r = watch.check().map_err(Into::into).and_then(|()| self.w.flush());
                    if LATE_ERRORS {
                        sync.start();
                    }
                }
                if let Err(e) = r {
                    let why = if watch.sees() { "cannot write (disk full?)" } else { "the recording ended" };
                    self.fail(&mut error, format!("{why}: {e}"));
                }
            }
            if !closed && (cap || !error.is_empty()) {
                self.close(&mut info, &mut error, &mut sync, &watch);
                closed = true;
            }
        }
        if !closed {
            self.close(&mut info, &mut error, &mut sync, &watch);
        }
    }

    /// The recording is over: the file is complete, and nothing touches it later.
    fn close(&mut self, info: &mut SigmfInfo, error: &mut String, sync: &mut Syncer, watch: &Watch) {
        info.samples = self.w.samples_written();
        if let Err(e) = self.save(sync)
            && error.is_empty()
        {
            *error = format!("cannot write: {e}");
        }
        // no meta file without its samples
        let there = watch.check_end();
        if let Err(e) = &there
            && error.is_empty()
        {
            *error = format!("the recording ended: {e}");
        }
        if self.o.sigmf
            && there.is_ok()
            && let Err(e) = write_sigmf_beside(&self.path, info.clone())
            && error.is_empty()
        {
            *error = format!("cannot write the SigMF file: {e}");
        }
        self.end();
        let bytes = info.samples * self.o.format.bytes_per_sample() as u64;
        self.set(|s| {
            s.bytes = bytes;
            s.error.clone_from(error);
            s.active = false;
        });
    }
}
