// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Files that a panel wrote on the thread of the window: on Android the
//! error of a full storage comes later (`rusty_air_sdr_audio::storage`), and
//! waiting for it would stop the window.

use rusty_air_sdr_audio::storage;
use std::path::{Path, PathBuf};

/// Tell the user that `path` is lost.
pub(crate) fn not_saved(path: &Path, e: &dyn std::fmt::Display) {
    log::warn!("{}: {e}", path.display());
    crate::filedlg::set_notice(not_saved_text(path, e));
}

fn not_saved_text(path: &Path, e: &dyn std::fmt::Display) -> String {
    let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let e = e.to_string();
    let guess = if e.contains(storage::MOVED) { "" } else { " (storage full?)" };
    format!("{name} is not saved completely{guess}: {e}")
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
    #[test]
    fn the_text_names_the_file() {
        let t = super::not_saved_text(std::path::Path::new("/a/clip.wav"), &"no space");
        assert_eq!(t, "clip.wav is not saved completely (storage full?): no space");
        let t = super::not_saved_text(std::path::Path::new("/a/clip.wav"), &super::storage::MOVED);
        assert_eq!(t, "clip.wav is not saved completely: its file or folder was moved or deleted");
    }
}
