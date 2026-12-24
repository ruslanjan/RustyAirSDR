// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What install and delete may do with a folder of the user plugin folder. The author of a plugin can have the
//! project itself there, so a folder is replaced or deleted only when it holds nothing but the files that install
//! writes. A replace keeps the old plugin (as `.<id>.old`) until the new one is in its place.

use std::io;
use std::path::{Path, PathBuf};

/// The start of the names of the texts that install copies.
const TEXTS: [&str; 4] = ["README", "LICENSE", "LICENCE", "COPYING"];
/// Files that a file manager puts into each folder that it shows.
const FILE_MANAGER: [&str; 3] = [".DS_Store", "Thumbs.db", "desktop.ini"];

/// The end of the name of a folder that is being deleted.
const DELETED: &str = ".deleted";

/// True for the name of a text that install copies.
pub(crate) fn is_text_name(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    TEXTS.iter().any(|t| name.starts_with(t))
}

/// The first item (by name) of the folder `dir` that install does not write, or None. A link is no folder.
pub(crate) fn foreign_item(dir: &Path) -> Result<Option<String>, String> {
    let text = |e: io::Error| format!("{}: {e}", dir.display());
    if !dir.symlink_metadata().map_err(text)?.is_dir() {
        return Err(format!("{} is not a folder. Move it to another place", dir.display()));
    }
    let wasm = crate::set::read_manifest(dir).map(|m| m.wasm).unwrap_or_default();
    let mut found: Option<String> = None;
    for e in std::fs::read_dir(dir).map_err(text)? {
        let e = e.map_err(text)?;
        let name = e.file_name().to_string_lossy().into_owned();
        let ours = name == "plugin.toml"
            || name == wasm
            || name.ends_with(".wasm")
            || is_text_name(&name)
            || FILE_MANAGER.contains(&name.as_str());
        let file = e.file_type().is_ok_and(|t| t.is_file());
        if !(ours && file) && found.as_ref().is_none_or(|f| name < *f) {
            found = Some(name);
        }
    }
    Ok(found)
}

/// Deletes a folder that holds only the files of an installed plugin. No folder: nothing to do.
fn clear(dir: &Path) -> Result<(), String> {
    if dir.symlink_metadata().is_err() {
        return Ok(());
    }
    if let Some(item) = foreign_item(dir)? {
        return Err(format!(
            "the folder {} is in the way and holds {item}. Move it to another place, then install again",
            dir.display()
        ));
    }
    std::fs::remove_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))
}

/// What to do when Windows refuses to move a folder: it does so while a file in it is open.
fn in_use(e: &io::Error) -> &'static str {
    // 32: the file is in use (a sharing violation)
    if e.kind() == io::ErrorKind::PermissionDenied || (cfg!(windows) && e.raw_os_error() == Some(32)) {
        " If another program has this folder or a file in it open, close that program and try again"
    } else {
        ""
    }
}

/// Deletes the plugin folder `dir`, or nothing: the folder gets the hidden name `.<name>.deleted` first, which
/// fails as a whole when a file in it is in use.
pub(crate) fn delete(dir: &Path, rename: impl Fn(&Path, &Path) -> io::Result<()>) -> Result<(), String> {
    let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let gone = dir.with_file_name(format!(".{name}{DELETED}"));
    clear(&gone)?;
    rename(dir, &gone).map_err(|e| format!("{}: {e}. Nothing was deleted.{}", dir.display(), in_use(&e)))?;
    // a file that is in use stays there, and the next start deletes it: the plugin itself is gone
    if let Err(e) = clear(&gone) {
        log::warn!("{e}");
    }
    Ok(())
}

/// The absolute path without links, also when the last parts of it are not there.
fn real(p: &Path) -> PathBuf {
    match (p.canonicalize(), p.parent(), p.file_name()) {
        (Ok(r), ..) => r,
        (_, Some(up), Some(name)) if !up.as_os_str().is_empty() => real(up).join(name),
        _ => p.to_path_buf(),
    }
}

/// The three places of one plugin id in the user plugin folder.
pub(crate) struct Place {
    pub target: PathBuf,
    /// The copy that is not complete yet.
    pub part: PathBuf,
    /// The plugin that was there before.
    old: PathBuf,
}

impl Place {
    pub fn new(user_dir: &Path, id: &str) -> Place {
        Place { target: user_dir.join(id), part: user_dir.join(format!(".{id}.part")), old: user_dir.join(format!(".{id}.old")) }
    }

    /// Refuses an install that would delete more than an installed plugin; then the place is ready for a copy.
    pub fn prepare(&self, src: &Path) -> Result<(), String> {
        let (from, to) = (real(src), real(&self.target));
        if from == to {
            return Err("this plugin folder is the installed plugin".into());
        }
        let holds = |a: &Path, b: &Path| b.starts_with(a);
        if [&to, &real(&self.part), &real(&self.old)].iter().any(|p| holds(p, &from)) || holds(&from, &to) {
            return Err(format!(
                "install writes the folder {}, and one of this folder and the folder that you chose ({}) is inside the \
                 other. Move your project out of the plugins folder, then install it from there",
                self.target.display(),
                src.display()
            ));
        }
        self.recover()?;
        if self.target.symlink_metadata().is_ok()
            && let Some(item) = foreign_item(&self.target)?
        {
            return Err(format!(
                "install replaces the folder {}, but this folder holds {item}, which is not a part of an installed \
                 plugin. Nothing was changed. Move the folder to another place, then install again",
                self.target.display()
            ));
        }
        clear(&self.part)
    }

