// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What is wrong with a loaded plugin, and the text for `--list-plugins`.

use crate::manifest::{Manifest, ModeEntry};
use crate::set::{Kind, Plugin, PluginSet};

/// A plugin mode that the mode list refused: the mode id and the reason
/// (`rusty_air_sdr_modes::registry::refused_modes`).
pub type Refused = (String, String);

impl PluginSet {
    /// Why this mode of `p` is not in the mode list, or None.
    fn mode_lost<'a>(p: &'a Plugin, refused: &'a [Refused], id: &str) -> Option<&'a str> {
        p.no_slot.iter().chain(refused).find(|r| r.0 == id).map(|r| r.1.as_str())
    }

    /// True when the mode list has this mode of `p`.
    pub fn mode_used(p: &Plugin, refused: &[Refused], id: &str) -> bool {
        Self::mode_lost(p, refused, id).is_none()
    }

    /// The earlier plugin that has a mode with the name of `x`, or with its id as the name.
    fn same_name<'a>(&'a self, p: &Plugin, x: &ModeEntry, refused: &[Refused]) -> Option<(&'a str, &'a ModeEntry)> {
        let before = self.plugins.iter().take_while(|q| q.manifest.id != p.manifest.id);
        before.flat_map(|q| q.manifest.modes.iter().filter(|m| Self::mode_used(q, refused, &m.id)).map(|m| (q.manifest.id.as_str(), m)))
            .find(|(_, m)| names_clash(m, x))
    }

    /// The plugin that gives the codec `id`, when that is an earlier one than `p`.
    fn codec_lost(&self, p: &Plugin, id: &str) -> Option<&Plugin> {
        let first = self.plugins.iter().find(|x| x.manifest.codecs.iter().any(|c| c.id == id))?;
        (first.manifest.id != p.manifest.id).then_some(first)
    }

    /// What the user must know about a loaded plugin: the parts of it that are not used, and the warnings
    /// for its `plugin.toml`. Empty: nothing is wrong. `refused`: the modes that the mode list refused.
    pub fn problems(&self, p: &Plugin, refused: &[Refused]) -> Vec<String> {
        let m = &p.manifest;
        let mut v = Vec::new();
        if m.modes.is_empty() && m.codecs.is_empty() && m.signatures.is_empty() {
            v.push("plugin.toml has no [[mode]], no [[codec]] and no [[signature]].".into());
        }
        for x in &m.modes {
            let Some(why) = Self::mode_lost(p, refused, &x.id) else { continue };
            v.push(match self.same_name(p, x, refused) {
                Some((plugin, m)) => name_text(x, plugin, m),
                None => format!("The mode \"{}\" is not used: {why}.", x.id),
            });
        }
        for c in &m.codecs {
            if let Some(first) = self.codec_lost(p, &c.id) {
                v.push(format!("The codec \"{}\" is not used: the plugin {} has it too.", c.id, first.manifest.id));
            }
        }
        v.extend(crate::last_stop(&m.id).map(|s| format!("Its {s}. This was in this run of the program.")));
        v.extend(m.warnings.iter().map(|w| format!("plugin.toml: {w}")));
        v
    }

    /// True when the program uses no part of a loaded plugin.
    pub fn adds_nothing(&self, p: &Plugin, refused: &[Refused]) -> bool {
        let m = &p.manifest;
        m.signatures.is_empty()
            && m.modes.iter().all(|x| Self::mode_lost(p, refused, &x.id).is_some())
            && m.codecs.iter().all(|c| self.codec_lost(p, &c.id).is_some())
    }
}

/// The registry finds a mode by its id and by its name, in any letter case.
fn names_clash(first: &ModeEntry, x: &ModeEntry) -> bool {
    first.name.eq_ignore_ascii_case(&x.name) || first.name.eq_ignore_ascii_case(&x.id)
}

fn name_text(x: &ModeEntry, plugin: &str, first: &ModeEntry) -> String {
    let what = if first.name.eq_ignore_ascii_case(&x.name) { "name" } else { "id" };
    format!(
        "The mode \"{}\" is not used: the plugin {plugin} has a mode with the name \"{}\". Give it another {what} in plugin.toml.",
        x.id, first.name
    )
}

