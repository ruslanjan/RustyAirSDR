// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The file dialogs of the app: [`FileDialog`] with "open", "save" and
//! "choose a folder".
//!
//! On Windows, Linux and macOS they are the dialogs of the system (`rfd`).
//!
//! Android has no such dialog for a native app, so the app uses one folder:
//! `Download/RustyAirSDR` ([`shared_dir`]), which each file manager opens.
//! Android 11 and later let an app write there without a permission; on an
//! older Android the app asks for it at the first recording or save. Without
//! it, the folder is the files folder of the app
//! (`Android/data/io.github.ruslanjan.rustyairsdr/files`, [`files_dir`]),
//! which file managers cannot open on Android 11 and later. There:
//! * "save" writes the file with the proposed name into that folder;
//! * "choose a folder" gives that folder;
//! * "open" gives nothing; the Source section lists the recordings of the
//!   folder ([`list_files`]).
//!
//! Each call on Android leaves a notice ([`take_notice`]) that the app shows.

#[cfg(not(any(target_os = "android", test)))]
pub use rfd::FileDialog;

// The tests never open a dialog of the system: they use the folder.
#[cfg(any(target_os = "android", test))]
pub use fallback::FileDialog;

mod access;
mod export;
pub use access::*;
pub use export::written;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The environment variable with the files folder (the Android app sets it).
pub const FILES_DIR_ENV: &str = "RUSTYAIRSDR_FILES_DIR";

static NOTICE: Mutex<Option<String>> = Mutex::new(None);

/// The folder that the dialogs use on Android (None on the desktop).
pub fn files_dir() -> Option<PathBuf> {
    std::env::var_os(FILES_DIR_ENV).filter(|d| !d.is_empty()).map(PathBuf::from)
}

/// The shared folder, once the app may write there.
static SHARED: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The folder for the files that the user takes from the app (recordings,
/// exports) on Android: `Download/RustyAirSDR`. `None` on the desktop, and
/// while the app may not write there.
pub fn shared_dir() -> Option<PathBuf> {
    SHARED.lock().ok().and_then(|s| s.clone())
}

/// Why there is no shared folder (Android), for the message of a recording.
static PROBLEM: Mutex<Option<&'static str>> = Mutex::new(None);

/// Why the last [`ask_shared_dir`] gave no folder; `None` on the desktop.
pub fn shared_problem() -> Option<&'static str> {
    PROBLEM.lock().ok().and_then(|p| *p)
}

/// [`shared_dir`], for a recording or a save that starts now. On an older
/// Android without the permission, Android asks the user for it, at most once
/// per start of the app; a later call then gives the folder.
pub fn ask_shared_dir() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    if shared_dir().is_none() {
        static ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        find_shared_dir(if ASKED.swap(true, std::sync::atomic::Ordering::Relaxed) { Ask::No } else { Ask::Once });
    }
    shared_dir()
}

/// How [`find_shared_dir`] asks for the storage permission of an older Android.
#[cfg(target_os = "android")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ask {
    No,
    /// By itself, at a recording or a save: not when the user refused it for good.
    Once,
    /// The user pressed a button that needs it.
    Button,
}

/// Looks for the shared folder.
#[cfg(target_os = "android")]
fn find_shared_dir(ask: Ask) {
    let (dir, problem) = match crate::android::shared_dir(ask) {
        Ok(d) => (Some(d), None),
        Err(e) => (None, Some(e)),
    };
    if let (Ok(mut s), Ok(mut p)) = (SHARED.lock(), PROBLEM.lock()) {
        (*s, *p) = (dir, problem);
    }
}

/// How many times the old recordings were moved in this run (0 or 1): a list
/// of files that was read before is read again when it changes.
static MOVES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn moves_done() -> u32 {
    MOVES.load(std::sync::atomic::Ordering::Acquire)
}

