// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tools > Plugins (port of the plugin manager window of the C++ program,
//! `app/panels/plugins_ui.cpp`, for the WebAssembly plugins of
//! `docs/PLUGINS.md`): the plugins of this run, install from a folder,
//! delete, enable and disable, and safe mode. The state is `state.toml` in
//! the user plugin folder (`rusty_air_sdr_plugin::State`). The program loads
//! plugins one time at the start, so a change has an effect at the next
//! start: each row says what is so now and what changes then. The plugin
//! store of the C++ program is not ported, because it uses the RustyAirSDR
//! server. This file has the list and the actions, `plugins_ui.rs` the window.

use crate::widgets::tone::Tone;
use rusty_air_sdr_plugin::manage::{Installed, install, is_user_plugin, load_order, misplaced, plugin_folders, remove, winner};
use rusty_air_sdr_modes::registry::built_in_clash;
use rusty_air_sdr_plugin::{Kind, Manifest, PluginSet, Refused, State, expected_problems, read_manifest};
use std::path::{Path, PathBuf};

/// What this run did with a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Now {
    /// `nothing`: the program uses no part of it.
    Loaded { nothing: bool },
    /// Not loaded: disabled, or safe mode.
    Skipped,
    /// Not used, with the reason.
    Rejected(String),
    /// Not used, but its files were changed after that.
    Repaired,
    /// It came after the start.
    New,
    /// A folder that is no plugin, with the reason.
    NoPlugin(String),
}

/// What the next start finds in place of a loaded plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Next {
    Same,
    /// Other files: their version.
    Version(String),
    /// Other files that are not a correct plugin: the reason.
    Broken(String),
    /// The folder was deleted.
    Gone,
    /// The same plugin in a folder that comes first.
    Other(PathBuf),
}

/// One line of the list.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Row {
    pub(super) dir: PathBuf,
    /// Empty when the manifest cannot be read.
    pub(super) id: String,
    /// The name, or the folder when the manifest cannot be read.
    pub(super) name: String,
    pub(super) version: String,
    /// Author, licence, description and what the plugin adds.
    pub(super) detail: String,
    pub(super) now: Now,
    pub(super) next: Next,
    /// The parts that are not used and the warnings for `plugin.toml`.
    pub(super) problems: Vec<String>,
    /// In the user plugin folder: it can be deleted here.
    pub(super) removable: bool,
}

/// `used`: the mode list has, or will have, the mode with this number.
fn detail(m: &Manifest, used: impl Fn(usize) -> bool) -> String {
    let mut lines = Vec::new();
    let by: Vec<&str> = [m.author.as_str(), m.license.as_str()].into_iter().filter(|s| !s.is_empty()).collect();
    if !by.is_empty() {
        lines.push(by.join(", "));
    }
    if !m.description.is_empty() {
        lines.push(m.description.clone());
    }
    let modes: Vec<String> =
        m.modes.iter().enumerate().map(|(i, x)| if used(i) { x.id.clone() } else { format!("{} (not used)", x.id) }).collect();
    if !modes.is_empty() {
        lines.push(format!("Modes: {}", modes.join(", ")));
    }
    let mut list = |what: &str, ids: Vec<&str>| {
        if !ids.is_empty() {
            lines.push(format!("{what}: {}", ids.join(", ")));
        }
    };
    list("Codecs", m.codecs.iter().map(|x| x.id.as_str()).collect());
    list("Signatures", m.signatures.iter().map(|x| x.name.as_str()).collect());
    lines.join("\n")
}

impl Row {
    fn new(dir: &Path, m: Option<&Manifest>, now: Now, user: Option<&Path>) -> Row {
        let folder = || dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Row {
            dir: dir.to_path_buf(),
            id: m.map_or(String::new(), |m| m.id.clone()),
            name: m.map_or_else(folder, |m| m.name.clone()),
            version: m.map_or(String::new(), |m| m.version.clone()),
            detail: m.map_or(String::new(), |m| detail(m, |i| built_in_clash(&m.modes[i].id, &m.modes[i].name).is_none())),
            now,
            next: Next::Same,
            problems: Vec::new(),
            removable: user.is_some_and(|u| is_user_plugin(dir, u)),
        }
    }

    pub(super) fn title(&self) -> String {
        format!("{} {}", self.name, self.version).trim().to_owned()
    }

    /// True when the user can choose if it loads at the next start.
    pub(super) fn can_load(&self) -> bool {
        !self.id.is_empty() && self.next != Next::Gone && !matches!(self.now, Now::Rejected(_) | Now::NoPlugin(_))
    }

