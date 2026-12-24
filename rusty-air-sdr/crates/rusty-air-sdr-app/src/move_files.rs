// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Moves the recordings of an older version from the app's own folder, which
//! file managers cannot open on Android 11 and later, to the shared folder.
//! No file is ever overwritten, and a file that cannot be moved stays.
//!
//! The files of one recording (the two of a SigMF pair, a call and its JSON
//! file) have the same name before the extension. They move together, and get
//! the same new name when a recording with the old one is there. The number of
//! the new name is written to a small file in the old folder first
//! ([`NUMBER`]), so that a move that was stopped goes on with the same name at
//! the next start of the app.

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{Error, Read, Result, Write};
use std::path::{Path, PathBuf};

use crate::notes_file::NOTES;

/// The end of the name of a copy that is not complete.
const PART: &str = ".moving";
/// The extension of the file that holds the number of a recording's new name
/// while the recording moves.
const NUMBER: &str = "move-number";

/// What a move did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Moved {
    /// Files that are in the new folder now.
    pub moved: usize,
    /// Files that stay in the old folder.
    pub failed: usize,
    /// Why the last of them could not be moved.
    pub why: String,
}

/// Moves all files under `from` to the same place under `to`, and adds what it
/// did to `done`. `progress` is called after each recording.
pub fn move_tree(from: &Path, to: &Path, done: &mut Moved, progress: &mut dyn FnMut(&Moved)) {
    move_dir(from, to, true, done, progress);
    // only an empty folder can be removed
    let _ = std::fs::remove_dir(from);
}

/// The same for the files of `from` only: its folders, and `from` itself, stay.
#[cfg(any(target_os = "android", test))]
pub fn move_top(from: &Path, to: &Path, done: &mut Moved, progress: &mut dyn FnMut(&Moved)) {
    move_dir(from, to, false, done, progress);
}

/// `deep`: with the folders in `from`.
fn move_dir(from: &Path, to: &Path, deep: bool, done: &mut Moved, progress: &mut dyn FnMut(&Moved)) {
    // first: the app may have been stopped after the last old file was gone
    remove_parts(to);
    let Ok(rd) = std::fs::read_dir(from) else {
        return;
    };
    let mut taken: HashSet<String> = std::fs::read_dir(to).map(|d| d.flatten().map(|e| stem(&e.path())).collect()).unwrap_or_default();
    let mut recordings: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    let mut notes = false;
    for e in rd.flatten() {
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => {
                if deep {
                    move_tree(&p, &to.join(e.file_name()), done, progress);
                }
            }
            Ok(t) if t.is_file() && e.file_name() == NOTES => notes = true,
            Ok(t) if t.is_file() => recordings.entry(p.with_extension("")).or_default().push(p),
            _ => {}
        }
    }
    let mut renamed = BTreeMap::new();
    for (name, files) in &mut recordings {
        let number_file = with_extension(name, NUMBER);
        files.retain(|f| *f != number_file);
        files.sort();
        match move_recording(files, to, &number_file, &mut taken) {
            Ok(n) => {
                done.moved += files.len();
                if n > 1 {
                    renamed.extend(files.iter().map(|f| (name_of(f), name_of(&numbered(f, n)))));
                }
            }
            Err(e) => {
                log::warn!("{} was not moved: {e}", name.display());
                done.failed += files.iter().filter(|f| f.exists()).count();
                done.why = e.to_string();
            }
        }
        progress(done);
    }
    if notes && let Err(e) = move_notes(&from.join(NOTES), &crate::notes_file::notes_file(to), &renamed) {
        log::warn!("the notes of {} were not moved: {e}", from.display());
    }
}

/// The name before the extension; the shared storage of Android has no
/// difference between capital and small letters.
fn stem(p: &Path) -> String {
    p.file_stem().unwrap_or_default().to_string_lossy().to_lowercase()
}

