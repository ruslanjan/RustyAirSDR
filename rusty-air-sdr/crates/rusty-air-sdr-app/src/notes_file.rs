// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Where the notes of the Recording library are (`panels::audio::rec_notes`).

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub const NOTES: &str = "notes.json";
/// Names for the notes that [`notes_file`] tries.
const MOST_NOTES: usize = 50;

/// The file with the notes of the Recording library for the folder `dir`: `notes.json`. After a reinstall Android keeps
/// the file of the earlier install closed to the app; the notes are then in `notes_2.json`, and so on.
pub fn notes_file(dir: &Path) -> PathBuf {
    if cfg!(target_os = "android") { notes_file_in(dir, |p| std::fs::File::open(p).map(|_| ()).map_err(|e| e.kind())) } else { dir.join(NOTES) }
}

fn notes_file_in(dir: &Path, open: impl Fn(&Path) -> Result<(), ErrorKind>) -> PathBuf {
    let first = dir.join(NOTES);
    let name = |n| if n == 1 { first.clone() } else { dir.join(format!("notes_{n}.json")) };
    // the newest that opens: it stays the right one when the user deletes the closed files
    let newest = (1..=MOST_NOTES).rev().map(name).find(|p| open(p).is_ok());
    // all closed: the app may not use the folder at all, and the first name is the right one again when it may
    newest.or_else(|| (1..=MOST_NOTES).map(name).find(|p| open(p) != Err(ErrorKind::PermissionDenied))).unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_of_an_earlier_install_do_not_stop_new_ones() {
        let dir = Path::new("/d");
        // `can`: files that open; `closed`: files of an earlier install
        let pick = |can: &[&str], closed: &[&str]| {
            let is = |l: &[&str], p: &Path| l.iter().any(|n| p.ends_with(n));
            let f = notes_file_in(dir, |p| if is(can, p) { Ok(()) } else { Err(if is(closed, p) { ErrorKind::PermissionDenied } else { ErrorKind::NotFound }) });
            f.file_name().unwrap().to_string_lossy().into_owned()
        };
        assert_eq!(pick(&[], &[]), "notes.json");
        assert_eq!(pick(&["notes.json"], &[]), "notes.json");
        assert_eq!(pick(&[], &["notes.json"]), "notes_2.json");
        assert_eq!(pick(&["notes_2.json"], &["notes.json"]), "notes_2.json");
        assert_eq!(pick(&["notes_2.json"], &[]), "notes_2.json", "the user deleted the closed file");
        assert_eq!(pick(&[], &["notes.json", "notes_2.json"]), "notes_3.json");
        assert_eq!(notes_file_in(dir, |_| Err(ErrorKind::PermissionDenied)), dir.join(NOTES), "no access to the folder");
    }
}