    /// Problems first, folders that are no plugin last.
    fn rank(&self) -> u8 {
        match &self.now {
            Now::Rejected(_) => 0,
            Now::NoPlugin(_) => 3,
            _ if matches!(self.next, Next::Broken(_)) || !self.problems.is_empty() => 1,
            _ => 2,
        }
    }

    /// What is so now, and what changes at the next start with the state `s`.
    pub(super) fn state_text(&self, s: &State) -> (String, Tone) {
        let off = match (s.safe_mode, s.is_disabled(&self.id)) {
            (true, _) => Some("safe mode"),
            (_, true) => Some("disabled"),
            _ => None,
        };
        let start = "at the next start";
        match (&self.now, off) {
            (Now::Rejected(why), _) => (format!("not used: {why}"), Tone::Error),
            (Now::NoPlugin(why), _) => (format!("not a plugin: {why}"), Tone::Weak),
            (Now::Skipped | Now::New | Now::Repaired, Some(off)) => (format!("not loaded ({off})"), Tone::Weak),
            (Now::Skipped, None) => (format!("not loaded now; it loads {start}"), Tone::Attention),
            (Now::New, None) => (format!("new: it loads {start}"), Tone::Attention),
            (Now::Repaired, None) => (format!("not used now; its files changed, so it is tried again {start}"), Tone::Attention),
            (Now::Loaded { nothing }, off) => {
                let (now, tone) = match (nothing, self.problems.is_empty()) {
                    (true, _) => ("loaded, but it adds nothing", Tone::Attention),
                    (_, false) => ("loaded with problems", Tone::Attention),
                    _ => ("loaded", Tone::Good),
                };
                match (&self.next, off) {
                    (Next::Gone, _) => (format!("{now} until the program stops; its folder is deleted"), Tone::Attention),
                    (_, Some(off)) => (format!("{now} now; it does not load {start} ({off})"), Tone::Attention),
                    (Next::Same, None) => (now.to_owned(), tone),
                    (Next::Version(v), None) if *v == self.version => {
                        (format!("{now}; other files of this version are in its folder now and load {start}"), Tone::Attention)
                    }
                    (Next::Version(v), None) => {
                        let v = if v.is_empty() { "a version without a number" } else { v };
                        (format!("{now}; {v} loads {start}"), Tone::Attention)
                    }
                    (Next::Broken(why), None) => (format!("{now}; its files changed and it does not load {start}: {why}"), Tone::Error),
                    (Next::Other(dir), None) => (format!("{now}; the copy in {} loads {start}", dir.display()), Tone::Attention),
                }
            }
        }
    }
}

/// The plugins folders in the order in which the program searches them: the user folder is first.
fn search_dirs(set: Option<&PluginSet>, user: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = user.map(Path::to_path_buf).into_iter().collect();
    for d in set.iter().flat_map(|s| &s.dirs) {
        if !dirs.contains(&d.path) {
            dirs.push(d.path.clone());
        }
    }
    dirs
}

/// Two folders have the same plugin id: what the next start does with this row, when the order of the search says so.
fn settle(r: &mut Row, order: &[(String, PathBuf)], set: Option<&PluginSet>) {
    if r.id.is_empty() || order.iter().filter(|o| o.0 == r.id && o.1 != r.dir).count() == 0 {
        // it was refused because of another folder that is not there any more
        let other = |s: &PluginSet| s.plugins.iter().any(|p| p.manifest.id == r.id && p.dir != r.dir);
        if matches!(r.now, Now::Rejected(_)) && set.is_some_and(other) && rusty_air_sdr_plugin::Plugin::load(&r.dir).is_ok() {
            r.now = Now::Skipped;
        }
        return;
    }
    let Some(first) = winner(order, &r.id) else { return };
    match &r.now {
        _ if first == r.dir => {}
        Now::Loaded { .. } => r.next = Next::Other(first.to_path_buf()),
        Now::Skipped | Now::New | Now::Repaired => {
            let why = format!("the plugin id \"{}\" is also in {}, which comes first. Delete one of the two folders", r.id, first.display());
            r.now = Now::Rejected(why);
        }
        Now::Rejected(_) | Now::NoPlugin(_) => {}
    }
}

