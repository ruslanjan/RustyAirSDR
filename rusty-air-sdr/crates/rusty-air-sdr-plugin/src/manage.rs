// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Install and remove plugins in the user plugin folder (port of the
//! install and remove functions of the plugin manager of the C++ program,
//! `core/src/plugin`). The plugin store of the C++ program is not ported,
//! because it uses the RustyAirSDR server.
//!
//! A plugin cannot read files, so install takes only what the program and
//! the user need: `plugin.toml`, the WebAssembly file that it names, and the
//! README and licence texts beside it. The source is a plugin folder or the
//! folder of a Cargo project: then the WebAssembly file is taken from
//! `target/wasm32-unknown-unknown/release`. Install never follows a link.
//! [`Plugin::load`] checks the copy before it replaces an installed plugin.
//! `replace.rs` keeps a project that is in the plugins folder from being deleted.
//! A change has an effect at the next start of the program.

use crate::manifest::MAX_MANIFEST;
use crate::runtime::MAX_WASM;
use crate::replace::{Place, foreign_item, is_text_name};
use crate::set::{Kind, MAX_FOLDERS, Plugin, Rejected, read_limited, read_manifest};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Where cargo puts the WebAssembly file, from the folder of the project.
const RELEASE: [&str; 3] = ["target", "wasm32-unknown-unknown", "release"];
const BUILD: &str = "cargo build --release --target wasm32-unknown-unknown";
/// The most text files (README, LICENSE, COPYING) that one install copies.
const MAX_TEXTS: usize = 20;
/// The largest text file that install copies, bytes.
const MAX_TEXT: u64 = 1 << 20;
/// The most entries of `src` whose time is compared with the time of the build.
const MAX_SOURCES: usize = 1000;
/// Some file systems keep times in steps of 2 s: a smaller difference says nothing.
const TIME_STEP: Duration = Duration::from_secs(2);

/// What [`install`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// The plugin id.
    pub id: String,
    /// The WebAssembly file that was copied; None for a plugin with signatures only.
    pub wasm: Option<PathBuf>,
    /// The source of the Cargo project is newer than the WebAssembly file: it was not built again.
    pub source_newer: bool,
}

/// The size and the time of a file that is not a link.
fn plain_file(p: &Path) -> Option<std::fs::Metadata> {
    p.symlink_metadata().ok().filter(std::fs::Metadata::is_file)
}

/// `target/wasm32-unknown-unknown/release` of the project `src`, when no part of it is a link.
fn release_dir(src: &Path) -> Option<PathBuf> {
    RELEASE.iter().try_fold(src.to_path_buf(), |dir, part| {
        let dir = dir.join(part);
        dir.symlink_metadata().is_ok_and(|m| m.is_dir()).then_some(dir)
    })
}

/// The folder with `plugin.toml`: `src`, or the project folder when `src` is its release folder.
fn plugin_root(src: &Path) -> Result<PathBuf, String> {
    let manifest = src.join("plugin.toml");
    if plain_file(&manifest).is_some() {
        return Ok(src.to_path_buf());
    }
    if manifest.symlink_metadata().is_ok_and(|m| m.is_symlink()) {
        return Err(format!("{} is a link. Install does not follow links.", manifest.display()));
    }
    if src.ends_with(RELEASE.iter().collect::<PathBuf>())
        && let Some(root) = src.ancestors().nth(RELEASE.len())
        && ["plugin.toml", "Cargo.toml"].iter().all(|f| plain_file(&root.join(f)).is_some())
    {
        return Ok(root.to_path_buf());
    }
    Err(format!(
        "the folder {} has no plugin.toml file. Choose the folder that contains plugin.toml (for a Rust \
         plugin: the folder with Cargo.toml, not its target folder).",
        src.display()
    ))
}

/// The WebAssembly file `name` of the plugin in `root`: beside `plugin.toml` or in the
/// release folder of cargo, the newer one when the two are there.
fn find_wasm(root: &Path, name: &str) -> Result<PathBuf, String> {
    let beside = root.join(name);
    let release = release_dir(root);
    let built = release.as_ref().map(|d| d.join(name));
    let time = |p: &Path| plain_file(p).map(|m| m.modified().ok());
    match (time(&beside), built.as_deref().and_then(time), built) {
        (Some(a), Some(b), Some(built)) if b > a => Ok(built),
        (Some(_), ..) => Ok(beside),
        (None, Some(_), Some(built)) => Ok(built),
        _ => Err(no_wasm(root, name, &beside, release.as_deref())),
    }
}

