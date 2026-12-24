// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Files that a panel wrote on the thread of the window: on Android the
//! error of a full storage comes later (`rusty_air_sdr_audio::storage`), and
//! waiting for it would stop the window.

use rusty_air_sdr_audio::storage;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Failures that follow each other in this time are told together.
const TOGETHER: Duration = Duration::from_secs(10);
/// At most so many files are named.
const NAMED: usize = 8;

/// The files that failed one after another: a full storage ends all recordings in a moment, and the user must
/// know each of them, not only the last.
struct Failures {
    /// The name of the file and what happened to it. No name: the text says it all.
    files: Vec<(String, String)>,
    at: Option<Instant>,
}

static FAILURES: Mutex<Failures> = Mutex::new(Failures { files: Vec::new(), at: None });

impl Failures {
    /// Adds a failure. Gives the text that is not complete any more, if any, and the new one.
    fn add(&mut self, name: String, what: String, now: Instant) -> (Option<String>, String) {
        if self.at.is_none_or(|t| now.saturating_duration_since(t) > TOGETHER) {
            self.files.clear();
        }
        self.at = Some(now);
        let old = (!self.files.is_empty()).then(|| self.text());
        let new = (name, what);
        self.files.retain(|f| *f != new);
        self.files.push(new);
        (old, self.text())
    }

    /// One line for each thing that happened, with its files.
    fn text(&self) -> String {
        let mut lines: Vec<(&str, Vec<&str>)> = Vec::new();
        for (name, what) in self.files.iter().take(NAMED) {
            match lines.iter_mut().find(|l| l.0 == what) {
                Some(l) => l.1.push(name),
                None => lines.push((what, vec![name])),
            }
        }
        let mut lines: Vec<String> = lines
            .into_iter()
            .map(|(what, names)| match names[..] {
                [""] => what.to_owned(),
                [one] => format!("{one} is {what}"),
                _ => format!("{} are {what}", names.join(", ")),
            })
            .collect();
        let more = self.files.len().saturating_sub(NAMED);
        if more > 0 {
            lines.push(format!("and {more} more {}", if more == 1 { "recording" } else { "recordings" }));
        }
        lines.join("\n")
    }
}

fn tell(name: String, what: String) {
    let Ok(mut f) = FAILURES.lock() else { return };
    let (old, new) = f.add(name, what, Instant::now());
    // under the lock: two writers that fail at once must not tell in the wrong order
    if let Some(old) = old.filter(|o| *o != new) {
        crate::filedlg::end_notice(old);
    }
    crate::filedlg::set_notice(new);
}

/// Tell the user that `path` is lost.
pub(crate) fn not_saved(path: &Path, e: &dyn std::fmt::Display) {
    log::warn!("{}: {e}", path.display());
    let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    tell(name, not_saved_text(e));
}

/// Tell the user of another failure of a recording; `text` says which one.
pub(crate) fn failed(text: &str) {
    log::warn!("{text}");
    tell(String::new(), text.to_owned());
}

fn not_saved_text(e: &dyn std::fmt::Display) -> String {
    let e = e.to_string();
    let guess = if e.contains(storage::MOVED) { "" } else { " (storage full?)" };
    format!("not saved completely{guess}: {e}")
}

/// Look for the late error of a file that is written and closed.
pub(crate) fn check_later(path: PathBuf) {
    if storage::LATE_ERRORS {
        super::spawn_job(move || {
            if let Err(e) = storage::check(&path) {
                not_saved(&path, &e);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_that_fail_together_are_all_named() {
        let mut f = Failures { files: Vec::new(), at: None };
        let t = Instant::now();
        let (full, moved) = (not_saved_text(&"no space"), not_saved_text(&storage::MOVED));
        let one = "a.wav is not saved completely (storage full?): no space";
        assert_eq!(f.add("a.wav".into(), full.clone(), t), (None, one.to_owned()));
        let two = "a.wav, b.wav are not saved completely (storage full?): no space";
        assert_eq!(f.add("b.wav".into(), full.clone(), t), (Some(one.to_owned()), two.to_owned()));
        assert_eq!(f.add("b.wav".into(), full.clone(), t).1, two, "one file is named once");
        let (_, text) = f.add("c.wav".into(), moved, t);
        assert_eq!(text, format!("{two}\nc.wav is not saved completely: its file or folder was moved or deleted"));
        let (_, text) = f.add(String::new(), "Cannot create d.wav: read only".into(), t);
        assert!(text.ends_with("\nCannot create d.wav: read only"), "{text}");
        for i in 0..6 {
            f.add(format!("{i}.wav"), full.clone(), t);
        }
        assert!(f.text().ends_with("and 2 more recordings"), "{}", f.text());
        assert_eq!(f.add("a.wav".into(), full, t + TOGETHER * 2), (None, one.to_owned()), "a later failure is a new text");
    }
}
