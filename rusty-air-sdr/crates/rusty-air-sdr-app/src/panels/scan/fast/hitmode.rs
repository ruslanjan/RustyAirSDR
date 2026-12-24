// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! One mode per channel of the Sweep tab, for every action on it: Tune,
//! Save, the hunt list and the Log tab all ask [`decide`], so a row is never
//! tuned in one mode and saved in another.
//!
//! The order (OnAir's `modeFor` checks the memories first, then guesses):
//!
//! 1. a memory on that frequency (within 6.5 kHz): the user chose it;
//! 2. the identifier's mode, when "name new signals" named the signal and its
//!    decoder read frames or the identifier is sure;
//! 3. a guess from the Type column and the frequency.

use super::extras::Label;
use rusty_air_sdr_modes::registry;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

/// A memory this close to a channel gives it its mode (as OnAir), Hz.
pub(super) const MEMORY_REACH_HZ: f64 = 6500.0;
/// How often the memories file is looked at for a change.
const RELOAD_EVERY: Duration = Duration::from_secs(2);

/// Where the mode of a channel comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::panels::scan) enum Source {
    Memory,
    Identified,
    Guess,
}

/// The mode of a channel and why.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::panels::scan) struct HitMode {
    /// A registry id ("nfm", "digital_voice_auto").
    pub id: &'static str,
    pub source: Source,
    /// One line for the user: where the mode comes from.
    pub why: String,
}

/// The mode that the Type column and the frequency suggest (an id of the
/// registry). FM broadcast is only for its band; a digital channel gets the
/// automatic digital voice mode; the airband gets AM; all others get narrow
/// FM.
pub(super) fn guess(hz: f64, hint: &str) -> &'static str {
    let h = hint.to_ascii_lowercase();
    if (64e6..=108e6).contains(&hz) && !h.contains("nfm") {
        "fm"
    } else if h.starts_with("am") || (h.is_empty() && rusty_air_sdr_scan::fastscan::guess_mode(hz) == "am") {
        "am"
    } else if h.contains("digital") && !h.contains("wide") {
        "digital_voice_auto"
    } else {
        "nfm"
    }
}

/// The one mode of the channel at `hz`: the memory, the identifier, the guess.
/// `memories`: (Hz, mode id or name) of the user's memories.
pub(super) fn decide(hz: f64, hint: &str, label: Option<&Label>, memories: &[(f64, String)]) -> HitMode {
    let near = memories
        .iter()
        .filter(|(f, _)| (f - hz).abs() <= MEMORY_REACH_HZ)
        .min_by(|a, b| (a.0 - hz).abs().total_cmp(&(b.0 - hz).abs()))
        .and_then(|(f, m)| registry::lookup(m).map(|d| (*f, d)));
    if let Some((f, d)) = near {
        return HitMode { id: d.info.id.0, source: Source::Memory, why: format!("{}: your memory at {:.4} MHz", d.info.name, f / 1e6) };
    }
    if let Some(l) = label
        && let Some(m) = l.mode
        && (l.confirmed || l.likely)
        && let Some(d) = registry::get(m)
    {
        let how = if l.confirmed { "its decoder read frames" } else { "identified" };
        return HitMode { id: d.info.id.0, source: Source::Identified, why: format!("{}: {} ({how}, {:.0}%)", d.info.name, l.name, l.confidence * 100.0) };
    }
    let id = guess(hz, hint);
    let name = registry::lookup(id).map_or(id, |d| d.info.name);
    let from = if hint.is_empty() { "the frequency".to_owned() } else { format!("\"{hint}\" and the frequency") };
    HitMode { id, source: Source::Guess, why: format!("{name}: a guess from {from}") }
}

/// The user's memories (frequency, mode), read from the memories file of
/// the Memories panel and kept fresh: the file is looked at every
/// [`RELOAD_EVERY`], and memories stored in this run come in at once.
#[derive(Default)]
pub(super) struct Memories {
    path: Option<PathBuf>,
    stamp: Option<SystemTime>,
    checked: Option<Instant>,
    from_file: Vec<(f64, String)>,
    added: Vec<(f64, String)>,
    all: Vec<(f64, String)>,
}

impl Memories {
    /// Look at the file again when it is time; take the memories stored this frame.
    pub fn refresh(&mut self, new: &[crate::panels::NewMemory]) {
        let mut changed = false;
        for m in new.iter().filter(|m| !m.mode.is_empty() && !m.toggle) {
            self.added.push((m.freq_hz, m.mode.clone()));
            changed = true;
        }
        if self.checked.is_none_or(|t| t.elapsed() >= RELOAD_EVERY) {
            self.checked = Some(Instant::now());
            let path = self.path.get_or_insert_with(|| rusty_air_sdr_store::default_root().join("memories.json")).clone();
            let stamp = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            if stamp != self.stamp {
                // another program holds the file: keep the list, look again next time
                if let Ok(b) = rusty_air_sdr_store::memory::MemoryBank::peek(&path) {
                    self.stamp = stamp;
                    self.from_file = b.all().iter().filter(|m| !m.mode.is_empty()).map(|m| (m.freq_hz as f64, m.mode.clone())).collect();
                    // the file has what was stored before it was written
                    self.added.clear();
                    changed = true;
                }
            }
        }
        if changed {
            self.all = self.from_file.iter().chain(&self.added).cloned().collect();
        }
    }

    pub fn list(&self) -> &[(f64, String)] {
        &self.all
    }

    #[cfg(test)]
    pub fn with(list: Vec<(f64, String)>) -> Self {
        Memories { checked: Some(Instant::now()), all: list.clone(), from_file: list, ..Memories::default() }
    }
}
