// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the Plugins window. The test plugins have signatures only, thus
//! they need no WebAssembly file.

use super::plugins::*;
use super::tests::{draw, temp_dir};
use rusty_air_sdr_core::Station;
use rusty_air_sdr_plugin::{PluginDir, PluginSet, State};
use std::path::Path;

fn plugin(root: &Path, folder: &str, id: &str) -> std::path::PathBuf {
    let d = root.join(folder);
    std::fs::create_dir_all(&d).unwrap();
    let text = format!(
        "abi = 1\nid = \"{id}\"\nname = \"Plugin {id}\"\nversion = \"1.2\"\nauthor = \"A\"\nlicense = \"GPL-3.0-or-later\"\n\
         [[signature]]\nname = \"Sig {id}\"\nfamily = \"Plugins\"\nmodulation = \"carrier\"\nbandwidth = [50, 400]\nduty = \"bursty\"\nbands = [[433.05, 434.79]]\n"
    );
    std::fs::write(d.join("plugin.toml"), text).unwrap();
    d
}

const LOADED: Now = Now::Loaded { nothing: false };

fn load(dirs: &[&Path]) -> PluginSet {
    let dirs: Vec<_> = dirs.iter().map(|d| PluginDir { path: d.to_path_buf(), source: "test" }).collect();
    let state = State::load(&dirs[0].path);
    PluginSet::load_with(dirs, state)
}

fn find(p: &PluginsPanel, id: &str) -> Row {
    p.list.iter().find(|r| r.id == id).cloned().unwrap()
}

fn text(p: &PluginsPanel, id: &str) -> String {
    find(p, id).state_text(&p.state).0
}

