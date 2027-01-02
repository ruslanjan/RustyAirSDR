// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What the Calls tab shows of its list: the filtered, sorted rows and their CSV.

use super::{Call, CallHistory, Sort};
use rusty_air_sdr_core::ModeId;

impl CallHistory {
    /// The call belongs to the list the tab shows.
    pub fn in_view(&self, c: &Call) -> bool {
        self.all_modes || self.mode.is_none_or(|m| c.heard_in == m)
    }

    /// How many calls the tab shows without a filter: the number in its name.
    pub fn count(&self) -> usize {
        self.calls.iter().filter(|c| self.in_view(c)).count()
    }

    /// The ids of the calls to show, in the order of the list.
    pub fn visible_ids(&self, tetra_only: bool) -> Vec<u64> {
        let tokens: Vec<String> = self.search.split_whitespace().map(str::to_lowercase).collect();
        // A mixed receiver bank can deliver other protocols while TETRA is tuned.
        let mut v: Vec<&Call> = self
            .calls
            .iter()
            .filter(|c| !tetra_only || c.mode == ModeId("tetra"))
            .filter(|c| self.in_view(c) && (!self.only_active || c.active) && (!self.only_kept || c.keep))
            .filter(|c| {
                tokens.is_empty() || {
                    let t = c.search_text();
                    tokens.iter().all(|k| t.contains(k))
                }
            })
            .collect();
        match self.sort {
            Sort::Newest => v.sort_by_key(|c| std::cmp::Reverse(c.start)),
            Sort::ActiveNewest => v.sort_by(|a, b| b.active.cmp(&a.active).then(b.start.cmp(&a.start))),
            Sort::Longest => v.sort_by(|a, b| b.length_s().unwrap_or(-1.0).total_cmp(&a.length_s().unwrap_or(-1.0))),
        }
        v.into_iter().map(|c| c.id).collect()
    }

}