fn name_of(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// `p` with `.ext` added (a dot in the name of `p` stays).
fn with_extension(p: &Path, ext: &str) -> PathBuf {
    let mut s = p.to_path_buf().into_os_string();
    s.push(format!(".{ext}"));
    s.into()
}

/// Adds the library notes of the old folder to those of the new one, under
/// the new names of the files. A note that is there already stays.
fn move_notes(old: &Path, new: &Path, renamed: &BTreeMap<String, String>) -> Result<()> {
    let load = |p: &Path| -> Result<BTreeMap<String, String>> { Ok(serde_json::from_str(&std::fs::read_to_string(p)?)?) };
    let mut all = if new.exists() { load(new)? } else { BTreeMap::new() };
    for (file, note) in load(old)? {
        all.entry(renamed.get(&file).cloned().unwrap_or(file)).or_insert(note);
    }
    rusty_air_sdr_store::util::write_atomic(new, serde_json::to_string_pretty(&all)?.as_bytes())?;
    std::fs::remove_file(old)
}

/// Removes the copies that a stop of the app left incomplete.
fn remove_parts(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for p in rd.flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().ends_with(PART)) {
        let _ = std::fs::remove_file(p);
    }
}

/// Moves the files of one recording into `to` and gives the number of its new
/// name (1: the old name). With an error before the new files are complete,
/// all old files stay; after that, the next start goes on from `number_file`.
fn move_recording(files: &[PathBuf], to: &Path, number_file: &Path, taken: &mut HashSet<String>) -> Result<usize> {
    let Some(first) = files.first() else {
        // stopped after the last file
        std::fs::remove_file(number_file)?;
        return Ok(1);
    };
    std::fs::create_dir_all(to)?;
    let mut started = std::fs::read_to_string(number_file).ok().and_then(|t| t.trim().parse().ok());
    // Android does not list the files of an earlier install, and this app cannot read them, but their names are taken
    let is_other = |n: usize| files.iter().zip(with_number(files, to, n)).any(|(a, b)| std::fs::symlink_metadata(&b).is_ok() && !same_content(a, &b));
    // no file has moved under this number yet, and none can
    if started.is_some_and(|n| files.iter().all(|f| f.exists()) && is_other(n)) {
        std::fs::remove_file(number_file)?;
        started = None;
    }
    let n = match started {
        Some(n) => n,
        // a complete copy without a number: the version before this one was stopped
        None if files.iter().zip(with_number(files, to, 1)).all(|(a, b)| same_content(a, &b)) => 1,
        None => (1..10_000).find(|n| !taken.contains(&stem(&numbered(first, *n))) && !is_other(*n)).ok_or_else(|| Error::other("no free name"))?,
    };
    if started.is_none()
        && let Err(e) = write_number(number_file, n)
    {
        let _ = std::fs::remove_file(number_file);
        return Err(e);
    }
    taken.insert(stem(&numbered(first, n)));
    let r = finish_move(files, &with_number(files, to, n));
    // nothing was moved in this or an earlier start: the next one looks for a name again
    let untouched = started.is_none() && files.iter().all(|f| f.exists()) && with_number(files, to, n).iter().all(|f| !f.exists());
    if r.is_ok() || untouched {
        let _ = std::fs::remove_file(number_file);
    }
    r.map(|()| n)
}

fn write_number(p: &Path, n: usize) -> Result<()> {
    let mut f = File::create(p)?;
    f.write_all(n.to_string().as_bytes())?;
    f.sync_all()
}

/// Moves `old` to the names `new`. A file that is there already, from a move
/// that was stopped, is not made again.
fn finish_move(old: &[PathBuf], new: &[PathBuf]) -> Result<()> {
    let (mut a, mut b) = (Vec::new(), Vec::new());
    for (o, n) in old.iter().zip(new) {
        if std::fs::symlink_metadata(n).is_err() {
            a.push(o.clone());
            b.push(n.clone());
        } else if !same_content(o, n) {
            return Err(Error::other(format!("{} is another file", n.display())));
        }
    }
    if !a.is_empty() && !rename_all(&a, &b)? {
        // the two folders can be on different file systems for the app
        copy_all(&a, &b)?;
    }
    // the files that were copied, now or before the stop
    old.iter().filter(|p| p.exists()).try_for_each(std::fs::remove_file)
}

/// The names of `files` in `to`; `n` over 1 adds `_n` before each extension.
fn with_number(files: &[PathBuf], to: &Path, n: usize) -> Vec<PathBuf> {
    files.iter().map(|f| numbered(&to.join(f.file_name().unwrap_or_default()), n)).collect()
}

fn numbered(p: &Path, n: usize) -> PathBuf {
    if n < 2 {
        return p.to_path_buf();
    }
    let stem = p.file_stem().unwrap_or_default().to_string_lossy();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    p.with_file_name(format!("{stem}_{n}{ext}"))
}

