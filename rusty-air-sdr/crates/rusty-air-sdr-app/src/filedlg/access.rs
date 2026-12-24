// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The storage permission of Android 8 to 10, for the buttons and the texts of the window.

#[cfg(target_os = "android")]
use super::{Ask, find_shared_dir};
use super::{files_dir, in_shared, shared_dir, shared_problem};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// For a button that needs the shared folder: asks for the permission when it is missing, and gives the text that says so.
pub fn ask_access() -> Option<&'static str> {
    #[cfg(target_os = "android")]
    if shared_dir().is_none() {
        find_shared_dir(Ask::Button);
    }
    shared_problem()
}

/// Looks if the user has allowed the access by now, about once per second.
pub fn look_for_access(ctx: &egui::Context) {
    const EACH: std::time::Duration = std::time::Duration::from_millis(700);
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    if shared_problem().is_none() {
        return;
    }
    let Ok(mut last) = LAST.lock() else { return };
    if last.is_some_and(|t| t.elapsed() < EACH) {
        // the window can come back from Android's dialog with one frame
        ctx.request_repaint_after(EACH);
        return;
    }
    *last = Some(std::time::Instant::now());
    #[cfg(target_os = "android")]
    find_shared_dir(Ask::No);
    if shared_dir().is_some() && files_dir().is_some_and(|f| OWN.iter().any(|d| has_files(&f.join(d)))) {
        super::set_notice(LATER.to_owned());
    }
}

/// The folders of the app's own files folder that the start moves to the shared one.
const OWN: [&str; 3] = ["Recordings", "Clips", "Voice"];

const LATER: &str = "The recordings from before the storage access are still in the app's own folder. They move to Download/RustyAirSDR at the next start of the app.";

fn has_files(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some())
}

/// Takes the text of a recording away that asks for the access, once the user has allowed it.
pub fn end_access_text(text: &mut String) {
    if shared_dir().is_some() && text.contains(ALLOW) {
        text.clear();
    }
}

/// Android 11 and later: the app sees only its own files in the shared folder.
pub fn own_files_only() -> bool {
    #[cfg(target_os = "android")]
    return shared_dir().is_some() && android_activity::AndroidApp::sdk_version() >= 30;
    #[cfg(not(target_os = "android"))]
    false
}

/// Text and button for a list of recordings while the app may not read the shared folder (an older Android).
pub fn access_line(ui: &mut egui::Ui) {
    ui.label("Recordings in Download/RustyAirSDR are not in this list: the app needs the storage access to read them.");
    if ui.button("Allow the storage access…").clicked() {
        ask_access();
    }
}

/// `dir` for a text on the phone: without the root of the storage, and no path for the folder that only the app can open.
pub fn folder_text(dir: &str) -> String {
    match files_dir() {
        Some(f) if cfg!(target_os = "android") && Path::new(dir).starts_with(&f) => "the app's own folder".to_owned(),
        _ => dir.strip_prefix("/storage/emulated/0/").unwrap_or(dir).to_owned(),
    }
}

/// Android 11 and later show an app only its own files in the shared folder, and after a reinstall none of the old ones.
pub const EARLIER: &str = "Recordings from before a reinstall, from another app or from a computer are not in this list. They are still in the folder: pick them on the phone.";

/// What the texts about the missing permission say.
pub(crate) const ALLOW: &str = "allow the storage access";

/// The folder that "Open folder" shows for `p`: a recordings folder of the app that no file manager opens stands for the one
/// in the shared folder. Err: the app may not use
/// that one yet, and the user is asked for the access, or the files are not there yet.
pub fn folder_to_show(p: &Path) -> Result<PathBuf, &'static str> {
    let Some(files) = files_dir().filter(|f| OWN.iter().any(|d| p.starts_with(f.join(d)))) else {
        return Ok(p.to_owned());
    };
    match (ask_access(), shared_dir()) {
        (Some(why), _) => Err(why),
        (None, Some(_)) if has_files(p) => Err(LATER),
        (None, shared) => Ok(shared.and_then(|s| in_shared(p, &files, &s)).unwrap_or_else(|| p.to_owned())),
    }
}