/// The start of the Android app, before its window: finds the shared folder
/// and moves the recordings of an older version there, in the background.
/// Only the start does this: later, a recording can be open in the old folder
/// (an older Android before the user allows the access), and that one is moved
/// at the next start.
#[cfg(target_os = "android")]
pub fn start_shared_dir() {
    find_shared_dir(Ask::No);
    let (Some(shared), Some(files)) = (shared_dir(), files_dir()) else { return };
    let data = rusty_air_sdr_store::default_root();
    let old = old_folders(&files, &data, &shared);
    // before the first frame, so that the window draws by itself until the end; an old folder is gone after its move
    let saved = std::fs::read_dir(&files).is_ok_and(|d| d.flatten().any(|e| e.file_type().is_ok_and(|t| t.is_file())));
    if saved || old.iter().any(|(from, _)| from.exists()) {
        set_moving(Some(format!("Moving the recordings to {}…", shared.display())));
    }
    let r = std::thread::Builder::new().name("move-recordings".into()).spawn(move || {
        let mut done = crate::move_files::Moved::default();
        let mut say = |d: &crate::move_files::Moved| set_moving(Some(format!("Moving the recordings to {}: {} files done…", shared.display(), d.moved)));
        for (from, to) in old {
            crate::move_files::move_tree(&from, &to, &mut done, &mut say);
        }
        // pictures and lists that were saved while the app had no access
        crate::move_files::move_top(&files, &shared, &mut done, &mut say);
        MOVES.fetch_add(1, std::sync::atomic::Ordering::Release);
        if let Some(t) = moved_text(&done, &shared) {
            log::info!("{t}");
            set_notice(t);
        }
        // after the notice: the window draws again by itself until here
        set_moving(None);
    });
    if let Err(e) = r {
        set_moving(None);
        log::warn!("the recordings were not moved: {e}");
    }
}

/// The folders with recordings of older versions on Android, and their new
/// places. `files`: the files folder of the app; `data`: its data folder.
#[cfg(any(target_os = "android", test))]
fn old_folders(files: &Path, data: &Path, shared: &Path) -> Vec<(PathBuf, PathBuf)> {
    let rec = shared.join("Recordings");
    vec![
        (files.join("Recordings"), rec.clone()),
        (files.join("Clips"), shared.join("Clips")),
        (files.join("Voice"), shared.join("Voice")),
        (data.join("scan-recordings"), rec.join(SCAN)),
        (data.join("ssb-conversations"), rec.join(SSB)),
    ]
}

/// What the user is told after the move (`None`: there was nothing to move).
#[cfg(any(target_os = "android", test))]
fn moved_text(m: &crate::move_files::Moved, shared: &Path) -> Option<String> {
    let ok = format!("{} files moved to {}", m.moved, shared.display());
    match (m.moved, m.failed) {
        (0, 0) => None,
        (_, 0) => Some(ok),
        (_, n) => Some(format!("{ok}. {n} stay in the app's own folder ({}). The next start of the app tries again.", m.why)),
    }
}

/// The line that the window shows while old recordings are moved.
static MOVING: Mutex<Option<String>> = Mutex::new(None);

pub fn moving() -> Option<String> {
    MOVING.lock().ok().and_then(|m| m.clone())
}

#[cfg(any(target_os = "android", test))]
pub(crate) fn set_moving(text: Option<String>) {
    if let Ok(mut m) = MOVING.lock() {
        *m = text;
    }
}

/// The sub-folders of `Recordings` for [`recordings_or`].
pub const SCAN: &str = "Scan";
pub const SSB: &str = "SSB conversations";

/// The file at `path`, or where it is now when the start moved it to the
/// shared folder (the IQ file that was the source before the update).
pub fn moved_file(path: &str) -> String {
    match (shared_dir(), files_dir()) {
        (Some(shared), Some(files)) => moved_file_in(path, &files, &shared),
        _ => path.to_owned(),
    }
}

fn moved_file_in(path: &str, files: &Path, shared: &Path) -> String {
    let p = Path::new(path);
    match in_shared(p, files, shared) {
        Some(new) if !p.exists() && new.exists() => new.to_string_lossy().into_owned(),
        _ => path.to_owned(),
    }
}