/// The list: what this run did with each folder and what is on the disk now, the problems first.
pub(super) fn rows(set: Option<&PluginSet>, refused: &[Refused], user: Option<&Path>) -> Vec<Row> {
    let mut v = Vec::new();
    let dirs = search_dirs(set, user);
    if let Some(set) = set {
        for p in &set.plugins {
            let mut r = Row::new(&p.dir, Some(&p.manifest), Now::Loaded { nothing: set.adds_nothing(p, refused) }, user);
            r.problems = set.problems(p, refused);
            r.detail = detail(&p.manifest, |i| PluginSet::mode_used(p, refused, &p.manifest.modes[i].id));
            if !p.dir.join("plugin.toml").is_file() {
                r.next = Next::Gone;
            } else if p.changed() {
                r.next = match read_manifest(&p.dir) {
                    Ok(m) => {
                        let new = expected_problems(&m, Some(set), built_in_clash).into_iter().filter(|w| !r.problems.contains(w));
                        let new: Vec<_> = new.map(|w| format!("The files for the next start: {w}")).collect();
                        r.problems.extend(new);
                        Next::Version(m.version)
                    }
                    Err(why) => Next::Broken(why),
                };
            }
            v.push(r);
        }
        let there = |dir: &Path| dir.join("plugin.toml").is_file();
        for k in set.skipped.iter().filter(|k| there(&k.dir)) {
            // its files can be others now
            v.push(match read_manifest(&k.dir) {
                Ok(m) => Row { problems: expected_problems(&m, Some(set), built_in_clash), ..Row::new(&k.dir, Some(&m), Now::Skipped, user) },
                Err(why) => Row::new(&k.dir, None, Now::Rejected(why), user),
            });
        }
        for r in set.rejected.iter().filter(|r| r.kind == Kind::Plugin && there(&r.dir)) {
            let m = read_manifest(&r.dir);
            let now = match (&m, r.changed()) {
                (_, false) => Now::Rejected(r.why.clone()),
                (Ok(_), true) => Now::Repaired,
                (Err(why), true) => Now::Rejected(why.clone()),
            };
            v.push(Row::new(&r.dir, m.ok().as_ref(), now, user));
        }
    }
    for d in &dirs {
        for dir in plugin_folders(d) {
            if v.iter().any(|r| r.dir == dir) {
                continue;
            }
            v.push(match read_manifest(&dir) {
                Ok(m) => Row { problems: expected_problems(&m, set, built_in_clash), ..Row::new(&dir, Some(&m), Now::New, user) },
                Err(why) => Row::new(&dir, None, Now::Rejected(why), user),
            });
        }
        for r in misplaced(d) {
            let now = if r.kind == Kind::NoPlugin { Now::NoPlugin(r.why) } else { Now::Rejected(r.why) };
            v.push(Row::new(&r.dir, None, now, user));
        }
    }
    let order = load_order(&dirs);
    v.iter_mut().for_each(|r| settle(r, &order, set));
    v.sort_by_key(Row::rank);
    v
}

pub(crate) struct PluginsPanel {
    /// The user plugin folder; None when the machine has none.
    pub(super) user: Option<PathBuf>,
    /// All plugins folders, in the order of the search.
    dirs: Vec<PathBuf>,
    pub(super) state: State,
    pub(super) list: Vec<Row>,
    /// Notes of the start that belong to no plugin.
    pub(super) notes: Vec<String>,
    /// Read the folders again before the next frame.
    pub(super) stale: bool,
    /// `rusty_air_sdr_plugin::stop_count` when the list was made: a plugin that stops later makes it old.
    pub(super) stops: u64,
    /// The window was drawn after the last `tick`; without that it was closed.
    pub(super) shown: bool,
    /// The result of the last action.
    pub(super) note: String,
    pub(super) failed: bool,
    /// The folder that waits for the second click on Delete.
    pub(super) confirm: Option<PathBuf>,
    /// Android: the folder that the user copies plugins into with a computer (the user folder cannot be opened).
    pub(super) copy_to: Option<PathBuf>,
}

impl PluginsPanel {
    pub(crate) fn new() -> Self {
        let mut p = PluginsPanel::with_dir(rusty_air_sdr_plugin::user_plugin_dir());
        if cfg!(target_os = "android") {
            p.copy_to = std::env::var_os("RUSTYAIRSDR_PLUGIN_DIR").map(PathBuf::from).or_else(|| p.user.clone());
        }
        p
    }

    pub(super) fn with_dir(user: Option<PathBuf>) -> Self {
        let state = user.as_deref().map(State::load).unwrap_or_default();
        PluginsPanel {
            dirs: search_dirs(None, user.as_deref()),
            user,
            state,
            list: Vec::new(),
            notes: Vec::new(),
            stale: true,
            stops: 0,
            shown: false,
            note: String::new(),
            failed: false,
            confirm: None,
            copy_to: None,
        }
    }

