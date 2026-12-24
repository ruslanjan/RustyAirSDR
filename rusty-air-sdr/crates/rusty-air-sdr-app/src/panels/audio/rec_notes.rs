// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The notes of the Recording library: one line of text for each file
//! (words with "#" are tags), kept in `notes.json` in the recordings folder
//! (see [`crate::notes_file`] for Android).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const MAX_NOTE: usize = 200;

fn file(dir: &Path) -> PathBuf {
    crate::notes_file::notes_file(dir)
}

/// The notes of a folder (file name to note). A bad file gives no notes and
/// is kept as `notes.json.corrupt`.
pub(super) fn load(dir: &Path) -> BTreeMap<String, String> {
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

/// Writes the notes; empty notes are not kept.
pub(super) fn save(dir: &Path, notes: &mut BTreeMap<String, String>) -> Result<(), String> {
    notes.retain(|_, n| !n.trim().is_empty());
    for n in notes.values_mut() {
        if n.len() > MAX_NOTE {
            *n = n.chars().take(MAX_NOTE).collect();
        }
    }
    if notes.is_empty() && !file(dir).exists() {
        return Ok(());
    }
    rusty_air_sdr_store::saves::check(&file(dir)).map_err(|e| format!("notes: {e}"))?;
    let text = serde_json::to_string_pretty(notes).map_err(|e| e.to_string())?;
    rusty_air_sdr_store::util::write_atomic(&file(dir), text.as_bytes()).map_err(|e| format!("notes: {e}"))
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
        assert!(save(&dir, &mut n).is_ok() && !file(&dir).exists());
        n.insert("a.wav".to_owned(), "tower #air #vhf".to_owned());
        n.insert("b.wav".to_owned(), "  ".to_owned());
        save(&dir, &mut n).unwrap();
        let mut late = BTreeMap::from([("a.wav".to_owned(), "mine".to_owned()), ("b.wav".to_owned(), String::new())]);
        add(&mut late, BTreeMap::from([("a.wav".to_owned(), "old".to_owned()), ("b.wav".to_owned(), "old".to_owned())]));
        assert_eq!((late["a.wav"].as_str(), late["b.wav"].as_str()), ("mine", "old"));
        let back = load(&dir);
        assert_eq!(back.len(), 1);
        assert_eq!(tags(&back["a.wav"]).collect::<Vec<_>>(), ["#air", "#vhf"]);
        std::fs::remove_dir_all(&dir).ok();
    }
}
