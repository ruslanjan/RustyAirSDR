// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The files that `FileDialog::save_file` gave a name to on Android, and what became of them.

#[cfg(any(target_os = "android", test))]
use std::path::PathBuf;
use std::fmt::Display;
use std::path::Path;

/// The names that were given in this run; true: the result is not known yet.
#[cfg(any(target_os = "android", test))]
static GIVEN: std::sync::Mutex<Vec<(PathBuf, bool)>> = std::sync::Mutex::new(Vec::new());

/// A free name for a file that is saved now. No window asks here before a file is replaced, so an earlier one stays; and
/// two saves right after each other get two names, also while the first is not written yet.
#[cfg(any(target_os = "android", test))]
pub(super) fn new_name(p: &Path) -> PathBuf {
    let mut given = GIVEN.lock().unwrap_or_else(|e| e.into_inner());
    let p = crate::move_files::free_name(p, |p| given.iter().any(|g| g.0 == p));
    given.push((p.clone(), true));
    p
}

/// The end of an export to `path`, a name of `save_file`; gives `r` back. On Android the notice at the bottom says how it
/// went, because the line beside the button can be out of sight, and a failed export leaves no part of a file.
/// Only the first result counts: a file that was good once is never deleted.
pub fn written<T, E: Display>(path: &Path, r: Result<T, E>) -> Result<T, E> {
    #[cfg(any(target_os = "android", test))]
    {
        let mut given = GIVEN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(g) = given.iter_mut().find(|g| g.1 && g.0 == path) {
            g.1 = false;
            super::set_notice(match &r {
                Ok(_) => format!("Saved to {}", path.display()),
                Err(e) => {
                    // the name was free, so this file is of this export
                    let _ = std::fs::remove_file(path);
                    format!("Not saved: {}. {e}", path.file_name().unwrap_or_default().to_string_lossy())
                }
            });
        }
    }
    #[cfg(not(any(target_os = "android", test)))]
    let _ = path;
    r
}