    pub(super) fn refresh(&mut self, set: Option<&PluginSet>, refused: &[Refused]) {
        self.stops = rusty_air_sdr_plugin::stop_count();
        self.dirs = search_dirs(set, self.user.as_deref());
        self.list = rows(set, refused, self.user.as_deref());
        self.notes = set.map(|s| s.notes.clone()).unwrap_or_default();
        self.stale = false;
    }

    fn say(&mut self, r: Result<String, String>) {
        self.failed = r.is_err();
        self.note = r.unwrap_or_else(|e| e);
    }

    /// Before a change: a state file that could not be read may be free now, and then its list of disabled plugins is
    /// the right one.
    fn read_again(&mut self) {
        if !self.state.damaged.is_empty()
            && let Some(Ok(s)) = self.user.as_deref().map(State::read)
        {
            self.state = s;
        }
    }

    fn save_state(&mut self, done: String) {
        let Some(dir) = self.user.clone() else { return };
        let r = match self.state.save(&dir) {
            Ok(kept) => {
                self.state.damaged.clear();
                let kept = kept.map_or(String::new(), |k| format!(" The file that could not be read is kept as {}.", k.display()));
                Ok(format!("{done}{kept}"))
            }
            Err(e) => {
                // the row and the switch show what the file says, not what was wanted
                self.state = State::load(&dir);
                Err(format!("Could not save the plugin state: {e}"))
            }
        };
        self.say(r);
    }

    pub(super) fn set_safe_mode(&mut self, on: bool) {
        self.read_again();
        self.state.safe_mode = on;
        self.save_state(if on {
            "Safe mode is on: no plugin loads at the next start of the program.".into()
        } else if self.state.damaged.is_empty() {
            "Safe mode is off: the plugins with a tick load at the next start of the program.".into()
        } else {
            "Safe mode is off. The list of disabled plugins was lost, so all plugins load at the next start of the program. \
             Disable those that you do not want."
                .into()
        });
    }

    pub(super) fn set_enabled(&mut self, id: &str, on: bool) {
        self.read_again();
        self.state.set_enabled(id, on);
        self.save_state(match (on, self.state.safe_mode) {
            (true, false) => format!("Enabled {id}, from the next start of the program."),
            (true, true) => format!("Enabled {id}. It does not load while Safe mode is on."),
            (false, _) => format!("Disabled {id}, from the next start of the program."),
        });
    }

    /// What install did, and what the next start does with it.
    fn installed_text(&self, i: &Installed, target: &Path) -> String {
        let from = i.wasm.as_ref().map_or(String::new(), |w| format!(" with the file {}", w.display()));
        let mut text = format!("Installed the plugin {}{from}.", i.id);
        if i.source_newer {
            text += " The source is newer than this build: run cargo build again, then install it again.";
        }
        let order = load_order(&self.dirs);
        if let Some(first) = winner(&order, &i.id).filter(|f| *f != target) {
            let first = first.display();
            return format!("{text} But it does not load, because the folder {first} has the same plugin id and comes first. Delete the folder {first}.");
        }
        let loaded = self.list.iter().any(|r| r.id == i.id && matches!(r.now, Now::Loaded { .. }));
        let problems = read_manifest(target).map(|m| expected_problems(&m, rusty_air_sdr_plugin::installed().as_deref(), built_in_clash)).unwrap_or_default();
        let problems = if problems.is_empty() { String::new() } else { format!(" It has problems: {}", problems.join(" ")) };
        text + " It loads at the next start of the program"
            + if self.state.safe_mode || self.state.is_disabled(&i.id) {
                ", when it is enabled and Safe mode is off."
            } else if loaded {
                ". Until then the loaded one stays in use."
            } else {
                "."
            }
            + &problems
    }

    pub(super) fn install(&mut self, src: &Path) {
        let Some(dir) = &self.user else { return };
        let r = match install(src, dir) {
            Ok(i) => Ok(self.installed_text(&i, &dir.join(&i.id))),
            Err(e) => Err(format!("Could not install the plugin: {e}")),
        };
        self.say(r);
        self.stale = true;
    }

    pub(super) fn remove(&mut self, dir: &Path) {
        let Some(user) = &self.user else { return };
        let row = self.list.iter().find(|r| r.dir == dir);
        let name = row.map_or_else(|| dir.display().to_string(), |r| r.name.clone());
        let loaded = row.is_some_and(|r| matches!(r.now, Now::Loaded { .. }));
        let r = match remove(dir, user) {
            Ok(()) => Ok(format!("Deleted {name}.{}", if loaded { " It stays in use until the program stops." } else { "" })),
            Err(e) => Err(format!("Could not delete {name}: {e}")),
        };
        self.say(r);
        self.confirm = None;
        self.stale = true;
    }
}
