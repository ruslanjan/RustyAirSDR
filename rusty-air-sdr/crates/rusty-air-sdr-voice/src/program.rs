// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Speech program availability. A PATH directory can be on a slow volume.
//! Never search it on the thread drawing the window.
use crossbeam_channel::{Receiver, Sender, TryRecvError, bounded};
use std::path::Path;
use std::time::{Duration, Instant};

/// True when a program name is a file, or is found in the PATH folders.
fn program_found(name: &str) -> bool {
    let name = name.trim();
    if name.is_empty() {
        return false;
    }
    let p = Path::new(name);
    let exe = |p: &Path| p.is_file() || (cfg!(windows) && p.with_extension("exe").is_file());
    if p.components().count() > 1 {
        return exe(p);
    }
    std::env::var_os("PATH").is_some_and(|v| std::env::split_paths(&v).any(|d| exe(&d.join(name))))
}

const REFRESH: Duration = Duration::from_secs(3);

struct Worker {
    requests: Sender<String>,
    results: Receiver<(String, bool, Instant)>,
}

impl Worker {
    fn start() -> Option<Self> {
        let (requests, names) = bounded::<String>(1);
        let (replies, results) = bounded(1);
        std::thread::Builder::new().name("speech-program".into()).spawn(move || {
            for name in names {
                let found = program_found(&name);
                if replies.send((name, found, Instant::now())).is_err() {
                    break;
                }
            }
        }).ok()?;
        Some(Self { requests, results })
    }
}

/// At most one lookup in flight. Edits during a scan are coalesced by
/// polling with the current name. Dropping the probe closes its worker
/// without joining a possibly blocked filesystem call.
#[derive(Default)]
pub struct ProgramProbe {
    worker: Option<Worker>,
    pending: bool,
    failed: Option<Instant>,
    last: Option<(String, bool, Instant)>,
}

impl ProgramProbe {
    /// None until the first result for this name. A refresh can use the
    /// previous answer for that name while its replacement is pending.
    pub fn poll(&mut self, name: &str) -> Option<bool> {
        let name = name.trim();
        if name.is_empty() {
            return Some(false);
        }
        if let Some(w) = &self.worker {
            match w.results.try_recv() {
                Ok(result) => {
                    self.last = Some(result);
                    self.pending = false;
                }
                Err(TryRecvError::Disconnected) => {
                    self.worker = None;
                    self.pending = false;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        let answer = self.last.as_ref().filter(|(key, ..)| key == name);
        if !self.pending && answer.is_none_or(|(_, _, time)| time.elapsed() >= REFRESH) {
            if self.worker.is_none() && self.failed.is_none_or(|t| t.elapsed() >= REFRESH) {
                self.worker = Worker::start();
                self.failed = self.worker.is_none().then(Instant::now);
            }
            if let Some(w) = &self.worker {
                self.pending = w.requests.try_send(name.to_owned()).is_ok();
            }
        }
        answer.map(|(_, ok, _)| *ok)
    }

    pub fn started(&self) -> bool {
        self.worker.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(p: &mut ProgramProbe, name: &str) -> bool {
        let start = Instant::now();
        loop {
            if let Some(ok) = p.poll(name) {
                return ok;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn changes_skip_stale_results_and_keep_one_request() {
        let mut p = ProgramProbe::default();
        assert_eq!(p.poll("  "), Some(false));
        assert!(!p.started());
        let file = std::env::current_exe().unwrap();
        let name = file.to_str().unwrap();
        assert_eq!(p.poll(name), None);
        let missing = file.join("missing");
        assert!(!wait(&mut p, missing.to_str().unwrap()));
        assert_eq!(p.poll(name), None);
        assert!(wait(&mut p, name));
        assert_eq!(p.poll(name), Some(true));
        assert!(!p.pending);
        p.last.as_mut().unwrap().2 -= REFRESH;
        assert_eq!(p.poll(name), Some(true));
        assert!(p.pending);
    }

    #[test]
    fn failed_start_is_throttled() {
        let mut p = ProgramProbe { failed: Some(Instant::now()), ..Default::default() };
        assert_eq!(p.poll("missing"), None);
        assert!(!p.started());
    }

    #[test]
    fn blocked_search_does_not_block_polling_or_queue_edits() {
        let (requests, names) = bounded(1);
        let (_replies, results) = bounded(1);
        let mut p = ProgramProbe {
            worker: Some(Worker { requests, results }),
            ..Default::default()
        };
        assert_eq!(p.poll("first"), None);
        assert_eq!(names.try_recv().unwrap(), "first");
        for _ in 0..100 {
            assert_eq!(p.poll("changed"), None);
        }
        assert!(names.is_empty());
    }
}