/// `dir`, a folder of the user's settings, in the shared folder when it was
/// in the app's own folder `files` (a setting of an older version).
pub fn in_shared(dir: &Path, files: &Path, shared: &Path) -> Option<PathBuf> {
    dir.strip_prefix(files).ok().map(|rest| shared.join(rest))
}

/// The folder for the recordings of a tool: `Recordings/<sub>` of the shared
/// folder on Android (of the app's files folder while there is none), else
/// `other`. Call [`ask_shared_dir`] first when a recording starts.
pub fn recordings_or(sub: &str, other: PathBuf) -> PathBuf {
    let android = shared_dir().or_else(|| files_dir().filter(|_| cfg!(target_os = "android")));
    android.map_or(other, |d| d.join("Recordings").join(sub))
}

/// Makes the folder `dir` and a file in it, to see that a recording can be
/// saved there: Android makes some folders in which an app can write nothing.
pub fn check_writable(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let p = dir.join(format!("rustyairsdr-test-{}-{now}.tmp", std::process::id()));
    let r = std::fs::write(&p, b"test");
    // a folder in which files cannot be deleted is still good for a recording
    let _ = std::fs::remove_file(&p);
    r
}

/// The text that the last dialog left for the user (Android), taken once.
pub fn take_notice() -> Option<String> {
    NOTICE.lock().ok().and_then(|mut n| n.take())
}

pub(crate) fn set_notice(text: String) {
    if let Ok(mut o) = OVER.lock() {
        o.retain(|t| *t != text);
    }
    if let Ok(mut n) = NOTICE.lock() {
        *n = Some(text);
    }
}

/// The last notices that are not true any more: the phone shows a notice for a while.
static OVER: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Take the notice `text` away, also when it is on the screen of the phone.
pub(crate) fn end_notice(text: String) {
    if let Ok(mut n) = NOTICE.lock() {
        n.take_if(|n| *n == text);
    }
    if let Ok(mut o) = OVER.lock() {
        o.push(text);
        let old = o.len().saturating_sub(8);
        o.drain(..old);
    }
}

/// [`end_notice`] took this one away.
pub(crate) fn notice_is_over(text: &str) -> bool {
    OVER.lock().is_ok_and(|o| o.iter().any(|t| t == text))
}

/// The files of `dir` whose extension is in `extensions` (lower case, no
/// dot; empty = all files), newest first, at most `max`.
/// The file names of IQ recordings that File > Open IQ file and the phone's file list offer.
pub const IQ_EXTENSIONS: [&str; 11] = ["cu8", "cs8", "cs16", "ci16", "cf32", "iq", "raw", "bin", "wav", "sigmf-meta", "sigmf-data"];

/// True for the name of an audio recording of the app: its WAV has sound, not radio samples.
pub fn is_audio_recording(name: &str) -> bool {
    name.to_ascii_lowercase().starts_with("rusty_air_sdr_audio_")
}

/// The IQ recordings in `dir` (`list_files` with `IQ_EXTENSIONS`), without the audio recordings of the
/// app and the data file of a SigMF pair: that one is listed by its `.sigmf-meta`.
pub fn list_iq_files(dir: &Path, max: usize) -> Vec<PathBuf> {
    let mut v = list_files(dir, &IQ_EXTENSIONS, usize::MAX);
    v.retain(|p| !(p.extension().is_some_and(|x| x.eq_ignore_ascii_case("sigmf-data")) && rusty_air_sdr_source::sigmf::has_meta(p)));
    v.retain(|p| !p.file_name().is_some_and(|n| is_audio_recording(&n.to_string_lossy())));
    // a Rewind clip: a .cs8 file with its .sigmf-meta
    v.retain(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("sigmf-meta") || x.eq_ignore_ascii_case("sigmf-data")) || std::fs::metadata(p.with_extension("sigmf-meta")).map_or(true, |m| m.len() == 0));
    v.truncate(max);
    v
}

pub fn list_files(dir: &Path, extensions: &[&str], max: usize) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<(std::time::SystemTime, PathBuf)> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .filter(|p| {
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
            extensions.is_empty() || extensions.contains(&ext.as_str())
        })
        .map(|p| (p.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), p))
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    v.into_iter().take(max).map(|(_, p)| p).collect()
}

