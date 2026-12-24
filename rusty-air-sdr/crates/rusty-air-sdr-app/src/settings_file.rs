// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The file of the saved settings (`app.ron`).
//!
//! eframe writes its settings file in place, so a full storage or a crash
//! during the write cut it, and the next start was a new install. This is the
//! app's own file with the same name, place and format: it is written whole
//! or not at all (`rusty_air_sdr_store::saves`), a failed save is shown and
//! tried again, and each start keeps a copy of what it read (`app.ron.bak`)
//! for the case that the file cannot be read any more.
//!
//! eframe still has to write a file for the place of the window and the
//! memory of egui (the widths of the panels). That is now `window.ron`. The
//! app copies these two values into `app.ron` and makes `window.ron` again
//! from there when it is missing or damaged.

use rusty_air_sdr_core::files::{read_patiently, remove_unfinished, set_aside, unfinished, write_atomic};
use rusty_air_sdr_store::saves;
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

type Values = BTreeMap<String, String>;

/// The keys under which eframe keeps the window and egui's memory.
const WINDOW_KEYS: [&str; 2] = ["window", "egui"];

#[derive(Debug, Default, Clone)]
pub struct SettingsFile {
    path: PathBuf,
    values: Values,
    changed: bool,
    /// The file is there but cannot be read: it is not written, so that it
    /// stays as it is.
    unread: bool,
    /// What the user must know about the start: the settings were damaged.
    pub note: Option<String>,
}

fn with_end(path: &Path, end: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(end);
    p.into()
}

fn parse(bytes: &[u8]) -> Option<Values> {
    ron::from_str(std::str::from_utf8(bytes).ok()?).ok()
}

fn text(v: &Values) -> Option<String> {
    ron::ser::to_string_pretty(v, Default::default()).map_err(|e| log::warn!("settings: {e}")).ok()
}

fn read(path: &Path) -> Option<Values> {
    parse(&std::fs::read(path).ok()?)
}

