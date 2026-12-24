// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The notes of the Recording library: one line of text for each file
//! (words with "#" are tags), kept in `notes.json` in the recordings folder
//! (see [`crate::notes_file`] for Android).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::Duration;

const MAX_NOTE: usize = 200;

fn file(dir: &Path) -> PathBuf {
    crate::notes_file::notes_file(dir)
}

/// The notes of a folder (file name to note). A bad file gives no notes and
/// is kept as `notes.json.corrupt`.
pub(super) fn load(dir: &Path) -> BTreeMap<String, String> {
    // a note that is being typed is written in the background
    rusty_air_sdr_store::saves::wait(Duration::from_secs(2));
    let Some(b) = rusty_air_sdr_store::saves::load(&file(dir), "recording notes") else { return BTreeMap::new() };
    serde_json::from_slice(&b).unwrap_or_else(|e| {
        log::warn!("the notes of the recordings are damaged: {e}");
        rusty_air_sdr_store::util::set_aside(&file(dir));
        BTreeMap::new()
    })
}

/// Adds the notes of `more` for the files that have none.
pub(super) fn add(notes: &mut BTreeMap<String, String>, more: BTreeMap<String, String>) {
    for (file, note) in more {
        let n = notes.entry(file).or_default();
        if n.trim().is_empty() {
            *n = note;
        }
    }
}

/// Writes the notes in the background; empty notes are not kept. The receiver gets the result.
pub(super) fn save(dir: &Path, notes: &BTreeMap<String, String>) -> Option<Receiver<Result<(), String>>> {
    let short = |n: &String| n.chars().take(MAX_NOTE).collect::<String>();
    let notes: BTreeMap<&String, String> = notes.iter().filter(|(_, n)| !n.trim().is_empty()).map(|(f, n)| (f, short(n))).collect();
    if notes.is_empty() && !file(dir).exists() {
        return None;
    }
    let text = serde_json::to_string_pretty(&notes).ok()?;
    Some(rusty_air_sdr_store::saves::later(file(dir), "recording notes", text.into_bytes()))
}

/// Waits for a [`save`]; the text for the user when it failed.
pub(super) fn result(save: Option<Receiver<Result<(), String>>>) -> String {
    let r = save.and_then(|r| r.recv_timeout(Duration::from_secs(5)).ok());
    r.and_then(Result::err).map(|e| format!("notes: {e}")).unwrap_or_default()
}

/// The tags of a note: its words that start with "#".
pub(super) fn tags(note: &str) -> impl Iterator<Item = &str> {
    note.split_whitespace().filter(|w| w.len() > 1 && w.starts_with('#'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_save_and_load() {
        let dir = std::env::temp_dir().join(format!("rusty-air-sdr-notes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut n = BTreeMap::new();
        assert!(save(&dir, &n).is_none() && !file(&dir).exists());
        n.insert("a.wav".to_owned(), "tower #air #vhf".to_owned());
        n.insert("b.wav".to_owned(), "  ".to_owned());
        assert_eq!(result(save(&dir, &n)), "");
        let mut late = BTreeMap::from([("a.wav".to_owned(), "mine".to_owned()), ("b.wav".to_owned(), String::new())]);
        add(&mut late, BTreeMap::from([("a.wav".to_owned(), "old".to_owned()), ("b.wav".to_owned(), "old".to_owned())]));
        assert_eq!((late["a.wav"].as_str(), late["b.wav"].as_str()), ("mine", "old"));
        let back = load(&dir);
        assert_eq!(back.len(), 1);
        assert_eq!(tags(&back["a.wav"]).collect::<Vec<_>>(), ["#air", "#vhf"]);
        std::fs::remove_dir_all(&dir).ok();
    }
}
