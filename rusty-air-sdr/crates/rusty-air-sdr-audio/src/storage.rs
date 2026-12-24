// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Errors of the storage that come late. On Android the shared storage
//! (`Download`) takes each write into its cache and says "ok", also when the
//! storage is full: only a sync of the file gives the error. So on Android
//! the recorders sync their files about once per second.

use std::cell::Cell;
use std::fs::File;
use std::io::Result;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The error of a write can come at a sync only.
pub const LATE_ERRORS: bool = cfg!(target_os = "android");

/// The time between two syncs, and the most time that samples stay in the
/// memory of the app: they stay in the file when the app is ended from outside.
pub const PERIOD: Duration = Duration::from_secs(1);

/// The words for a file that cannot be made. Android gives "Bad address" for a full shared storage.
pub fn cannot_create(path: &Path, e: &dyn std::fmt::Display) -> String {
    format!("cannot create {}{}: {e}", path.display(), if LATE_ERRORS { " (storage full?)" } else { "" })
}

/// The error of a file that was written and closed, if it comes late.
pub fn check(path: &Path) -> Result<()> {
    if LATE_ERRORS { sync(path) } else { Ok(()) }
}

/// The error of a file that is gone (`Watch`).
pub const MOVED: &str = "its file or folder was moved or deleted";

/// Sees that a file is gone while it is written: the writes go on without an error then.
pub struct Watch {
    path: PathBuf,
    /// The file, also under another name.
    file: Option<File>,
    /// The first look that did not see the file.
    missed: Cell<Option<Instant>>,
}

/// A file is gone when it is not seen for this long: Android 10 and older take the shared storage away for a
/// moment when the user allows the app to use it, and the writes to an open file go on.
const GONE: Duration = Duration::from_secs(2);

impl Watch {
    pub fn new(path: &Path) -> Watch {
        Watch { path: path.to_path_buf(), file: File::open(path).ok(), missed: Cell::new(None) }
    }

    /// On a PC a file with a new name is still written. On Android it can be
    /// in the bin of the file manager, so the recording must not go on there.
    /// An error only after [`GONE`]: call it again and again.
    pub fn check(&self) -> Result<()> {
        if self.sees() {
            self.missed.set(None);
            return Ok(());
        }
        let first = self.missed.get().unwrap_or_else(Instant::now);
        self.missed.set(Some(first));
        if first.elapsed() < GONE {
            return Ok(());
        }
        Err(std::io::Error::other(MOVED))
    }

    /// The check at the end of a recording: waits for a file that is not seen now, at most for [`GONE`].
    pub fn check_end(&self) -> Result<()> {
        while !self.sees() {
            self.check()?;
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    /// The file is there at this moment.
    pub fn sees(&self) -> bool {
        !matches!(self.path.try_exists(), Ok(false)) || (!cfg!(target_os = "android") && self.has_name())
    }

    #[cfg(unix)]
    fn has_name(&self) -> bool {
        use std::os::unix::fs::MetadataExt;
        self.file.as_ref().and_then(|f| f.metadata().ok()).is_some_and(|m| m.nlink() > 0)
    }

    /// Windows does not delete an open file.
    #[cfg(not(unix))]
    fn has_name(&self) -> bool {
        self.file.is_some()
    }
}

fn sync(path: &Path) -> Result<()> {
    std::fs::OpenOptions::new().append(true).open(path)?.sync_data()
}

/// Syncs a file on another thread: a sync can take longer than the queue of
/// a wide IQ recording holds.
pub struct Syncer {
    /// None: the file cannot be shared, so [`Syncer::start`] does nothing.
    file: Option<File>,
    job: Option<JoinHandle<Result<()>>>,
}

impl Syncer {
    pub fn new(file: Option<File>) -> Syncer {
        Syncer { file, job: None }
    }

    /// Starts a sync when none runs.
    pub fn start(&mut self) {
        if self.job.is_none()
            && let Some(f) = self.file.as_ref().and_then(|f| f.try_clone().ok())
        {
            self.job = std::thread::Builder::new().name("rusty-air-sdr-sync".into()).spawn(move || f.sync_data()).ok();
        }
    }

    /// The error of a sync that is over.
    pub fn poll(&mut self) -> Result<()> {
        if self.job.as_ref().is_some_and(JoinHandle::is_finished) { self.wait() } else { Ok(()) }
    }

    /// Waits for the sync that runs.
    pub fn wait(&mut self) -> Result<()> {
        self.job.take().map_or(Ok(()), |j| j.join().unwrap_or_else(|_| Err(std::io::Error::other("the sync failed"))))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_sync_on_another_thread_gives_its_error() {
        let p = std::env::temp_dir().join(format!("rusty-air-sdr-syncer-{}", std::process::id()));
        let mut s = super::Syncer::new(Some(std::fs::File::create(&p).unwrap()));
        s.poll().unwrap();
        s.start();
        s.start();
        s.wait().unwrap();
        assert!(s.job.is_none());
        let _ = std::fs::remove_file(&p);
        // a pipe cannot be synced
        #[cfg(target_os = "linux")]
        {
            let (_r, w) = std::io::pipe().unwrap();
            let mut s = super::Syncer::new(Some(std::os::fd::OwnedFd::from(w).into()));
            s.start();
            assert!(s.wait().is_err());
        }
        super::Syncer::new(None).start();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_deleted_file_is_seen_and_a_new_name_is_not() {
        let p = std::env::temp_dir().join(format!("rusty-air-sdr-watch-{}", std::process::id()));
        std::fs::write(&p, b"abc").unwrap();
        let w = super::Watch::new(&p);
        w.check().unwrap();
        let q = p.with_extension("new");
        std::fs::rename(&p, &q).unwrap();
        w.check().unwrap();
        std::fs::remove_file(&q).unwrap();
        // it can come back in a moment
        w.check().unwrap();
        assert!(!w.sees());
        std::fs::write(&p, b"abc").unwrap();
        w.check_end().unwrap();
        w.check().unwrap();
        assert!(w.missed.get().is_none(), "seen again: the time starts over");
        std::fs::remove_file(&p).unwrap();
        w.check().unwrap();
        let t = std::time::Instant::now();
        assert!(w.check_end().is_err() && w.check().is_err());
        assert!(t.elapsed() >= super::GONE - std::time::Duration::from_millis(100));
    }

    #[test]
    fn a_closed_file_can_be_synced() {
        let p = std::env::temp_dir().join(format!("rusty-air-sdr-sync-{}", std::process::id()));
        assert!(super::sync(&p).is_err(), "no file");
        std::fs::write(&p, b"abc").unwrap();
        super::sync(&p).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"abc");
        let _ = std::fs::remove_file(&p);
    }
}