/// Renames all files. False: a file cannot be renamed, and all have their old
/// names. An error: some have the new name and did not get the old one back.
fn rename_all(old: &[PathBuf], new: &[PathBuf]) -> Result<bool> {
    for (i, (a, b)) in old.iter().zip(new).enumerate() {
        if std::fs::rename(a, b).is_err() {
            old.iter().zip(new).take(i).try_for_each(|(a, b)| std::fs::rename(b, a))?;
            return Ok(false);
        }
    }
    Ok(true)
}

/// Copies all files. When a step fails, no copy stays. When the first old file
/// then cannot be removed, the copies go too: else each start would add one.
fn copy_all(old: &[PathBuf], new: &[PathBuf]) -> Result<()> {
    // a new name for each try: Android can keep a deleted file's name taken for some time
    let try_id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let parts: Vec<PathBuf> = new.iter().map(|p| with_extension(p, &format!("{try_id}{PART}"))).collect();
    let copied = old.iter().zip(&parts).try_for_each(|(a, b)| copy(a, b)).and_then(|()| match rename_all(&parts, new)? {
        true => Ok(()),
        false => Err(Error::other("the copies could not get their names")),
    });
    if let Err(e) = copied {
        remove_all(&parts);
        return Err(e);
    }
    if let Err(e) = std::fs::remove_file(&old[0]) {
        remove_all(new);
        return Err(e);
    }
    Ok(())
}

fn remove_all(files: &[PathBuf]) {
    for p in files {
        let _ = std::fs::remove_file(p);
    }
}

fn copy(src: &Path, to: &Path) -> Result<()> {
    let mut i = File::open(src)?;
    let mut o = File::create_new(to)?;
    let want = i.metadata()?.len();
    let n = std::io::copy(&mut i, &mut o)?;
    if n != want {
        return Err(Error::other(format!("{n} of {want} bytes copied")));
    }
    // the Recording library sorts by this time
    if let Ok(t) = i.metadata().and_then(|m| m.modified()) {
        let _ = o.set_modified(t);
    }
    o.sync_all()
}

/// True when both files can be read and hold the same bytes.
fn same_content(a: &Path, b: &Path) -> bool {
    let same = || -> Result<bool> {
        let (mut a, mut b) = (File::open(a)?, File::open(b)?);
        let mut left = a.metadata()?.len();
        if left != b.metadata()?.len() {
            return Ok(false);
        }
        let (mut x, mut y) = (vec![0; 1 << 18], vec![0; 1 << 18]);
        while left > 0 {
            let n = left.min(x.len() as u64) as usize;
            a.read_exact(&mut x[..n])?;
            b.read_exact(&mut y[..n])?;
            if x[..n] != y[..n] {
                return Ok(false);
            }
            left -= n as u64;
        }
        Ok(true)
    };
    same().unwrap_or(false)
}

/// Moves one file to the free name `to`. When the move was stopped before, it goes on.
/// With an error the old file stays.
pub fn move_file(from: &Path, to: &Path) -> Result<()> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
        remove_parts(dir);
    }
    finish_move(&[from.to_path_buf()], &[to.to_path_buf()])
}