#[cfg(any(target_os = "android", test))]
mod fallback {
    use super::export::new_name;
    use super::{ask_shared_dir, files_dir, set_notice};
    use std::path::{Path, PathBuf};

    /// The part of `rfd::FileDialog` that the app uses, on one fixed folder.
    #[derive(Debug, Default, Clone)]
    pub struct FileDialog {
        file_name: Option<String>,
        dir: Option<PathBuf>,
    }

    impl FileDialog {
        pub fn new() -> Self {
            Self::default()
        }

        pub fn set_title(self, _title: impl Into<String>) -> Self {
            self
        }

        pub fn add_filter(self, _name: impl Into<String>, _extensions: &[impl ToString]) -> Self {
            self
        }

        pub fn set_file_name(mut self, name: impl Into<String>) -> Self {
            self.file_name = Some(name.into());
            self
        }

        #[cfg_attr(test, allow(dead_code))]
        pub fn set_directory(self, _path: impl AsRef<Path>) -> Self {
            self
        }

        /// The folder for the tests (the app's folder comes from the environment).
        #[cfg(test)]
        pub fn in_dir(mut self, dir: impl Into<PathBuf>) -> Self {
            self.dir = Some(dir.into());
            self
        }

        fn folder(&self) -> Option<PathBuf> {
            let d = self.dir.clone().or_else(ask_shared_dir).or_else(files_dir)?;
            std::fs::create_dir_all(&d).ok()?;
            Some(d)
        }

        pub fn pick_file(self) -> Option<PathBuf> {
            set_notice(match self.folder() {
                Some(d) => format!("Android has no file dialog here. Copy the file to {} and open it from the Source section.", d.display()),
                None => "No folder for files is available.".to_owned(),
            });
            None
        }

        pub fn pick_folder(self) -> Option<PathBuf> {
            let d = self.folder();
            set_notice(match &d {
                Some(d) => format!("The folder is {}.", d.display()),
                None => "No folder for files is available.".to_owned(),
            });
            d
        }

