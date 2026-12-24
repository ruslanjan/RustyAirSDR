// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Saving the app's own files (settings, memories, presets, ...) in the
//! background.
//!
//! Of two saves of one file the later one wins, also when their threads run
//! in the other order. A save that failed (a full storage) is kept: the
//! window shows it ([`failures`]) and tries it again ([`retry`]). At the end
//! of the program [`wait`] lets the last saves finish.
//!
//! Read such a file with [`load`]. A file that is there but cannot be read
//! (another program holds it) is not an empty one: it is not written in this
//! run, and the window says so.

use rusty_air_sdr_core::files::{read_patiently, remove_unfinished, write_atomic};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// A save that did not work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub path: PathBuf,
    /// What the file holds, for the user: "settings".
    pub what: &'static str,
    pub kind: ErrorKind,
    pub error: String,
}

#[derive(Clone)]
struct Job {
    path: PathBuf,
    what: &'static str,
    data: Arc<Vec<u8>>,
    /// The order of the saves.
    n: u64,
}

#[derive(Default)]
struct State {
    count: u64,
    /// Saves that are not finished.
    pending: usize,
    /// The newest save that was started, for each file.
    newest: HashMap<PathBuf, u64>,
    failed: Vec<(Job, Failure)>,
    /// Files that are there but could not be read.
    unread: Vec<Failure>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static DONE: Condvar = Condvar::new();
/// Held during a write: one save at a time.
static WRITE: Mutex<()> = Mutex::new(());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(lock(&STATE).get_or_insert_with(State::default))
}

/// The window starts again in the same process (Android): what could not be
/// read is read again.
pub fn new_run() {
    with(|s| s.unread.clear());
}

/// The file at `path` was replaced on purpose (a restored backup): an older
/// save that failed is not tried again.
pub fn forget_failed(path: &Path) {
    with(|s| s.failed.retain(|(j, _)| j.path != path));
}

/// Read a file of the app. None when there is none, and when it cannot be
/// read: it is then not written in this run ([`check`]). After a save that
/// failed the data of that save is given: it is newer than the file.
pub fn load(path: &Path, what: &'static str) -> Option<Vec<u8>> {
    if let Some(b) = unsaved(path) {
        return Some(b.as_ref().clone());
    }
    remove_unfinished(path);
    match read_patiently(path) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => {
            log::warn!("cannot read the {what} ({}): {e}", path.display());
            // it stays so until the end of the run: what the app shows is not what the file holds
            with(|s| {
                if s.unread.iter().all(|f| f.path != path) {
                    s.unread.push(Failure { path: path.to_owned(), what, kind: e.kind(), error: e.to_string() });
                }
            });
            None
        }
    }
}