/// `p`, or `p` with `_2`, `_3` ... before its extension when a file has the name or `taken` says so.
pub fn free_name(p: &Path, taken: impl Fn(&Path) -> bool) -> PathBuf {
    (1..10_000).map(|n| numbered(p, n)).find(|p| std::fs::symlink_metadata(p).is_err() && !taken(p)).unwrap_or_else(|| p.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty folder of this test with `old` and `new` in it.
    fn folders(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let t = std::env::temp_dir().join(format!("rasdr_move_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let (old, new) = (t.join("old"), t.join("new"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        (t, old, new)
    }

    fn run(from: &Path, to: &Path) -> (usize, usize) {
        let mut m = Moved::default();
        move_tree(from, to, &mut m, &mut |_| {});
        assert_eq!(m.failed > 0, !m.why.is_empty());
        (m.moved, m.failed)
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    fn write(dir: &Path, files: &[(&str, &str)]) {
        for (n, text) in files {
            let p = dir.join(n);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
    }

    #[test]
    fn moves_the_files_and_overwrites_none() {
        let (t, old, new) = folders("all");
        write(&old, &[("a.wav", "old"), ("Calls/2026-12-01/c.wav", "call")]);
        write(&new, &[("a.wav", "new"), ("b.wav.123.moving", "cut")]);
        assert_eq!(run(&old, &new), (2, 0));
        assert_eq!(names(&new), ["Calls", "a.wav", "a_2.wav"]);
        assert_eq!(std::fs::read(new.join("a.wav")).unwrap(), b"new");
        assert_eq!(std::fs::read(new.join("a_2.wav")).unwrap(), b"old");
        assert_eq!(std::fs::read(new.join("Calls/2026-12-01/c.wav")).unwrap(), b"call");
        assert!(!old.exists());
        // a part that was left is removed, also when the old folder is gone
        write(&new, &[("c.wav.9.moving", "cut")]);
        assert_eq!(run(&old, &new), (0, 0));
        assert_eq!(names(&new), ["Calls", "a.wav", "a_2.wav"]);
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn the_files_of_one_recording_get_the_same_new_name() {
        let (t, old, new) = folders("pair");
        write(&old, &[("r.sigmf-data", "iq"), ("r.sigmf-meta", "meta")]);
        // only one of the two names is taken, by another recording
        write(&new, &[("r.sigmf-meta", "other")]);
        write(&old, &[("notes.json", r#"{"r.sigmf-meta": "mine"}"#)]);
        write(&new, &[("notes.json", r#"{"r.sigmf-meta": "theirs"}"#)]);
        assert_eq!(run(&old, &new), (2, 0));
        let notes: BTreeMap<String, String> = serde_json::from_str(&std::fs::read_to_string(new.join("notes.json")).unwrap()).unwrap();
        assert_eq!((notes["r.sigmf-meta"].as_str(), notes["r_2.sigmf-meta"].as_str()), ("theirs", "mine"));
        assert!(!old.exists());
        std::fs::remove_file(new.join("notes.json")).unwrap();
        assert_eq!(names(&new), ["r.sigmf-meta", "r_2.sigmf-data", "r_2.sigmf-meta"]);
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn a_recording_moves_as_a_whole_or_stays() {
        let (t, old, new) = folders("whole");
        write(&old, &[("r.sigmf-data", "iq"), ("r.sigmf-meta", "meta")]);
        let files = [old.join("r.sigmf-data"), old.join("r.sigmf-meta")];
        // the second file cannot be written: its place is in a folder that is not there
        let bad = [new.join("r.sigmf-data"), new.join("none/r.sigmf-meta")];
        assert!(!rename_all(&files, &bad).unwrap());
        assert!(copy_all(&files, &bad).is_err());
        assert_eq!(names(&old), ["r.sigmf-data", "r.sigmf-meta"]);
        assert!(names(&new).is_empty());
        // the copy between two file systems gives the same bytes and time
        let time = |p: &Path| std::fs::metadata(p).unwrap().modified().unwrap();
        let was = time(&files[0]);
        let good = [new.join("r.sigmf-data"), new.join("r.sigmf-meta")];
        copy_all(&files, &good).unwrap();
        // the caller removes the others
        assert_eq!(names(&old), ["r.sigmf-meta"]);
        assert_eq!(names(&new), ["r.sigmf-data", "r.sigmf-meta"]);
        assert_eq!(std::fs::read(&good[0]).unwrap(), b"iq");
        assert_eq!(time(&good[0]), was);
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn a_copy_that_was_complete_is_not_made_again() {
        let (t, old, new) = folders("again");
        write(&old, &[("r.sigmf-data", "iq"), ("r.sigmf-meta", "meta")]);
        write(&new, &[("r.sigmf-data", "iq"), ("r.sigmf-meta", "meta")]);
        assert_eq!(run(&old, &new), (2, 0));
        assert_eq!(names(&new), ["r.sigmf-data", "r.sigmf-meta"]);
        assert!(!old.exists());
        let _ = std::fs::remove_dir_all(&t);
    }

    /// The state after a stop at each step of a move to the name `r_2` (`r` is another recording).
    #[test]
    fn a_move_that_was_stopped_goes_on_with_the_same_name() {
        const DATA: (&str, &str) = ("r.sigmf-data", "iq");
        const META: (&str, &str) = ("r.sigmf-meta", "meta");
        const NUM: (&str, &str) = ("r.move-number", "2");
        const DATA2: (&str, &str) = ("r_2.sigmf-data", "iq");
        const META2: (&str, &str) = ("r_2.sigmf-meta", "meta");
        type Files = &'static [(&'static str, &'static str)];
        let states: [(Files, Files); 6] = [
            (&[DATA, META, NUM], &[]),
            // between the two renames
            (&[META, NUM], &[DATA2]),
            // between the copy and the names of the copies
            (&[DATA, META, NUM], &[("r_2.sigmf-data.7.moving", "i"), ("r_2.sigmf-meta.7.moving", "meta")]),
            (&[DATA, META, NUM], &[DATA2, ("r_2.sigmf-meta.7.moving", "meta")]),
            // between the two removals, and after them
            (&[META, NUM], &[DATA2, META2]),
            (&[NUM], &[DATA2, META2]),
        ];
        for (i, (in_old, in_new)) in states.iter().enumerate() {
            let (t, old, new) = folders(&format!("stop{i}"));
            write(&new, &[("r.sigmf-data", "other")]);
            write(&old, in_old);
            write(&new, in_new);
            assert_eq!(run(&old, &new).1, 0, "state {i}");
            assert_eq!(names(&new), ["r.sigmf-data", "r_2.sigmf-data", "r_2.sigmf-meta"], "state {i}");
            assert_eq!(std::fs::read(new.join("r.sigmf-data")).unwrap(), b"other");
            assert_eq!(std::fs::read(new.join("r_2.sigmf-data")).unwrap(), b"iq");
            assert!(!old.exists(), "state {i}");
            let _ = std::fs::remove_dir_all(&t);
        }
    }

    #[test]
    fn a_hidden_file_of_an_earlier_install_takes_its_name() {
        // an older version of the app stopped at this number, before any file moved
        for number in [None, Some("1")] {
            let (t, old, new) = folders(&format!("hidden_{}", number.is_some()));
            write(&old, &[("r.sigmf-data", "iq"), ("r.sigmf-meta", "meta")]);
            write(&new, &[("r.sigmf-meta", "other")]);
            let files = [old.join("r.sigmf-data"), old.join("r.sigmf-meta")];
            let number_file = old.join("r.move-number");
            if let Some(n) = number {
                std::fs::write(&number_file, n).unwrap();
            }
            // Android does not list the file, so its name is not in the set
            assert_eq!(move_recording(&files, &new, &number_file, &mut HashSet::new()).unwrap(), 2);
            assert_eq!(names(&new), ["r.sigmf-meta", "r_2.sigmf-data", "r_2.sigmf-meta"]);
            assert_eq!(std::fs::read(new.join("r.sigmf-meta")).unwrap(), b"other");
            assert!(names(&old).is_empty());
            let _ = std::fs::remove_dir_all(&t);
        }
    }

    #[test]
    fn a_file_that_cannot_be_moved_stays() {
        let (t, old, _) = folders("bad");
        write(&old, &[("a.wav", "x")]);
        std::fs::write(t.join("file"), b"").unwrap();
        assert_eq!(run(&old, &t.join("file/new")), (0, 1));
        assert!(old.join("a.wav").exists());
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn saved_files_move_and_the_folders_beside_them_stay() {
        let t = std::env::temp_dir().join(format!("rasdr_move_top_{}", std::process::id()));
        let (from, to) = (t.join("files"), t.join("shared"));
        std::fs::create_dir_all(from.join("plugins")).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        for (p, b) in [("files/sstv.png", "new"), ("files/log.csv", "log"), ("files/plugins/a.wasm", "x"), ("shared/sstv.png", "other")] {
            std::fs::write(t.join(p), b).unwrap();
        }
        let mut m = Moved::default();
        move_top(&from, &to, &mut m, &mut |_| {});
        assert_eq!((m.moved, m.failed), (2, 0));
        let read = |p: &str| std::fs::read_to_string(t.join(p)).unwrap();
        assert_eq!([read("shared/sstv.png"), read("shared/sstv_2.png"), read("shared/log.csv")], ["other", "new", "log"]);
        assert!(from.join("plugins/a.wasm").exists() && !from.join("sstv.png").exists() && !to.join("plugins").exists());
        let _ = std::fs::remove_dir_all(&t);
    }
}