        pub fn save_file(self) -> Option<PathBuf> {
            let Some(d) = self.folder() else {
                set_notice("No folder for files is available.".to_owned());
                return None;
            };
            // only the last part of the name: the file stays in the folder
            let name = self.file_name.as_deref().and_then(|n| Path::new(n).file_name()).map_or_else(|| "rustyairsdr-file".into(), |n| n.to_owned());
            let p = new_name(&d.join(name));
            // the caller writes the file after this, and says how that went (`written`)
            set_notice(format!("The file goes to {}", p.display()));
            Some(p)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fallback::FileDialog as FolderDialog;
    use super::*;

    #[test]
    fn fallback_uses_one_folder() {
        let dir = std::env::temp_dir().join(format!("rustyairsdr-filedlg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = FolderDialog::new().in_dir(&dir).set_title("x").add_filter("CSV", &["csv"]).set_file_name("../a/log.csv").save_file().unwrap();
        assert_eq!(p, dir.join("log.csv"));
        assert!(take_notice().unwrap().contains("log.csv"));
        // the name of a file that is there, or that is being written, is not given again
        let save = || FolderDialog::new().in_dir(&dir).set_file_name("log.csv").save_file().unwrap();
        assert_eq!(save(), dir.join("log_2.csv"));
        std::fs::write(dir.join("log_3.csv"), "the user's").unwrap();
        let p = save();
        assert_eq!(p, dir.join("log_4.csv"));
        // the storage is full: no empty file, and the notice says it
        std::fs::write(&p, "").unwrap();
        assert!(written(&p, Err::<(), _>("no space")).is_err() && !p.exists());
        assert_eq!(take_notice().unwrap(), "Not saved: log_4.csv. no space");
        let p = save();
        std::fs::write(&p, "good").unwrap();
        assert!(written(&p, Ok::<_, String>(())).is_ok() && take_notice().unwrap().starts_with("Saved to"));
        assert!(written(&p, Err::<(), _>("later")).is_err() && p.exists(), "a good file stays");
        assert!(written(&dir.join("log_3.csv"), Err::<(), _>("other")).is_err() && dir.join("log_3.csv").exists());
        take_notice();
        assert_eq!(FolderDialog::new().in_dir(&dir).pick_folder().as_deref(), Some(dir.as_path()));
        assert!(FolderDialog::new().in_dir(&dir).pick_file().is_none());
        assert!(take_notice().unwrap().contains("Source"));
        assert!(take_notice().is_none());

        std::fs::write(dir.join("b.cs8"), b"1").unwrap();
        std::fs::write(dir.join("a.CU8"), b"1").unwrap();
        std::fs::write(dir.join("c.txt"), b"1").unwrap();
        let mut names: Vec<String> = list_files(&dir, &["cs8", "cu8"], 10).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["a.CU8", "b.cs8"]);
        assert_eq!(list_files(&dir, &[], 2).len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_of_the_app_becomes_one_of_the_shared_folder() {
        let (files, shared) = (Path::new("/s/Android/data/x/files"), Path::new("/s/Download/RustyAirSDR"));
        assert_eq!(in_shared(&files.join("Recordings"), files, shared), Some(shared.join("Recordings")));
        assert_eq!(in_shared(Path::new("/s/Documents/mine"), files, shared), None);
        assert_eq!(recordings_or("Scan", "/data/scan".into()), Path::new("/data/scan"));
        // each folder that older versions wrote recordings to has a new place
        let to: Vec<PathBuf> = old_folders(files, Path::new("/data/x"), shared).into_iter().map(|f| f.1).collect();
        assert_eq!(to, ["Recordings", "Clips", "Voice", "Recordings/Scan", "Recordings/SSB conversations"].map(|s| shared.join(s)));
        let mut m = crate::move_files::Moved::default();
        assert_eq!(moved_text(&m, shared), None);
        (m.moved, m.failed, m.why) = (1, 2, "No space left on device".into());
        let t = moved_text(&m, shared).unwrap();
        assert!(t.starts_with("1 files moved") && t.contains("2 stay") && t.contains("No space left"), "{t}");
    }

    #[test]
    fn a_moved_source_file_is_found_again() {
        let t = std::env::temp_dir().join(format!("rasdr_moved_{}", std::process::id()));
        let (files, shared) = (t.join("files"), t.join("shared"));
        std::fs::create_dir_all(files.join("Recordings")).unwrap();
        std::fs::create_dir_all(shared.join("Recordings")).unwrap();
        let old = files.join("Recordings/a.cs8");
        let find = || moved_file_in(&old.to_string_lossy(), &files, &shared);
        assert_eq!(Path::new(&find()), old);
        std::fs::write(shared.join("Recordings/a.cs8"), b"x").unwrap();
        assert_eq!(Path::new(&find()), shared.join("Recordings/a.cs8"));
        // a file that was not moved is used where it is
        std::fs::write(&old, b"x").unwrap();
        assert_eq!(Path::new(&find()), old);
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn a_notice_that_is_over_is_known() {
        super::end_notice("recording 1 ended".into());
        assert!(super::notice_is_over("recording 1 ended") && !super::notice_is_over("recording 2 ended"));
    }

    #[test]
    fn the_iq_list_has_no_audio_recordings() {
        let dir = std::env::temp_dir().join(format!("rasdr_iq_list_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["rusty_air_sdr_audio_nfm_145.500MHz_1.wav", "rusty_air_sdr_audio_nfm_145.500MHz_1.mp3", "SDRSharp_IQ.wav", "rusty_air_sdr_nfm_145.500MHz_2.4Msps_1.cs8", "tm.cs8", "tm.sigmf-meta"] {
            std::fs::write(dir.join(n), b"x").unwrap();
        }
        let mut names: Vec<_> = list_iq_files(&dir, 10).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["SDRSharp_IQ.wav", "rusty_air_sdr_nfm_145.500MHz_2.4Msps_1.cs8", "tm.sigmf-meta"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