    /// After a stop in the middle of [`Place::swap`]: the old plugin comes back when the new one is not there.
    fn recover(&self) -> Result<(), String> {
        if self.old.symlink_metadata().is_ok() && self.target.symlink_metadata().is_err() {
            return std::fs::rename(&self.old, &self.target).map_err(|e| format!("{}: {e}", self.target.display()));
        }
        clear(&self.old)
    }

    /// Puts the complete copy at its place. When that fails, the old plugin is there again.
    pub fn swap(&self, rename: impl Fn(&Path, &Path) -> io::Result<()>) -> Result<(), String> {
        let text = |e: io::Error| format!("{}: {e}. Nothing was changed.{}", self.target.display(), in_use(&e));
        let there = self.target.symlink_metadata().is_ok();
        if there {
            rename(&self.target, &self.old).map_err(text)?;
        }
        if let Err(e) = rename(&self.part, &self.target) {
            if there && let Err(back) = rename(&self.old, &self.target) {
                return Err(format!(
                    "{}: {e}. The plugin that was there is now in {} ({back}). The next start puts it back",
                    self.target.display(),
                    self.old.display()
                ));
            }
            return Err(text(e));
        }
        // a file that is in use stays: the next install or start deletes it
        if let Err(e) = clear(&self.old) {
            log::warn!("{e}");
        }
        Ok(())
    }
}

/// Repairs the user plugin folder after an install or a delete that was stopped in the middle (see [`Place`] and
/// [`delete`]).
pub(crate) fn recover(user_dir: &Path) {
    for e in std::fs::read_dir(user_dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') && name.ends_with(DELETED) {
            if let Err(why) = clear(&e.path()) {
                log::warn!("{why}");
            }
            continue;
        }
        let id = name.strip_prefix('.').and_then(|n| n.strip_suffix(".old"));
        if let Some(id) = id.filter(|id| crate::manifest::is_id(id, 24))
            && let Err(why) = Place::new(user_dir, id).recover()
        {
            log::warn!("plugin {id}: {why}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn folder(dir: &Path, text: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("plugin.toml"), text).unwrap();
    }

    fn text(dir: &Path) -> String {
        std::fs::read_to_string(dir.join("plugin.toml")).unwrap()
    }

    #[test]
    fn a_replace_that_fails_keeps_the_old_plugin() {
        let user = std::env::temp_dir().join(format!("rusty-air-sdr-plugin-replace-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&user);
        let p = Place::new(&user, "acme");
        // rename number `bad` fails (another program has a file open)
        let fails_at = |bad: &'static [u32]| {
            let n = Cell::new(0);
            move |a: &Path, b: &Path| {
                n.set(n.get() + 1);
                if bad.contains(&n.get()) { Err(io::Error::other("in use")) } else { std::fs::rename(a, b) }
            }
        };
        for bad in [&[1][..], &[2]] {
            folder(&p.target, "old");
            folder(&p.part, "new");
            let e = p.swap(fails_at(bad)).unwrap_err();
            assert!(e.contains("in use") && e.contains("Nothing was changed"), "{e}");
            assert_eq!(text(&p.target), "old");
            assert!(!p.old.exists());
        }
        // it cannot be put back: it is not lost, and the next start or install has it again
        let e = p.swap(fails_at(&[2, 3])).unwrap_err();
        assert!(e.contains(".acme.old") && !p.target.exists() && text(&p.old) == "old", "{e}");
        recover(&user);
        assert!(text(&p.target) == "old" && !p.old.exists());

        p.swap(fails_at(&[])).unwrap();
        assert!(text(&p.target) == "new" && !p.old.exists() && !p.part.exists());
        // a rest of a stopped install, with the new plugin in its place
        folder(&p.old, "old");
        recover(&user);
        assert!(text(&p.target) == "new" && !p.old.exists());
        // a folder of the user with such a name is not deleted
        folder(&p.old, "old");
        std::fs::write(p.old.join("notes.c"), "mine").unwrap();
        recover(&user);
        assert!(p.prepare(Path::new("/nowhere")).unwrap_err().contains("notes.c") && p.old.join("notes.c").is_file());
        let _ = std::fs::remove_dir_all(&user);
    }
    #[test]
    fn a_delete_takes_the_whole_plugin_or_nothing() {
        let user = std::env::temp_dir().join(format!("rusty-air-sdr-plugin-delete-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&user);
        let (dir, gone) = (user.join("acme"), user.join(".acme.deleted"));
        folder(&dir, "x");
        std::fs::write(dir.join("a.wasm"), "x").unwrap();
        let e = delete(&dir, |_, _| Err(io::ErrorKind::PermissionDenied.into())).unwrap_err();
        assert!(e.contains("Nothing was deleted") && e.contains("close that program"), "{e}");
        assert!(dir.join("plugin.toml").is_file() && dir.join("a.wasm").is_file());
        delete(&dir, |a, b| std::fs::rename(a, b)).unwrap();
        assert!(!dir.exists() && !gone.exists());
        // the rest of a delete goes at the next start
        folder(&gone, "x");
        recover(&user);
        assert!(!gone.exists());
        let _ = std::fs::remove_dir_all(&user);
    }
}