/// Why there is no WebAssembly file, and what to do.
fn no_wasm(root: &Path, name: &str, beside: &Path, release: Option<&Path>) -> String {
    if beside.symlink_metadata().is_ok_and(|m| m.is_symlink()) {
        return format!("{} is a link. Install does not follow links.", beside.display());
    }
    if plain_file(&root.join("Cargo.toml")).is_none() {
        return format!(
            "the file {name} is not in {}. Build the plugin and put {name} beside plugin.toml, then install \
             the folder again.",
            root.display()
        );
    }
    let other = release.and_then(|d| std::fs::read_dir(d).ok()).and_then(|rd| {
        let mut names = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned());
        names.find(|n| n.ends_with(".wasm"))
    });
    if let Some(other) = other {
        return format!(
            "the file {name} is not there, but {other} is in {}. Write wasm = \"{other}\" in plugin.toml, or \
             build the plugin again.",
            RELEASE.join("/")
        );
    }
    format!(
        "the file {name} is not in {} and not in its folder {}. Run \"{BUILD}\" in this folder, then install \
         it again. For a member of a cargo workspace, or with CARGO_TARGET_DIR, cargo puts the file into another \
         target folder: copy {name} from there beside plugin.toml.",
        root.display(),
        RELEASE.join("/")
    )
}

/// Copies one file, when it is not larger than `max` bytes. The copy is made from the bytes
/// that were read, so it cannot become larger than the limit.
fn copy_limited(from: &Path, to: &Path, max: u64) -> Result<(), String> {
    let data = read_limited(from, max)?;
    std::fs::write(to, data).map_err(|e| format!("{}: {e}", to.display()))
}

/// Copies the README, licence and COPYING texts directly in `root`. One that is a link, too
/// large or not text is left out: the plugin runs without it.
fn copy_texts(root: &Path, dst: &Path) -> Result<(), String> {
    let entries = std::fs::read_dir(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let mut names: Vec<_> = entries.flatten().map(|e| e.file_name()).collect();
    names.retain(|n| is_text_name(&n.to_string_lossy()));
    names.sort();
    let mut left = MAX_TEXTS;
    for n in names {
        let from = root.join(&n);
        if left == 0 || plain_file(&from).is_none() {
            continue;
        }
        let Ok(data) = read_limited(&from, MAX_TEXT) else { continue };
        if std::str::from_utf8(&data).is_ok() {
            let to = dst.join(&n);
            std::fs::write(&to, data).map_err(|e| format!("{}: {e}", to.display()))?;
            left -= 1;
        }
    }
    Ok(())
}

/// True when `Cargo.toml` or a file directly in `src` of the Cargo project `root` is newer than `wasm`.
fn source_newer(root: &Path, wasm: &Path) -> bool {
    let time = |p: &Path| plain_file(p).and_then(|m| m.modified().ok());
    let (Some(built), Some(cargo)) = (time(wasm), time(&root.join("Cargo.toml"))) else { return false };
    let newer = |t: SystemTime| t.duration_since(built).is_ok_and(|d| d > TIME_STEP);
    let sources = std::fs::read_dir(root.join("src")).into_iter().flatten().flatten().take(MAX_SOURCES);
    newer(cargo) || sources.map(|e| e.path()).any(|p| p.extension().is_some_and(|x| x == "rs") && time(&p).is_some_and(newer))
}

/// Checks the plugin in the folder `src` and installs it: see [`install`]. Returns the plugin id.
pub fn install_from(src: &Path, user_dir: &Path) -> Result<String, String> {
    install(src, user_dir).map(|i| i.id)
}

/// Checks the plugin in the folder `src` and copies its files into `user_dir`, as the folder
/// with the name of the plugin id. A plugin of the same id that is there is replaced; a folder
/// that holds more than an installed plugin is not.
pub fn install(src: &Path, user_dir: &Path) -> Result<Installed, String> {
    let src = &plugin_root(src)?;
    let manifest = read_manifest(src)?;
    let id = manifest.id;
    let place = Place::new(user_dir, &id);
    place.prepare(src)?;
    let wasm = match manifest.wasm.as_str() {
        "" => None,
        name => Some(find_wasm(src, name)?),
    };
    let part = &place.part;
    let copy = || {
        std::fs::create_dir_all(part).map_err(|e| format!("{}: {e}", part.display()))?;
        copy_texts(src, part)?;
        copy_limited(&src.join("plugin.toml"), &part.join("plugin.toml"), MAX_MANIFEST)?;
        if let Some(w) = &wasm {
            copy_limited(w, &part.join(&manifest.wasm), MAX_WASM)?;
        }
        // The copy must be a correct plugin before it replaces a plugin.
        Plugin::load(part).map_err(|e| crate::output::one_line(&e))?;
        place.swap(|a, b| std::fs::rename(a, b))
    };
    if let Err(e) = copy() {
        let _ = std::fs::remove_dir_all(part);
        return Err(e);
    }
    if let Some(w) = &wasm {
        log::info!("plugin {id}: installed with the WebAssembly file {}", w.display());
    }
    let source_newer = wasm.as_ref().is_some_and(|w| source_newer(src, w));
    Ok(Installed { id, wasm, source_newer })
}

/// True when `dir` is a plugin folder directly in `user_dir`: only such a
/// folder can be removed.
pub fn is_user_plugin(dir: &Path, user_dir: &Path) -> bool {
    let direct = match (dir.parent().map(Path::canonicalize), user_dir.canonicalize()) {
        (Some(Ok(p)), Ok(u)) => p == u,
        _ => false,
    };
    direct && dir.symlink_metadata().is_ok_and(|m| m.is_dir()) && dir.join("plugin.toml").is_file()
}

/// Removes the plugin folder `dir`, which must be directly in `user_dir` and hold nothing but
/// the files of an installed plugin.
pub fn remove(dir: &Path, user_dir: &Path) -> Result<(), String> {
    if !is_user_plugin(dir, user_dir) {
        return Err(format!("{} is not a plugin in the user plugin folder", dir.display()));
    }
    if let Some(item) = foreign_item(dir)? {
        return Err(format!(
            "the folder {} holds {item}, which is not a part of an installed plugin. Nothing was deleted. Move your \
             files to another place, or delete the folder with a file manager",
            dir.display()
        ));
    }
    crate::replace::delete(dir, |a, b| std::fs::rename(a, b))
}

/// The folders directly in `dir`, sorted; not the hidden ones and the `.part` folders of an install.
fn folders(dir: &Path) -> Vec<PathBuf> {
    let hidden = |p: &Path| {
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        name.starts_with('.') || name.ends_with(".part")
    };
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir() && !hidden(p)).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// The plugin folders directly in `dir`, sorted.
pub fn plugin_folders(dir: &Path) -> Vec<PathBuf> {
    let mut v = folders(dir);
    v.retain(|p| p.join("plugin.toml").is_file());
    v
}

/// The plugin folders of `dirs` in the order in which the program loads them, with their plugin ids.
pub fn load_order(dirs: &[PathBuf]) -> Vec<(String, PathBuf)> {
    let all = dirs.iter().flat_map(|d| plugin_folders(d).into_iter().take(MAX_FOLDERS));
    all.filter_map(|dir| Some((read_manifest(&dir).ok()?.id, dir))).collect()
}

/// The folder that the program uses for the plugin `id` at the next start: the first one of [`load_order`]
/// that it can load.
pub fn winner<'a>(order: &'a [(String, PathBuf)], id: &str) -> Option<&'a Path> {
    let mut same = order.iter().filter(|o| o.0 == id).map(|o| o.1.as_path());
    let first = same.next()?;
    let Some(second) = same.next() else { return Some(first) };
    // more than one: a folder that does not load leaves its place to the next
    [first, second].into_iter().chain(same).find(|d| Plugin::load(d).is_ok())
}

