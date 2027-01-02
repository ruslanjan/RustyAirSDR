// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What the Calls tab shows of its list: the filtered, sorted rows and their CSV.

use super::{Call, CallHistory, Sort};
use rusty_air_sdr_core::ModeId;
use std::collections::HashMap;
use std::sync::Arc;

/// One search term set. Every merge increments events, expiry changes
/// active, and annotation edits evict the entry before returning &mut.
/// No other fields used by search_text change between decodes.
#[derive(Default)]
pub(super) struct TextMatches {
    query: String,
    pub(super) rows: HashMap<u64, (u32, bool, bool)>,
}

/// One immutable result shared with both layouts. Query fields are public on
/// the history, so compare the complete query even when no event arrived.
pub(super) struct Selection {
    mode: Option<ModeId>,
    tetra_only: bool,
    active: bool,
    kept: bool,
    pub(super) sort: Sort,
    search: String,
    ids: Arc<[u64]>,
}

impl CallHistory {
    /// The call belongs to the list the tab shows.
    pub fn in_view(&self, c: &Call) -> bool {
        self.all_modes || self.mode.is_none_or(|m| c.heard_in == m)
    }

    /// How many calls the tab shows without a filter: the number in its name.
    pub fn count(&self) -> usize {
        self.calls.iter().filter(|c| self.in_view(c)).count()
    }

    /// Reuse the ordering across repaints. Ingestion, edits, clearing,
    /// expiry and a change in a relevant sort key invalidate this result.
    pub fn displayed_ids(&mut self, tetra_only: bool) -> Arc<[u64]> {
        let mode = self.mode.filter(|_| !self.all_modes);
        if let Some(view) = &self.view
            && view.mode == mode && view.tetra_only == tetra_only
            && view.active == self.only_active && view.kept == self.only_kept
            && view.sort == self.sort && view.search == self.search
        {
            return Arc::clone(&view.ids);
        }
        // Keep the text matches across arrivals even when the order changes.
        let mut text = std::mem::take(&mut self.text_matches);
        if text.query != self.search {
            text = TextMatches { query: self.search.clone(), ..Default::default() };
        }
        let ids: Arc<[u64]> = self.select(tetra_only, Some(&mut text)).into();
        self.text_matches = text;
        self.view = Some(Selection {
            mode, tetra_only, active: self.only_active, kept: self.only_kept,
            sort: self.sort, search: self.search.clone(), ids: Arc::clone(&ids),
        });
        ids
    }

    /// The ids of the calls to show, in the order of the list.
    pub fn visible_ids(&self, tetra_only: bool) -> Vec<u64> {
        self.select(tetra_only, None)
    }

    fn select(&self, tetra_only: bool, mut cache: Option<&mut TextMatches>) -> Vec<u64> {
        let tokens: Vec<String> = self.search.split_whitespace().map(str::to_lowercase).collect();
        // A mixed receiver bank can deliver other protocols while TETRA is tuned.
        let mut v: Vec<&Call> = self
            .calls
            .iter()
            .filter(|c| !tetra_only || c.mode == ModeId("tetra"))
            .filter(|c| self.in_view(c) && (!self.only_active || c.active) && (!self.only_kept || c.keep))
            .filter(|c| {
                if tokens.is_empty() {
                    return true;
                }
                let matches = || {
                    let t = c.search_text();
                    tokens.iter().all(|k| t.contains(k))
                };
                let Some(text) = cache.as_deref_mut() else { return matches() };
                if let Some(&(events, active, hit)) = text.rows.get(&c.id)
                    && events == c.events && active == c.active
                {
                    return hit;
                }
                let hit = matches();
                text.rows.insert(c.id, (c.events, c.active, hit));
                hit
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
