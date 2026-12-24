// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The plugin state (safe mode, disabled plugins) and install / remove in
//! the user plugin folder.

mod common;

use common::{TempDir, mode_manifest, wat_plugin};
use rusty_air_sdr_plugin::manage::{install, install_from, is_user_plugin, load_order, plugin_folders, remove, winner};
use rusty_air_sdr_plugin::{PluginDir, PluginSet, State};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

fn ok_wasm() -> Vec<u8> {
    wat_plugin(r#"(func (export "rusty_air_sdr_mode_process") (param i32 i32))"#)
}

fn dirs(t: &TempDir) -> Vec<PluginDir> {
    vec![PluginDir { path: t.0.clone(), source: "test" }]
}

fn ids(set: &PluginSet) -> Vec<&str> {
    set.plugins.iter().map(|p| p.manifest.id.as_str()).collect()
}

#[test]
fn the_state_file_keeps_safe_mode_and_the_disabled_plugins() {
    let t = TempDir::new("state");
    assert_eq!(State::load(&t.0), State::default());
    let mut s = State::default();
    s.set_enabled("beta", false);
    s.set_enabled("alpha", false);
    s.set_enabled("Not An Id", false);
    s.set_enabled("alpha", false);
    assert_eq!(s.disabled, ["alpha", "beta"]);
    s.set_enabled("beta", true);
    s.safe_mode = true;
    s.save(&t.0).unwrap();
    assert_eq!(State::load(&t.0), State { safe_mode: true, disabled: vec!["alpha".into()], ..State::default() });
    assert!(s.is_disabled("alpha") && !s.is_disabled("beta"));
    // A file that is not correct gives safe mode: the disabled list is not known.
    std::fs::write(State::path(&t.0), "safe_mode = [").unwrap();
    let mut s = State::load(&t.0);
    assert!(s.safe_mode && s.disabled.is_empty());
    assert!(s.damaged.contains("state.toml cannot be read: line 1: ") && !s.damaged.contains('\n'), "{}", s.damaged);
    // The next change keeps the file for the user, then writes a correct one.
    s.safe_mode = false;
    let kept = s.save(&t.0).unwrap();
    assert_eq!(kept, Some(t.0.join("state.toml.corrupt")));
    assert_eq!(std::fs::read_to_string(t.0.join("state.toml.corrupt")).unwrap(), "safe_mode = [");
    assert_eq!(State::load(&t.0), State::default());
    // Ids that are not correct are ignored.
    std::fs::write(State::path(&t.0), "disabled = [\"ok_1\", \"../x\", \"\"]").unwrap();
    assert_eq!(State::load(&t.0).disabled, ["ok_1"]);
}

#[test]
fn a_state_file_that_cannot_be_read_is_not_replaced() {
    let t = TempDir::new("state-unread");
    // a folder cannot be read as a file
    std::fs::create_dir_all(State::path(&t.0)).unwrap();
    assert!(State::load(&t.0).safe_mode);
    assert!(State::default().save(&t.0).is_err());
    assert!(State::path(&t.0).is_dir());
}

#[test]
fn disabled_plugins_and_safe_mode_are_not_loaded() {
    let t = TempDir::new("skip");
    let wasm = ok_wasm();
    t.plugin("a", &mode_manifest("alpha"), Some(&wasm));
    t.plugin("b", &mode_manifest("beta"), Some(&wasm));
    t.plugin("bad", "abi = 99\n", None);
    let set = PluginSet::load(dirs(&t));
    assert_eq!(ids(&set), ["alpha", "beta"]);
    assert!(set.skipped.is_empty() && set.rejected.len() == 1);

    let mut state = State::default();
    state.set_enabled("beta", false);
    let set = PluginSet::load_with(dirs(&t), state);
    assert_eq!(ids(&set), ["alpha"]);
    assert_eq!(set.skipped.len(), 1);
    assert_eq!((set.skipped[0].manifest.id.as_str(), set.skipped[0].why), ("beta", "disabled"));
    assert_eq!(set.rejected.len(), 1, "a bad folder is still reported");
    let text = rusty_air_sdr_plugin::report(&set, &[]);
    assert!(text.contains("not loaded (disabled): beta"), "{text}");

    let set = PluginSet::load_with(dirs(&t), State { safe_mode: true, ..State::default() });
    assert!(set.plugins.is_empty());
    assert_eq!(set.skipped.iter().map(|k| k.why).collect::<Vec<_>>(), ["safe mode", "safe mode"]);
}

/// Puts `p.wasm` where cargo puts it, in the project folder `dir`.
fn build_into(dir: &Path, wasm: &[u8]) -> PathBuf {
    let release = dir.join("target/wasm32-unknown-unknown/release");
    std::fs::create_dir_all(release.join("deps/a/b/c/d/e")).unwrap();
    std::fs::write(release.join("p.wasm"), wasm).unwrap();
    release
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> =
        std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    v.sort();
    v
}

/// A plugin cannot read files, so install copies only the manifest, the WebAssembly file and
/// the README and licence texts: not the source, the folders or other files.
#[test]
fn install_checks_and_copies_and_remove_stays_in_the_user_folder() {
    let src = TempDir::new("src");
    let user = TempDir::new("user");
    let wasm = ok_wasm();
    let good = src.plugin("anything", &mode_manifest("alpha"), Some(&wasm));
    std::fs::create_dir_all(good.join("doc/1/2/3/4/5")).unwrap();
    std::fs::create_dir_all(good.join("LICENSES")).unwrap();
    for f in ["doc/readme.txt", "README.md", "LICENSE-MIT", "Copying", "notes.txt", "other.wasm"] {
        std::fs::write(good.join(f), "text").unwrap();
    }
    std::fs::write(good.join("README.png"), [0x89, b'P', 0xFF]).unwrap();
    std::fs::write(good.join("README.long"), vec![b'a'; (1 << 20) + 1]).unwrap();
    assert_eq!(install_from(&good, &user.0).unwrap(), "alpha");
    let target = user.0.join("alpha");
    assert_eq!(names(&target), ["Copying", "LICENSE-MIT", "README.md", "p.wasm", "plugin.toml"]);
    assert_eq!(plugin_folders(&user.0), std::slice::from_ref(&target));
    // A second install replaces the first; no temporary folder stays.
    std::fs::write(good.join("README.md"), "new text").unwrap();
    std::fs::remove_file(good.join("Copying")).unwrap();
    assert_eq!(install_from(&good, &user.0).unwrap(), "alpha");
    assert_eq!(std::fs::read_to_string(target.join("README.md")).unwrap(), "new text");
    assert!(!target.join("Copying").exists());
    assert_eq!(names(&user.0), ["alpha"]);
    assert!(install_from(&target, &user.0).is_err(), "the installed folder cannot be its own source");

    // Folders that are not plugins are refused, nothing is copied and the installed plugin stays.
    let bad = src.plugin("bad", &mode_manifest("alpha"), Some(b"not wasm"));
    assert!(install_from(&bad, &user.0).unwrap_err().contains("not valid"));
    let large = src.plugin("large", &mode_manifest("alpha"), Some(&vec![0; (16 << 20) + 1]));
    assert!(install_from(&large, &user.0).unwrap_err().contains("larger"));
    assert_eq!(std::fs::read(target.join("p.wasm")).unwrap(), wasm);
    assert_eq!(names(&user.0), ["alpha"]);

    // Remove: only a plugin folder directly in the user folder.
    assert!(is_user_plugin(&target, &user.0));
    assert!(remove(&good, &user.0).is_err() && good.is_dir());
    assert!(remove(&user.0, &user.0).is_err());
    assert!(remove(&target.join("doc"), &user.0).is_err());
    assert!(remove(&user.0.join("alpha/../../x"), &user.0).is_err());
    remove(&target, &user.0).unwrap();
    assert!(!target.exists() && user.0.is_dir());
}

/// The folder of a Cargo project: the WebAssembly file is beside the manifest or in the release
/// folder of cargo, the newer one wins.
#[test]
fn install_takes_the_file_that_cargo_built() {
    let src = TempDir::new("cargo-src");
    let user = TempDir::new("cargo-user");
    let dir = src.plugin("my-crate", &mode_manifest("alpha"), None);
    std::fs::write(dir.join("Cargo.toml"), "[package]").unwrap();
    let release = build_into(&dir, &ok_wasm());
    let done = install(&dir, &user.0).unwrap();
    assert_eq!((done.id.as_str(), done.wasm.as_deref()), ("alpha", Some(&*release.join("p.wasm"))));
    assert_eq!(names(&user.0.join("alpha")), ["p.wasm", "plugin.toml"]);
    // the release folder itself: it is clearly the one of this project
    assert_eq!(install_from(&release, &user.0).unwrap(), "alpha");

    let beside = dir.join("p.wasm");
    std::fs::write(&beside, ok_wasm()).unwrap();
    let set_time = |p: &Path, secs: u64| {
        let f = std::fs::File::options().write(true).open(p).unwrap();
        f.set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000 + secs)).unwrap();
    };
    set_time(&dir.join("Cargo.toml"), 0);
    for (a, b, want) in [(10, 20, &release.join("p.wasm")), (20, 10, &beside), (10, 10, &beside)] {
        set_time(&beside, a);
        set_time(&release.join("p.wasm"), b);
        assert_eq!(install(&dir, &user.0).unwrap().wasm.as_ref(), Some(want), "{a} {b}");
    }

    // the source was changed after the build
    std::fs::remove_file(&beside).unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    for f in ["src/lib.rs", "src/notes.txt", "README.md"] {
        std::fs::write(dir.join(f), "").unwrap();
    }
    let newer = |cargo: u64, lib: u64| {
        set_time(&dir.join("Cargo.toml"), cargo);
        set_time(&dir.join("src/lib.rs"), lib);
        install(&dir, &user.0).unwrap().source_newer
    };
    set_time(&release.join("p.wasm"), 100);
    assert_eq!((newer(90, 90), newer(101, 102), newer(90, 110), newer(110, 90)), (false, false, true, true));
}

