// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What the Calls tab shows of its list: the filtered, sorted rows and their CSV.

use super::{Call, CallsPanel, Sort};
use rusty_air_sdr_core::ModeId;

impl CallsPanel {
    /// The call belongs to the list the tab shows.
    pub(super) fn in_view(&self, c: &Call) -> bool {
        self.all_modes || self.mode.is_none_or(|m| c.heard_in == m)
    }

    /// The list is that of `mode` from now on. A call of another mode does not stay open beside it.
    pub fn show_mode(&mut self, mode: ModeId) {
        if self.mode != Some(mode) {
            self.mode = Some(mode);
            if !self.all_modes {
                (self.selected, self.phone_details) = (None, false);
            }
        }
    }

    /// How many calls the tab shows without a filter: the number in its name.
    pub fn count(&self) -> usize {
        self.calls.iter().filter(|c| self.in_view(c)).count()
    }

    /// The ids of the calls to show, in the order of the list.
    pub fn visible(&self) -> Vec<u64> {
        let tokens: Vec<String> = self.search.split_whitespace().map(str::to_lowercase).collect();
        // A mixed receiver bank can deliver other protocols while TETRA is tuned.
        let tetra_only = self.show_timeline();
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

    /// The shown calls as CSV.
    pub fn csv(&self) -> String {
        fn cell(t: &str) -> String {
            if t.contains([',', '"', '\n', '\r']) { format!("\"{}\"", t.replace('"', "\"\"")) } else { t.to_owned() }
        }
        let mut out = String::from("start_utc,mode,name,from,to,length_s,events,state,errors_pct,keep,note,tags\n");
        for c in self.visible().into_iter().filter_map(|id| self.find(id)) {
            let row = [
                crate::format::iso_utc(c.start),
                c.mode.0.to_owned(),
                c.name(),
                c.from.clone(),
                c.to.clone(),
                c.length_s().map_or(String::new(), |s| format!("{s:.2}")),
                c.events.to_string(),
                c.state().to_owned(),
                c.errors_pct.map_or(String::new(), |e| format!("{e:.1}")),
                c.keep.to_string(),
                c.note.clone(),
                c.tags.clone(),
            ];
            out.push_str(&row.iter().map(|v| cell(v)).collect::<Vec<_>>().join(","));
            out.push('\n');
        }
        out
    }
}