/// What is in the plugins folder `dir` at a wrong place, with what to do: a `plugin.toml` directly in it,
/// a plugin one folder too deep, and a folder that is no plugin.
pub fn misplaced(dir: &Path) -> Vec<Rejected> {
    let mut v = Vec::new();
    let mut add = |dir: PathBuf, why: String, kind: Kind| v.push(Rejected { dir, why, kind, stamp: 0 });
    let direct = dir.join("plugin.toml");
    if direct.is_file() {
        let why = "it is directly in the plugins folder. Make a folder for the plugin in the plugins folder, and move \
                   plugin.toml and the .wasm file into it";
        add(direct, why.into(), Kind::Misplaced);
    }
    for d in folders(dir).into_iter().take(MAX_FOLDERS) {
        if d.join("plugin.toml").is_file() {
            continue;
        }
        match plugin_folders(&d).first() {
            Some(deep) => {
                let why = format!(
                    "the plugin is one folder too deep. Move the folder {} into {}",
                    deep.display(),
                    dir.display()
                );
                add(d, why, Kind::Misplaced);
            }
            None => add(d, "there is no plugin.toml file in this folder".into(), Kind::NoPlugin),
        }
    }
    v
}

/// A number that changes when `plugin.toml` or the WebAssembly file of the plugin folder changes.
pub(crate) fn stamp(dir: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    let text = read_limited(&dir.join("plugin.toml"), MAX_MANIFEST);
    let manifest = text.as_ref().ok().and_then(|t| std::str::from_utf8(t).ok()).map(crate::manifest::parse);
    text.hash(&mut h);
    if let Some(Ok(m)) = manifest
        && !m.wasm.is_empty()
    {
        read_limited(&dir.join(&m.wasm), MAX_WASM).hash(&mut h);
    }
    h.finish()
}
