// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The plugin state that the user sets: safe mode (no plugin is loaded) and
//! the plugins that are disabled. It is the file `state.toml` in the user
//! plugin folder:
//!
//! ```toml
//! safe_mode = false
//! disabled = ["example_tone"]
//! ```
//!
//! The program reads it one time at the start, so a change has an effect
//! at the next start. Port of the safe mode and the enable / disable state
//! of the plugin manager of the C++ program (`core/src/plugin`).

use crate::manifest::is_id;
use rusty_air_sdr_core::files::{read_patiently, set_aside, write_atomic};
use serde::{Deserialize, Serialize};
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};

/// The name of the state file in the user plugin folder.
pub const STATE_FILE: &str = "state.toml";
/// The largest state file that is read.
const MAX_STATE: u64 = 64 << 10;
/// The most plugin ids in the list.
const MAX_DISABLED: usize = 1024;

/// What the user set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// No plugin is loaded.
    pub safe_mode: bool,
    /// The ids of the plugins that are not loaded.
    pub disabled: Vec<String>,
    /// Why the state file could not be read; empty when it could. `safe_mode` is then on.
    #[serde(skip)]
    pub damaged: String,
}

impl State {
    /// The state file of a plugin folder.
    pub fn path(dir: &Path) -> PathBuf {
        dir.join(STATE_FILE)
    }

    /// Reads the state of a plugin folder. A file that is not there gives
    /// the default state. A file that cannot be read gives safe mode,
    /// because the list of disabled plugins is then not known.
    pub fn load(dir: &Path) -> State {
        State::read(dir).unwrap_or_else(|e| {
            let damaged = format!("{} cannot be read: {e}", State::path(dir).display());
            log::warn!("{damaged}. No plugin is loaded");
            State { safe_mode: true, disabled: Vec::new(), damaged }
        })
    }

    /// The same, with an error for a file that is there but cannot be read
    /// or is damaged (`InvalidData`).
    pub fn read(dir: &Path) -> std::io::Result<State> {
        let damaged = |e: String| Error::new(ErrorKind::InvalidData, e);
        let path = State::path(dir);
        match std::fs::metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(State::default()),
            // before the open: that would wait for ever at a pipe
            Ok(m) if !m.is_file() => return Err(Error::other("it is not a file")),
            Ok(m) if m.len() > MAX_STATE => return Err(damaged(format!("it is larger than {} KiB", MAX_STATE >> 10))),
            _ => {}
        }
        let text = String::from_utf8(read_patiently(&path)?).map_err(|_| damaged("it is not UTF-8 text".into()))?;
        let mut s: State = toml::from_str(&text).map_err(|e| damaged(crate::manifest::toml_error(&text, &e)))?;
        s.disabled.retain(|id| is_id(id, 64));
        s.disabled.truncate(MAX_DISABLED);
        Ok(s)
    }

    /// Writes the state into a plugin folder (the folder is made). A damaged
    /// file is kept as `.corrupt`, whose path is returned: the user can still
    /// look into it. A file that cannot be read is not replaced.
    pub fn save(&self, dir: &Path) -> Result<Option<PathBuf>, String> {
        let text = toml::to_string(self).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = State::path(dir);
        let kept = match State::read(dir) {
            Err(e) if e.kind() == ErrorKind::InvalidData => {
                Some(set_aside(&path).ok_or_else(|| format!("{}: the damaged file could not be kept", path.display()))?)
            }
            Err(e) => return Err(format!("{}: {e}", path.display())),
            Ok(_) => None,
        };
        write_atomic(&path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(kept)
    }

    pub fn is_disabled(&self, id: &str) -> bool {
        self.disabled.iter().any(|d| d == id)
    }

    /// Puts a plugin id into the disabled list, or removes it.
    pub fn set_enabled(&mut self, id: &str, on: bool) {
        self.disabled.retain(|d| d != id);
        if !on && is_id(id, 64) {
            self.disabled.push(id.to_string());
            self.disabled.sort();
        }
    }
}