/// Install replaces and delete deletes a whole folder: never one with the project of the user in it.
#[test]
fn a_project_in_the_plugins_folder_is_not_deleted() {
    let user = TempDir::new("project-user");
    let src = TempDir::new("project-src");
    let good = src.plugin("p", &mode_manifest("acme"), Some(&ok_wasm()));
    // the repository is plugins/acme, the crate plugins/acme/plugin
    let git = user.0.join("acme/.git");
    std::fs::create_dir_all(&git).unwrap();
    let inside = user.plugin("acme/plugin", &mode_manifest("acme"), Some(&ok_wasm()));
    for from in [&inside, &good] {
        let e = install_from(from, &user.0).unwrap_err();
        assert!(e.contains(&*user.0.join("acme").to_string_lossy()) && e.contains("Move"), "{e}");
    }
    assert!(git.is_dir() && inside.join("p.wasm").is_file());
    // the plugins folder is in the project
    let e = install_from(&good, &good.join("data/plugins")).unwrap_err();
    assert!(e.contains("inside the other"), "{e}");
    assert_eq!(names(&good), ["p.wasm", "plugin.toml"]);

    // a folder that was copied by hand, with its source
    let user = TempDir::new("project-hand");
    let hand = user.plugin("acme", &mode_manifest("acme"), Some(b"old"));
    std::fs::write(hand.join("Cargo.toml"), "").unwrap();
    std::fs::create_dir_all(hand.join("src")).unwrap();
    for e in [install_from(&good, &user.0).unwrap_err(), remove(&hand, &user.0).unwrap_err()] {
        assert!(e.contains(&*hand.to_string_lossy()) && e.contains("holds Cargo.toml"), "{e}");
    }
    assert_eq!(names(&hand), ["Cargo.toml", "p.wasm", "plugin.toml", "src"]);
    // a folder with the name of a text or of the WebAssembly file is a folder
    std::fs::remove_file(hand.join("Cargo.toml")).unwrap();
    std::fs::rename(hand.join("src"), hand.join("LICENSES")).unwrap();
    assert!(remove(&hand, &user.0).unwrap_err().contains("holds LICENSES"));
    std::fs::remove_dir(hand.join("LICENSES")).unwrap();
    // the files of install and of a file manager: replaced, then deleted
    std::fs::write(hand.join("README.md"), "").unwrap();
    std::fs::write(hand.join(".DS_Store"), "").unwrap();
    assert_eq!(install_from(&good, &user.0).unwrap(), "acme");
    assert_eq!((names(&hand).len(), names(&user.0)), (2, vec!["acme".to_owned()]));
    remove(&hand, &user.0).unwrap();
    assert!(names(&user.0).is_empty());
}