#[test]
fn a_state_file_that_was_locked_at_the_start_keeps_its_list() {
    let dir = std::env::temp_dir().join(format!("rusty-air-sdr-plugin-locked-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let file = State::path(&dir);
    // a folder cannot be read as a file
    std::fs::create_dir_all(&file).unwrap();
    let mut p = PluginsPanel::with_dir(Some(dir.clone()));
    assert!(p.state.safe_mode);
    std::fs::remove_dir(&file).unwrap();
    std::fs::write(&file, "safe_mode = false\ndisabled = [\"one\"]\n").unwrap();
    p.set_enabled("two", false);
    assert_eq!(State::load(&dir), State { safe_mode: false, disabled: vec!["one".into(), "two".into()], ..State::default() });
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_list_shows_what_the_run_did_and_what_is_new() {
    let root = temp_dir("plugins-list");
    let (user, other, src) = (root.join("user"), root.join("other"), root.join("src"));
    plugin(&user, "alpha", "alpha");
    plugin(&user, "beta", "beta");
    plugin(&other, "gamma", "gamma");
    std::fs::create_dir_all(user.join("bad")).unwrap();
    std::fs::write(user.join("bad/plugin.toml"), "abi = 99\n").unwrap();
    let mut state = State::default();
    state.set_enabled("beta", false);
    state.save(&user).unwrap();
    let set = load(&[&user, &other]);
    assert_eq!(set.rejected.len(), 1, "{:?}", set.rejected);

    let mut p = PluginsPanel::with_dir(Some(user.clone()));
    assert!(p.state.is_disabled("beta"));
    p.refresh(Some(&set), &[]);
    assert_eq!(p.list.len(), 4);
    let a = find(&p, "alpha");
    assert_eq!((a.now.clone(), a.removable, a.title().as_str()), (LOADED, true, "Plugin alpha 1.2"));
    assert!(a.detail.contains("A, GPL-3.0-or-later") && a.detail.contains("Signatures: Sig alpha"), "{}", a.detail);
    assert_eq!(find(&p, "beta").now, Now::Skipped);
    let g = find(&p, "gamma");
    assert_eq!((g.now, g.removable), (LOADED, false), "a plugin of another folder cannot be deleted");
    assert!(matches!(&p.list[0].now, Now::Rejected(_)), "the problems are first");

    // Install: the new plugin is in the list, for the next start.
    let new = plugin(&src, "anything", "delta");
    p.install(&new);
    assert!(p.note.starts_with("Installed the plugin delta. It loads at the next start") && !p.failed, "{}", p.note);
    p.refresh(Some(&set), &[]);
    assert_eq!(find(&p, "delta").now, Now::New);
    p.install(&root.join("none"));
    assert!(p.note.starts_with("Could not install") && p.failed, "{}", p.note);

    // Enable, disable and safe mode go into the state file.
    p.set_enabled("beta", true);
    p.set_enabled("alpha", false);
    p.set_safe_mode(true);
    assert_eq!(State::load(&user), State { safe_mode: true, disabled: vec!["alpha".into()], ..State::default() });
    p.set_safe_mode(false);

    // Delete: only in the user folder. A loaded plugin stays in the list, because it is still in use.
    p.remove(&other.join("gamma"));
    assert!(p.note.starts_with("Could not delete") && other.join("gamma").is_dir(), "{}", p.note);
    p.remove(&user.join("alpha"));
    assert!(p.note.ends_with("It stays in use until the program stops.") && !user.join("alpha").exists(), "{}", p.note);
    p.remove(&user.join("delta"));
    assert_eq!(p.note, "Deleted Plugin delta.");
    p.refresh(Some(&set), &[]);
    assert!(p.list.iter().all(|r| r.id != "delta"));
    let a = find(&p, "alpha");
    assert!(!a.can_load() && !a.removable);
    assert_eq!(text(&p, "alpha"), "loaded until the program stops; its folder is deleted");

    let st = Station::default();
    p.confirm = Some(user.join("beta"));
    draw(&mut p, &st);
    draw(&mut PluginsPanel::with_dir(None), &st);
    let _ = std::fs::remove_dir_all(root);
}

/// The text of a row says what is so now and what changes at the next start.
#[test]
fn the_state_follows_each_change() {
    let root = temp_dir("plugins-state");
    let (user, src, other) = (root.join("user"), root.join("src"), root.join("other"));
    for id in ["alpha", "off"] {
        plugin(&user, id, id);
    }
    plugin(&other, "gamma", "gamma");
    State { disabled: vec!["off".into()], ..State::default() }.save(&user).unwrap();
    let set = load(&[&user, &other]);
    let mut p = PluginsPanel::with_dir(Some(user.clone()));
    p.refresh(Some(&set), &[]);
    assert_eq!((text(&p, "alpha").as_str(), text(&p, "off").as_str()), ("loaded", "not loaded (disabled)"));
    p.set_enabled("alpha", false);
    p.set_enabled("off", true);
    assert_eq!(text(&p, "alpha"), "loaded now; it does not load at the next start (disabled)");
    assert_eq!(text(&p, "off"), "not loaded now; it loads at the next start");
    p.set_enabled("alpha", true);
    p.set_safe_mode(true);
    assert_eq!(text(&p, "alpha"), "loaded now; it does not load at the next start (safe mode)");
    assert_eq!(text(&p, "off"), "not loaded (safe mode)");
    p.set_safe_mode(false);

    // another build of the same version, another version, a damaged one
    let new = plugin(&src, "alpha", "alpha");
    let toml = std::fs::read_to_string(new.join("plugin.toml")).unwrap();
    let mut put = |toml: &str| {
        std::fs::write(new.join("plugin.toml"), toml).unwrap();
        p.install(&new);
        p.refresh(Some(&set), &[]);
        (text(&p, "alpha"), p.note.clone())
    };
    assert_eq!(put(&toml).0, "loaded", "the same files");
    let (state, note) = put(&format!("{toml}# changed\n"));
    assert_eq!(state, "loaded; other files of this version are in its folder now and load at the next start");
    assert!(note.ends_with("Until then the loaded one stays in use."), "{note}");
    assert_eq!(put(&toml.replace("1.2", "1.3")).0, "loaded; 1.3 loads at the next start");
    std::fs::write(user.join("alpha/plugin.toml"), "id = \"alpha\"\n").unwrap();
    p.refresh(Some(&set), &[]);
    assert!(text(&p, "alpha").contains("does not load at the next start: abi is missing"), "{}", text(&p, "alpha"));

    // the user folder comes before the other folder
    p.install(&other.join("gamma"));
    p.refresh(Some(&set), &[]);
    let two: Vec<_> = p.list.iter().filter(|r| r.id == "gamma").map(|r| r.state_text(&p.state).0).collect();
    assert_eq!(two, [format!("loaded; the copy in {} loads at the next start", user.join("gamma").display()), "new: it loads at the next start".into()]);
    let _ = std::fs::remove_dir_all(root);
}

/// A folder that was copied by hand can come before the folder of install, in the same plugins folder.
#[test]
fn install_says_which_folder_wins() {
    let root = temp_dir("plugins-order");
    let (user, src) = (root.join("user"), root.join("src"));
    let hand = plugin(&user, "a_copy", "acme");
    let set = load(&[&user]);
    let mut p = PluginsPanel::with_dir(Some(user.clone()));
    p.refresh(Some(&set), &[]);
    p.install(&plugin(&src, "p", "acme"));
    let hand_text = hand.display().to_string();
    assert!(p.note.contains("But it does not load") && p.note.ends_with(&format!("Delete the folder {hand_text}.")), "{}", p.note);
    let state = |p: &mut PluginsPanel, dir: &Path| {
        p.refresh(Some(&set), &[]);
        p.list.iter().find(|r| r.dir == dir).unwrap().state_text(&p.state).0
    };
    let new = user.join("acme");
    assert_eq!(state(&mut p, &hand), "loaded");
    let text = state(&mut p, &new);
    assert!(text.starts_with("not used: the plugin id \"acme\" is also in") && text.contains(&hand_text), "{text}");
    // without the first one, the other is used
    p.remove(&hand);
    assert_eq!(state(&mut p, &new), "new: it loads at the next start");
    assert_eq!(state(&mut p, &hand), format!("loaded; the copy in {} loads at the next start", new.display()));
    // a refused double loads when the first one is gone
    plugin(&user, "a_copy", "acme");
    let set = load(&[&user]);
    std::fs::remove_dir_all(&hand).unwrap();
    p.refresh(Some(&set), &[]);
    assert_eq!(p.list.iter().find(|r| r.dir == new).unwrap().now, Now::Skipped);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_project_in_the_plugins_folder_is_not_deleted_by_the_window() {
    let user = temp_dir("plugins-project");
    let dir = plugin(&user, "acme", "acme");
    std::fs::write(dir.join("Cargo.toml"), "").unwrap();
    let mut p = PluginsPanel::with_dir(Some(user.clone()));
    p.refresh(None, &[]);
    p.remove(&dir);
    assert!(p.failed && p.note.contains("holds Cargo.toml") && dir.join("Cargo.toml").is_file(), "{}", p.note);
    let _ = std::fs::remove_dir_all(user);
}

/// The folders are read when the window opens, and not in each frame.
#[test]
fn the_window_reads_the_folders_when_it_opens_again() {
    use crate::panels::Panel;
    let user = temp_dir("plugins-reopen");
    let mut p = PluginsPanel::with_dir(Some(user.clone()));
    let st = Station::default();
    let frame = |p: &mut PluginsPanel, open: bool| {
        super::tests::with_cx(&[], &st, 100e6, |cx| p.tick(cx));
        if open {
            draw(p, &st);
        }
        p.list.len()
    };
    assert_eq!(frame(&mut p, true), 0);
    plugin(&user, "alpha", "alpha");
    State { disabled: vec!["alpha".into()], ..State::default() }.save(&user).unwrap();
    assert_eq!(frame(&mut p, true), 0, "not in each frame");
    frame(&mut p, false);
    assert_eq!(frame(&mut p, true), 1);
    assert!(p.state.is_disabled("alpha"));
    let _ = std::fs::remove_dir_all(user);
}

#[test]
fn a_plugin_with_problems_does_not_look_fine() {
    let root = temp_dir("plugins-problems");
    let d = plugin(&root, "warn", "warn");
    let toml = std::fs::read_to_string(d.join("plugin.toml")).unwrap();
    std::fs::write(d.join("plugin.toml"), format!("{toml}[[modes]]\nid = \"x\"\n")).unwrap();
    std::fs::create_dir_all(root.join("nothing")).unwrap();
    std::fs::write(root.join("nothing/plugin.toml"), "abi = 1\nid = \"nothing\"\n").unwrap();
    std::fs::create_dir_all(root.join("notes")).unwrap();
    plugin(&root, "fine", "fine");
    plugin(&root.join("zip"), "deep", "deep");
    let set = load(&[&root]);
    let mut p = PluginsPanel::with_dir(Some(root.clone()));
    p.refresh(Some(&set), &[]);
    assert_eq!(text(&p, "warn"), "loaded with problems");
    assert!(find(&p, "warn").problems[0].contains("\"modes\" is not known"));
    assert_eq!(text(&p, "nothing"), "loaded, but it adds nothing");
    let names: Vec<_> = p.list.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["zip", "nothing", "Plugin warn", "Plugin fine", "notes"], "problems first");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_damaged_state_file_is_explained_and_kept() {
    let user = temp_dir("plugins-damaged");
    plugin(&user, "alpha", "alpha");
    std::fs::write(State::path(&user), "disabled = [\"alpha\"").unwrap();
    let mut p = PluginsPanel::with_dir(Some(user.clone()));
    assert!(p.state.safe_mode && p.state.damaged.contains("state.toml cannot be read: line 1"), "{}", p.state.damaged);
    draw(&mut p, &Station::default());
    p.set_safe_mode(false);
    assert!(p.note.contains("so all plugins load at the next start") && p.note.contains("state.toml.corrupt"), "{}", p.note);
    assert_eq!(std::fs::read_to_string(user.join("state.toml.corrupt")).unwrap(), "disabled = [\"alpha\"");
    assert_eq!((p.state.clone(), State::load(&user)), (State::default(), State::default()));
    let _ = std::fs::remove_dir_all(user);
}

/// Android has no folder dialog: the window says where the plugins go.
#[test]
fn a_phone_without_a_folder_dialog_says_where_to_copy() {
    use egui_kittest::kittest::Queryable;
    let user = temp_dir("plugins-android");
    for copy_to in [None, Some(std::path::PathBuf::from("/files/plugins"))] {
        let android = copy_to.is_some();
        let mut p = PluginsPanel::with_dir(Some(user.clone()));
        p.copy_to = copy_to;
        let mut h = egui_kittest::Harness::new_ui(move |ui| {
            super::tests::with_cx(&[], &Station::default(), 100e6, |cx| crate::panels::Panel::ui(&mut p, ui, cx));
        });
        h.run();
        assert_eq!(h.query_by_label("Install from a folder…").is_none(), android);
        assert_eq!(h.query_by_label_contains("into /files/plugins.").is_some(), android);
        assert!(h.query_by_label("How to make a plugin").is_some());
    }
    let _ = std::fs::remove_dir_all(user);
}

/// Install knows what the next start will refuse: the note and the row say it at once.
#[test]
fn install_reports_the_problems_that_it_can_know() {
    let root = temp_dir("plugins-early");
    let (user, src) = (root.join("user"), root.join("src"));
    std::fs::create_dir_all(&src).unwrap();
    // the smallest module with the functions of a mode
    let wasm = wat::parse_str(
        r#"(module (memory (export "memory") 1)
        (func (export "rusty_air_sdr_abi") (result i32) (i32.const 1))
        (func (export "rusty_air_sdr_alloc") (param i32) (result i32) (i32.const 8))
        (func (export "rusty_air_sdr_mode_open") (param i32 f64) (result i32) (i32.const 0))
        (func (export "rusty_air_sdr_mode_process") (param i32 i32) unreachable))"#,
    )
    .unwrap();
    std::fs::write(src.join("p.wasm"), wasm).unwrap();
    // the stops are kept for the whole run: this id is only in this test
    let toml = "abi = 1\nid = \"acme_early\"\nwasm = \"p.wasm\"\n[[mode]]\nid = \"nfm\"\nlable = \"x\"\nsample_rate = 48000\n[[mode]]\nid = \"acme_ok\"\nsample_rate = 48000\n";
    std::fs::write(src.join("plugin.toml"), toml).unwrap();
    let mut p = PluginsPanel::with_dir(Some(user.clone()));
    p.install(&src);
    for part in ["It has problems: ", "The mode \"nfm\" is not used: the program has a mode with this id", "\"lable\" is not known"] {
        assert!(!p.failed && p.note.contains(part), "{}", p.note);
    }
    p.refresh(None, &[]);
    let r = find(&p, "acme_early");
    assert_eq!((r.now.clone(), r.problems.len()), (Now::New, 2), "{:?}", r.problems);
    assert!(r.detail.contains("Modes: nfm (not used), acme_ok"), "{}", r.detail);

    // after the start: the same, and the reason when a mode of it stops
    let set = load(&[&user]);
    let refused = [("nfm".to_owned(), "the program has a mode with this id".to_owned())];
    p.refresh(Some(&set), &refused);
    let r = find(&p, "acme_early");
    assert!(r.detail.contains("Modes: nfm (not used), acme_ok") && r.problems.len() == 2, "{r:?}");
    let before = p.stops;
    let mut rx = set.plugins[0].receiver(1).unwrap();
    rusty_air_sdr_core::Receiver::process(&mut rx, &[rusty_air_sdr_core::Complex32::default(); 64], &mut Default::default());
    assert_ne!(rusty_air_sdr_plugin::stop_count(), before, "the open window reads the list again");
    p.refresh(Some(&set), &refused);
    let r = find(&p, "acme_early");
    assert!(r.problems.iter().any(|t| t.starts_with("Its mode acme_ok stopped: ") && t.contains("unreachable")), "{:?}", r.problems);
    assert_eq!(text(&p, "acme_early"), "loaded with problems");
    let _ = std::fs::remove_dir_all(root);
}