fn time(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Gives the newest whole temporary file that is newer than `than` its name,
/// so that it is used once, and returns its values.
fn finish_save(path: &Path, than: Option<SystemTime>) -> Option<Values> {
    let mut all: Vec<_> = unfinished(path).into_iter().filter_map(|p| Some((time(&p)?, p))).filter(|(t, _)| than.is_none_or(|than| *t > than)).collect();
    all.sort();
    // the text ends with the bracket that closes it, so a cut file does not read
    let (p, v) = all.into_iter().rev().find_map(|(_, p)| read(&p).map(|v| (p, v)))?;
    std::fs::rename(&p, path).map_err(|e| log::warn!("cannot finish the last save of the settings: {e}")).ok()?;
    log::info!("the last save of the settings was not finished; {} is used", p.display());
    Some(v)
}

impl SettingsFile {
    /// Reads the settings file, or its copy when it is damaged. The damaged
    /// file stays until a save replaces it, so a start before that save
    /// recovers in the same way.
    pub fn open(path: PathBuf) -> SettingsFile {
        let copy = with_end(&path, ".bak");
        let window = path.with_file_name("window.ron");
        let mut f = SettingsFile { path, ..SettingsFile::default() };
        // Android opens the window again in the same process: its last save can be running, or it failed
        saves::wait(Duration::from_secs(5));
        if let Some(v) = saves::unsaved(&f.path).and_then(|b| parse(&b)) {
            f.values = v;
            f.changed = true;
            return f;
        }
        match read_patiently(&f.path) {
            Err(e) if e.kind() == ErrorKind::NotFound => {
                // a new install, or the user removed the settings to start again
                let _ = std::fs::remove_file(&window);
                return f;
            }
            Err(e) => {
                f.values = read(&copy).unwrap_or_default();
                f.unread = true;
                f.note = Some(format!("The saved settings cannot be read ({e}). Changes are not saved in this run, so that the file stays as it is. Check {}, then start the app again.", f.path.display()));
            }
            Ok(b) => match parse(&b) {
                Some(v) => {
                    if std::fs::read(&copy).ok().as_ref() != Some(&b)
                        && let Err(e) = write_atomic(&copy, &b)
                    {
                        log::warn!("cannot keep a copy of the settings: {e}");
                    }
                    f.values = finish_save(&f.path, time(&f.path)).unwrap_or(v);
                }
                None => {
                    log::warn!("{} is damaged", f.path.display());
                    let kept = set_aside(&f.path).map(|p| format!(" The damaged file is kept as {}.", p.display())).unwrap_or_default();
                    let now = match finish_save(&f.path, time(&copy)).or_else(|| read(&copy)) {
                        Some(v) => {
                            f.values = v;
                            f.changed = true;
                            "The last good settings are used."
                        }
                        None => "There is no copy, so the app starts with the standard settings.",
                    };
                    f.note = Some(format!("The saved settings were damaged. {now}{kept}"));
                }
            },
        }
        remove_unfinished(&f.path);
        if read(&window).is_none() {
            let v = f.values.iter().filter(|(k, _)| WINDOW_KEYS.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
            if let Some(t) = text(&v)
                && let Err(e) = write_atomic(&window, t.as_bytes())
            {
                log::warn!("cannot write {}: {e}", window.display());
            }
        }
        f
    }

    /// Opens the settings of a window with these options and gives eframe a
    /// file of its own. None when the system has no place for them.
    pub fn of_window(native: &mut eframe::NativeOptions) -> Option<SettingsFile> {
        let path = native.persistence_path.clone().or_else(|| Some(eframe::storage_dir("rustyairsdr")?.join("app.ron")))?;
        native.persistence_path = Some(path.with_file_name("window.ron"));
        Some(SettingsFile::open(path))
    }

    /// Takes the place of the window and egui's memory from eframe.
    pub fn take_window(&mut self, eframe: &dyn eframe::Storage) {
        for k in WINDOW_KEYS {
            if let Some(v) = eframe.get_string(k) {
                eframe::Storage::set_string(self, k, v);
            }
        }
    }
}

impl eframe::Storage for SettingsFile {
    fn get_string(&self, key: &str) -> Option<String> {
        self.values.get(key).cloned()
    }

    fn set_string(&mut self, key: &str, value: String) {
        if self.values.get(key) != Some(&value) {
            self.values.insert(key.to_owned(), value);
            self.changed = true;
        }
    }

    fn remove_string(&mut self, key: &str) {
        self.changed |= self.values.remove(key).is_some();
    }

    /// Saves on a thread. `saves` keeps a failed save and tries it again.
    fn flush(&mut self) {
        if self.changed
            && !self.unread
            && let Some(t) = text(&self.values)
        {
            self.changed = false;
            saves::later(self.path.clone(), "settings", t.into_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::Storage as _;

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("rusty-air-sdr-settings-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn saved(f: &mut SettingsFile) {
        f.flush();
        assert!(saves::wait(Duration::from_secs(60)));
    }

    #[test]
    fn a_cut_settings_file_gives_the_copy() {
        let t = Dir::new("cut");
        let p = t.0.join("app.ron");
        let mut f = SettingsFile::open(p.clone());
        assert!(f.note.is_none() && f.values.is_empty());
        f.set_string("a", "x".repeat(5000));
        f.set_string("window", "place".into());
        saved(&mut f);
        // the next start reads it and keeps a copy
        let f = SettingsFile::open(p.clone());
        assert!(f.note.is_none() && f.get_string("a").is_some());
        // as the full storage left it
        let whole = std::fs::read(&p).unwrap();
        std::fs::write(&p, &whole[..4096]).unwrap();
        // the app ends before a save works: the next start recovers again
        assert!(SettingsFile::open(p.clone()).get_string("a").is_some());
        let mut f = SettingsFile::open(p.clone());
        assert_eq!(f.get_string("a").unwrap().len(), 5000);
        assert!(f.note.as_ref().unwrap().contains("last good settings"), "{:?}", f.note);
        assert_eq!(std::fs::read(t.0.join("app.ron.corrupt")).unwrap().len(), 4096);
        saved(&mut f);
        assert_eq!(std::fs::read(&p).unwrap(), whole, "the settings are whole again");
        // no copy: the standard settings, and the user is told
        std::fs::remove_file(t.0.join("app.ron.bak")).unwrap();
        std::fs::write(&p, "").unwrap();
        let f = SettingsFile::open(p);
        assert!(f.values.is_empty() && f.note.unwrap().contains("standard settings"));
    }

    #[test]
    fn a_save_that_did_not_get_its_name_is_used() {
        let t = Dir::new("unfinished");
        let p = t.0.join("app.ron");
        std::fs::write(&p, "{\"a\": \"old\"}").unwrap();
        let left = |n: &str, text: &str, s: u64| {
            let f = std::fs::File::create(t.0.join(n)).unwrap();
            std::io::Write::write_all(&mut &f, text.as_bytes()).unwrap();
            f.set_modified(SystemTime::now() + Duration::from_secs(s)).unwrap();
        };
        // the clock was a day ahead when the app was ended
        left("app.ron.7-1.tmp", "{\"a\": \"new\"}", 86400);
        left("app.ron.7-2.tmp", "{\"a\": \"cut", 86401);
        let mut f = SettingsFile::open(p.clone());
        assert_eq!(f.get_string("a").as_deref(), Some("new"));
        assert_eq!(read(&p).unwrap()["a"], "new", "it is the settings file at once");
        assert!(unfinished(&p).is_empty(), "and is used only once");
        f.set_string("a", "newest".into());
        saved(&mut f);
        assert_eq!(SettingsFile::open(p.clone()).get_string("a").as_deref(), Some("newest"));
        // a damaged file: the save that was not finished is newer than the copy
        std::fs::write(&p, "{\"a").unwrap();
        left("app.ron.8-1.tmp", "{\"a\": \"last\"}", 1);
        assert_eq!(SettingsFile::open(p).get_string("a").as_deref(), Some("last"));
    }

    #[test]
    fn a_failed_save_is_not_forgotten_by_the_next_window() {
        let t = Dir::new("failed");
        let dir = t.0.join("sub");
        std::fs::write(&dir, "in the place of the folder").unwrap();
        let mut f = SettingsFile { path: dir.join("app.ron"), ..SettingsFile::default() };
        f.set_string("a", "new".into());
        saved(&mut f);
        let mut g = SettingsFile::open(f.path.clone());
        assert_eq!(g.get_string("a").as_deref(), Some("new"));
        std::fs::remove_file(&dir).unwrap();
        saved(&mut g);
        assert_eq!(read(&f.path).unwrap()["a"], "new");
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_written() {
        let t = Dir::new("unread");
        // a folder cannot be read as a file
        let p = t.0.join("app.ron");
        std::fs::create_dir_all(&p).unwrap();
        let mut f = SettingsFile::open(p.clone());
        assert!(f.note.as_ref().unwrap().contains("cannot be read"));
        f.set_string("a", "b".into());
        saved(&mut f);
        assert!(p.is_dir() && !saves::failed(&p));
    }

    #[test]
    fn eframe_has_its_own_file() {
        let t = Dir::new("window");
        let p = t.0.join("app.ron");
        // the file of an earlier version of the app, as eframe wrote it
        std::fs::write(&p, "{\n    \"window\": \"w\",\n    \"egui\": \"e\",\n    \"rusty-air-sdr-settings\": \"(a:1)\",\n}").unwrap();
        let mut native = eframe::NativeOptions { persistence_path: Some(p.clone()), ..Default::default() };
        let f = SettingsFile::of_window(&mut native).unwrap();
        let window = t.0.join("window.ron");
        assert_eq!(native.persistence_path.as_ref(), Some(&window));
        assert_eq!(f.get_string("rusty-air-sdr-settings").as_deref(), Some("(a:1)"));
        assert_eq!(read(&window).unwrap(), Values::from([("window".into(), "w".into()), ("egui".into(), "e".into())]));
        // settings that the user removed do not come back
        std::fs::remove_file(&p).unwrap();
        assert!(SettingsFile::open(p).values.is_empty() && !window.exists());
    }
}
