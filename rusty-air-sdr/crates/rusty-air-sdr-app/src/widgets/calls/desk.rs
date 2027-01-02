// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What the Calls tab and the call recorder (`panels/audio/call_rec.rs`) share: the calls of the list, the calls the
//! user asked to save, and what the recorder holds of each call (its sound, the file it was saved to).
//!
//! The app publishes its calls here every frame; the recorder reads them, keeps the sound of each call in memory
//! (several calls at once: each DMR time slot has its own sound) and saves a call when it ends, when "Record each
//! call" is on or the user pressed Record or Save on its row.

use super::Call;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

/// The calls that ended longer ago than this are not published: their sound is gone from memory by then, mostly.
pub const HOLD: Duration = Duration::from_secs(30 * 60);

/// Mono sound shared with the player only once the recorder has stopped appending.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Clip {
    pub rate: u32,
    pub pcm: Arc<Vec<i16>>,
}

/// What the recorder has of one call.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tape {
    pub(crate) clip: Option<Clip>,
    /// Seconds of sound held in memory.
    pub secs: f64,
    /// The saved file and the length of its sound after trimming, in seconds.
    pub saved: Option<(PathBuf, f64)>,
    /// Why it could not be saved.
    pub error: Option<String>,
}

#[derive(Debug, Default)]
pub struct Desk {
    /// The calls of the list that are on the air or ended in the last [`HOLD`] (the app writes them).
    pub calls: Vec<Call>,
    /// The calls the user wants saved (Record or Save on the row): when they end, or now when they did.
    pub save: HashSet<u64>,
    /// What the recorder holds of each call (the recorder writes it).
    pub tapes: HashMap<u64, Tape>,
    /// "Record each call": every call that is heard is saved when it ends.
    pub auto: bool,
    /// The recordings folder (the recorder writes it).
    pub dir: String,
    /// A recorder reads this desk: the Calls tab shows the buttons of the sound.
    pub attached: bool,
    /// The Calls tab turned "Record each call" on or off (the recorder takes it).
    pub want_auto: Option<bool>,
}

/// The desk, shared by the Calls tab and the recorder of one receiver (each receiver of the window has its own).
#[derive(Debug, Clone, Default)]
pub struct CallDesk(Arc<Mutex<Desk>>);

impl CallDesk {
    /// The same desk (a clone of it) (tests).
    #[cfg(test)]
    pub fn same(&self, other: &CallDesk) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn lock(&self) -> MutexGuard<'_, Desk> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The app's calls of now (see [`Desk::calls`]).
    pub fn publish<'a>(&self, calls: impl Iterator<Item = &'a Call>, now: SystemTime) {
        let mut d = self.lock();
        let Desk { calls: rows, tapes, .. } = &mut *d;
        let recent = calls.filter(|c| {
            c.active || now.duration_since(c.last).is_ok_and(|t| t <= HOLD) || c.last > now
                || tapes.get(&c.id).is_some_and(|t| t.secs > 0.0)
        });
        update_rows(rows, recent);
    }
}

/// Most frames keep the same IDs in the same positions. Reuse their strings
/// and event fields, checking the complete row for changes including UI edits.
fn update_rows<'a>(rows: &mut Vec<Call>, mut recent: impl Iterator<Item = &'a Call>) {
    let mut i = 0;
    while let Some(c) = recent.next() {
        match rows.get_mut(i) {
            None => rows.push(c.clone()),
            Some(old) if old.id == c.id => {
                if old != c {
                    old.clone_from(c);
                }
            }
            Some(_) => {
                // Clear, trim or expiry shifted the suffix. Both sets of IDs
                // increase, so move surviving rows in one forward pass.
                let mut prior = rows.split_off(i).into_iter().peekable();
                for current in std::iter::once(c).chain(recent) {
                    while prior.next_if(|old| old.id < current.id).is_some() {}
                    let row = prior.next_if(|old| old == current).unwrap_or_else(|| current.clone());
                    rows.push(row);
                }
                return;
            }
        }
        i += 1;
    }
    rows.truncate(i);
}

#[cfg(test)]
#[path = "desk_tests.rs"]
mod tests;

/// What the row of a call offers.
#[derive(Debug, Clone, PartialEq)]
pub enum RowAudio {
    /// No sound to save (encrypted, on another channel, no recorder).
    None,
    /// On the air: Record saves it when it ends.
    Record,
    /// On the air and saved when it ends (Record pressed, or Record each call).
    Recording,
    /// Ended, its sound is held: Save writes it now.
    Save(f64),
    /// Saved to this file.
    Saved(PathBuf),
    /// It could not be saved.
    Failed(String),
}

impl Desk {
    /// What the row of `c` offers.
    pub fn row(&self, c: &Call) -> RowAudio {
        if !self.attached || c.encrypted || c.elsewhere() || !c.has_audio_route() {
            return RowAudio::None;
        }
        let t = self.tapes.get(&c.id);
        if let Some((p, _)) = t.and_then(|t| t.saved.clone()) {
            return RowAudio::Saved(p);
        }
        let wanted = self.save.contains(&c.id) || self.auto;
        let secs = t.map_or(0.0, |t| t.secs);
        if c.active && c.end == super::End::Open {
            return if wanted { RowAudio::Recording } else { RowAudio::Record };
        }
        if let Some(e) = t.and_then(|t| t.error.clone()) {
            return RowAudio::Failed(e);
        }
        if wanted {
            // ended a moment ago: it is being written
            return if secs > 0.0 { RowAudio::Recording } else { RowAudio::None };
        }
        if secs > 0.0 { RowAudio::Save(secs) } else { RowAudio::None }
    }
}