/// The first folder with an id wins: the order of the names in one plugins folder counts too.
#[test]
fn the_winner_is_the_folder_that_the_program_loads() {
    let (user, other) = (TempDir::new("order-user"), TempDir::new("order-other"));
    let ok = ok_wasm();
    let first = user.plugin("a_copy", &mode_manifest("acme"), Some(&ok));
    let second = user.plugin("acme", &mode_manifest("acme"), Some(&ok));
    let third = other.plugin("a", &mode_manifest("acme"), Some(&ok));
    let dirs = [user.0.clone(), other.0.clone()];
    let check = |want: &Path| {
        let order = load_order(&dirs);
        assert_eq!(winner(&order, "acme"), Some(want));
        let set = PluginSet::load(dirs.iter().map(|d| PluginDir { path: d.clone(), source: "test" }).collect());
        assert_eq!(set.plugins[0].dir, want);
    };
    check(&first);
    // a folder that does not load leaves its place to the next
    std::fs::write(first.join("p.wasm"), "no").unwrap();
    check(&second);
    std::fs::remove_dir_all(&second).unwrap();
    check(&third);
    assert_eq!(winner(&load_order(&dirs), "none"), None);
}

#[test]
fn a_failed_install_says_what_to_do() {
    let src = TempDir::new("help-src");
    let user = TempDir::new("help-user");
    let why = |dir: &Path| install_from(dir, &user.0).unwrap_err();
    // no manifest; a release folder without a project above it
    let e = why(&src.0);
    assert!(e.contains("no plugin.toml") && e.contains("Choose the folder that contains plugin.toml"), "{e}");
    let e = why(&build_into(&src.0, &ok_wasm()));
    assert!(e.contains("Choose the folder that contains plugin.toml"), "{e}");
    // not built, with cargo and without
    let dir = src.plugin("p", &mode_manifest("alpha"), None);
    let e = why(&dir);
    assert!(e.contains("p.wasm is not in") && e.contains("beside plugin.toml") && !e.contains("cargo"), "{e}");
    std::fs::write(dir.join("Cargo.toml"), "[package]").unwrap();
    let e = why(&dir);
    assert!(
        e.contains("target/wasm32-unknown-unknown/release")
            && e.contains("cargo build --release --target wasm32-unknown-unknown")
            && e.contains("CARGO_TARGET_DIR"),
        "{e}"
    );
    // built, but the manifest has another name
    let release = build_into(&dir, &ok_wasm());
    std::fs::rename(release.join("p.wasm"), release.join("my_crate.wasm")).unwrap();
    let e = why(&dir);
    assert!(e.contains("wasm = \"my_crate.wasm\""), "{e}");
    assert!(names(&user.0).is_empty());
}