/// What will be wrong with a plugin that is not loaded yet, as far as its manifest `m` says it: the warnings for
/// `plugin.toml`, and the modes with an id or a name that is in use. `set`: the plugins of this run. `built_in`: why a
/// built-in mode is in the way of an id and a name (`rusty_air_sdr_modes::registry::built_in_clash`).
pub fn expected_problems(m: &Manifest, set: Option<&PluginSet>, built_in: impl Fn(&str, &str) -> Option<String>) -> Vec<String> {
    let mut v = Vec::new();
    let others = || set.iter().flat_map(|s| &s.plugins).filter(|p| p.manifest.id != m.id);
    for x in &m.modes {
        if let Some(why) = built_in(&x.id, &x.name) {
            v.push(format!("The mode \"{}\" is not used: {why}.", x.id));
            continue;
        }
        let mut modes = others().flat_map(|p| p.manifest.modes.iter().map(|y| (p.manifest.id.as_str(), y)));
        if let Some((plugin, _)) = modes.clone().find(|(_, y)| y.id == x.id) {
            v.push(format!(
                "The plugin {plugin} has the mode id \"{}\" too, so only one of the two plugins loads. Give the mode another id in plugin.toml.",
                x.id
            ));
        } else if let Some((plugin, y)) = modes.find(|(_, y)| names_clash(y, x)) {
            v.push(format!(
                "The plugin {plugin} has a mode with the name \"{}\" too, so only one of the two modes is used. Give the mode \"{}\" another name in plugin.toml.",
                y.name, x.id
            ));
        }
    }
    v.extend(m.warnings.iter().map(|w| format!("plugin.toml: {w}")));
    v
}

/// One line for `--list-codecs`: the codecs of the plugins.
pub fn codec_line(set: &PluginSet) -> String {
    let ids = set.codec_ids();
    let ids = if ids.is_empty() { "none".to_owned() } else { ids.join(", ") };
    format!("Codecs of plugins (see --list-plugins): {ids}\n")
}

/// Text for `--list-plugins`: the folders, the plugins and the folders that were refused. `refused`: the
/// modes that the mode list refused.
pub fn report(set: &PluginSet, refused: &[Refused]) -> String {
    let mut s = String::from("Plugin folders (first wins):\n");
    for d in &set.dirs {
        let there = if d.path.is_dir() { "" } else { " - not there" };
        s.push_str(&format!("  {} ({}){there}\n", d.path.display(), d.source));
    }
    if !set.state.damaged.is_empty() {
        s.push_str(&format!("Safe mode is on, because {}\n", set.state.damaged));
    }
    s.push_str(if set.plugins.is_empty() { "Plugins: none\n" } else { "Plugins:\n" });
    for p in &set.plugins {
        let m = &p.manifest;
        let runtime = p.code.as_ref().map_or("no code", |c| c.runtime().name());
        let nothing = if set.adds_nothing(p, refused) { " - loaded, but it adds nothing" } else { "" };
        s.push_str(&format!("  {} {} - {} ({}; {runtime}){nothing}\n", m.id, m.version, m.name, p.dir.display()));
        let mut list = |what: &str, ids: Vec<&str>| {
            if !ids.is_empty() {
                s.push_str(&format!("    {what}: {}\n", ids.join(", ")));
            }
        };
        list("modes", m.modes.iter().map(|x| x.id.as_str()).filter(|id| PluginSet::mode_used(p, refused, id)).collect());
        list("codecs", m.codecs.iter().map(|x| x.id.as_str()).collect());
        list("signatures", m.signatures.iter().map(|x| x.name.as_str()).collect());
        for w in set.problems(p, refused) {
            s.push_str(&format!("    warning: {w}\n"));
        }
    }
    for k in &set.skipped {
        s.push_str(&format!("  not loaded ({}): {} ({})\n", k.why, k.manifest.id, k.dir.display()));
    }
    for r in &set.rejected {
        let what = if r.kind == Kind::NoPlugin { "note" } else { "not used" };
        s.push_str(&format!("  {what}: {}: {}\n", r.dir.display(), r.why));
    }
    for n in &set.notes {
        s.push_str(&format!("  note: {n}\n"));
    }
    s
}