/// The same for a part of the app that only looks at the file of another
/// part: it does not wait for a file that another program holds, and the
/// owner can still save it. `Ok(None)`: there is no file.
pub fn peek(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    if let Some(b) = unsaved(path) {
        return Ok(Some(b.as_ref().clone()));
    }
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// An error when `path` could not be read in this run and so must not be
/// written.
pub fn check(path: &Path) -> std::io::Result<()> {
    match with(|s| s.unread.iter().find(|f| f.path == path).map(|f| f.error.clone())) {
        Some(e) => Err(std::io::Error::other(format!("the file could not be read ({e}), so it is not replaced"))),
        None => Ok(()),
    }
}

/// The files that could not be read.
pub fn unread() -> Vec<Failure> {
    with(|s| s.unread.clone())
}

/// Save `data` as `path` on a thread. `what`: the word for the user when it
/// fails. The result also comes on the receiver, which may be dropped.
pub fn later(path: PathBuf, what: &'static str, data: Vec<u8>) -> Receiver<Result<(), String>> {
    if let Err(e) = check(&path) {
        // the window says it already
        let (tx, rx) = channel();
        let _ = tx.send(Err(e.to_string()));
        return rx;
    }
    let job = with(|s| {
        s.count += 1;
        Job { path, what, data: Arc::new(data), n: s.count }
    });
    start(job)
}

fn start(job: Job) -> Receiver<Result<(), String>> {
    let (tx, rx) = channel();
    with(|s| s.pending += 1);
    let (j, t) = (job.clone(), tx.clone());
    let run = move || {
        let _ = t.send(run(&j));
        with(|s| s.pending -= 1);
        DONE.notify_all();
    };
    if std::thread::Builder::new().name("rusty-air-sdr-save".into()).spawn(run).is_err() {
        // no thread: save here
        let _ = tx.send(self::run(&job));
        with(|s| s.pending -= 1);
    }
    rx
}

fn run(job: &Job) -> Result<(), String> {
    let _one = lock(&WRITE);
    let old = with(|s| {
        let newest = s.newest.entry(job.path.clone()).or_default();
        let old = *newest > job.n;
        *newest = job.n.max(*newest);
        old
    });
    if old {
        // a later save has the newer data
        return Ok(());
    }
    let r = write_atomic(&job.path, &job.data);
    with(|s| {
        s.failed.retain(|(j, _)| j.path != job.path);
        if let Err(e) = &r {
            log::warn!("cannot save the {} ({}): {e}", job.what, job.path.display());
            let f = Failure { path: job.path.clone(), what: job.what, kind: e.kind(), error: e.to_string() };
            s.failed.push((job.clone(), f));
        }
    });
    r.map_err(|e| e.to_string())
}

/// The files whose last save failed.
pub fn failures() -> Vec<Failure> {
    with(|s| s.failed.iter().map(|(_, f)| f.clone()).collect())
}

/// Try the failed saves again.
pub fn retry() {
    let jobs: Vec<Job> = with(|s| s.failed.iter().map(|(j, _)| j.clone()).collect());
    for j in jobs {
        start(j);
    }
}

/// Wait until no save is left, at most `limit`. False when time ran out.
pub fn wait(limit: Duration) -> bool {
    let end = Instant::now() + limit;
    let mut g = lock(&STATE);
    while g.as_ref().is_some_and(|s| s.pending > 0) {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        g = DONE.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
    }
    true
}

/// The data of the last save of `path` when it failed: newer than the file.
pub fn unsaved(path: &Path) -> Option<Arc<Vec<u8>>> {
    with(|s| s.failed.iter().find(|(j, _)| j.path == path).map(|(j, _)| j.data.clone()))
}

/// Is the last save of `path` a failed one?
pub fn failed(path: &Path) -> bool {
    with(|s| s.failed.iter().any(|(j, _)| j.path == path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::TempDir;

    #[test]
    fn the_last_save_wins() {
        let t = TempDir::new("saves-order");
        let p = t.path().join("a.json");
        for n in 0..200 {
            later(p.clone(), "test", format!("{n}").into_bytes());
        }
        assert!(wait(Duration::from_secs(60)));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "199");
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_replaced() {
        let t = TempDir::new("saves-unread");
        assert!(load(&t.path().join("none"), "test").is_none() && check(&t.path().join("none")).is_ok());
        // a folder cannot be read as a file
        let p = t.path().join("memories.json");
        std::fs::create_dir_all(&p).unwrap();
        // a look at the file does not stop its owner from saving
        assert!(peek(&p).is_err() && check(&p).is_ok());
        assert!(load(&p, "memories").is_none());
        // the other program lets it go, but the app does not know what it holds
        std::fs::remove_dir(&p).unwrap();
        std::fs::write(&p, "5000 memories").unwrap();
        assert!(later(p.clone(), "memories", b"one".to_vec()).recv().unwrap().is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"5000 memories");
        assert!(unread().iter().any(|f| f.path == p && f.what == "memories"));
    }

    #[test]
    fn a_failed_save_is_reported_and_tried_again() {
        let t = TempDir::new("saves-fail");
        let dir = t.path().join("sub");
        // a file is in the place of the folder
        std::fs::write(&dir, "x").unwrap();
        let p = dir.join("a.json");
        assert!(later(p.clone(), "presets", b"data".to_vec()).recv().unwrap().is_err());
        let f = failures().into_iter().find(|f| f.path == p).unwrap();
        assert!(f.what == "presets" && failed(&p));
        assert_eq!(unsaved(&p).unwrap().as_slice(), b"data");
        assert_eq!(load(&p, "presets").unwrap(), b"data", "newer than the file");
        std::fs::remove_file(&dir).unwrap();
        retry();
        assert!(wait(Duration::from_secs(60)));
        assert_eq!(std::fs::read(&p).unwrap(), b"data");
        assert!(!failed(&p));
    }

    #[test]
    fn a_replaced_file_does_not_get_an_older_save() {
        let t = TempDir::new("saves-forget");
        let p = t.path().join("a.json");
        std::fs::create_dir(&p).unwrap();
        assert!(later(p.clone(), "presets", b"old".to_vec()).recv().unwrap().is_err());
        std::fs::remove_dir(&p).unwrap();
        std::fs::write(&p, "restored").unwrap();
        forget_failed(&p);
        retry();
        assert!(wait(Duration::from_secs(60)));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "restored");
    }
}