#[cfg(unix)]
#[test]
fn install_does_not_follow_links() {
    use std::os::unix::fs::symlink;
    let src = TempDir::new("link-src");
    let user = TempDir::new("link-user");
    let secret = src.0.join("secret.txt");
    std::fs::write(&secret, "secret").unwrap();
    // a text that is a link is left out
    let p = src.plugin("p", &mode_manifest("alpha"), Some(&ok_wasm()));
    symlink(&secret, p.join("README.md")).unwrap();
    assert_eq!(install_from(&p, &user.0).unwrap(), "alpha");
    assert_eq!(names(&user.0.join("alpha")), ["p.wasm", "plugin.toml"]);
    remove(&user.0.join("alpha"), &user.0).unwrap();
    // the two files of the plugin and the folder `target` must not be links
    let q = src.plugin("q", &mode_manifest("alpha"), None);
    symlink(p.join("p.wasm"), q.join("p.wasm")).unwrap();
    assert!(install_from(&q, &user.0).unwrap_err().contains("is a link"));
    let r = src.plugin("r", &mode_manifest("alpha"), None);
    build_into(&src.0.join("elsewhere"), &ok_wasm());
    symlink(src.0.join("elsewhere/target"), r.join("target")).unwrap();
    assert!(install_from(&r, &user.0).unwrap_err().contains("p.wasm is not in"));
    let s = src.0.join("s");
    std::fs::create_dir_all(&s).unwrap();
    symlink(p.join("plugin.toml"), s.join("plugin.toml")).unwrap();
    assert!(install_from(&s, &user.0).unwrap_err().contains("is a link"));
    assert!(names(&user.0).is_empty());
}
