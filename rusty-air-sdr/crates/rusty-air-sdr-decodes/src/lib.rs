// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Live decode history for any client. Supply a mode label resolver at construction.
//! Search works in slices. An export can finish the rest in a single call.

pub mod text;

use rusty_air_sdr_core::{Decode, ModeId};
use std::collections::{HashMap, VecDeque};
use std::sync::OnceLock;

#[cfg(test)]
mod tests;

/// Rows the table keeps by default (Settings > Decoding sets it).
pub const MAX_ROWS: usize = 50_000;

/// The choices of the row limit. A row takes roughly 1 kB of memory.
pub const ROW_CHOICES: [usize; 4] = [5_000, 50_000, 200_000, 1_000_000];

/// One row of the table. `id` stays the same while the row lives, so the
/// selection survives rows dropping off the front.
#[derive(Debug, Clone)]
pub struct DecodeRow {
    pub id: u64,
    pub decode: Decode,
    pub mode_name: &'static str,
    /// The mode the receiver was in when the decode came: a decode of another mode belongs to it too (the second
    /// mode, Monitor all, a mode that runs several receivers).
    pub heard_in: ModeId,
    /// Lower-case text that the filter searches.
    search: OnceLock<Box<str>>,
}

#[derive(Debug)]
pub struct DecodeLog {
    rows: VecDeque<DecodeRow>,
    cap: usize,
    name: fn(ModeId) -> &'static str,
    last_mode: Option<(ModeId, &'static str)>,
    view: Matches,
    next_id: u64,
    /// Rows dropped because the log was full.
    pub dropped: u64,
    /// Rows per `heard_in`.
    counts: HashMap<&'static str, usize>,
}

impl DecodeLog {
    pub fn new(cap: usize, name: fn(ModeId) -> &'static str) -> Self {
        DecodeLog {
            rows: VecDeque::new(),
            name,
            last_mode: None,
            view: Matches::default(),
            cap: cap.max(1),
            next_id: 1,
            dropped: 0,
            counts: HashMap::new(),
        }
    }

    pub fn cap(&self) -> usize {
        self.cap
    }

    /// A new row limit; the oldest rows go when there are more.
    pub fn set_cap(&mut self, cap: usize) {
        self.cap = cap.max(1);
        if self.rows.len() > self.cap {
            let extra = self.rows.len() - self.cap;
            (0..extra).for_each(|_| self.pop());
        }
    }

    /// The oldest row goes.
    fn pop(&mut self) {
        if let Some(r) = self.rows.pop_front() {
            self.dropped += 1;
            if self.view.ids.front() == Some(&r.id) {
                self.view.ids.pop_front();
            }
            self.view.start = self.view.start.saturating_sub(1);
            self.view.end = self.view.end.saturating_sub(1);
            if let Some(n) = self.counts.get_mut(r.heard_in.0) {
                *n -= 1;
            }
        }
    }

    /// The rows that came while the receiver was in `mode`.
    pub fn count_in(&self, mode: ModeId) -> usize {
        self.counts.get(mode.0).copied().unwrap_or(0)
    }

    pub fn push(&mut self, decode: Decode) {
        let mode = decode.mode;
        self.push_in(decode, mode);
    }

    /// Add a decode that came while the receiver was in `heard_in`.
    pub fn push_in(&mut self, decode: Decode, heard_in: ModeId) {
        if self.rows.len() >= self.cap {
            self.pop();
        }
        *self.counts.entry(heard_in.0).or_default() += 1;
        // The mode registry is a linear lookup. Keep the last label for runs
        // of the same receiver, including the rows the client hasn't drawn yet.
        let mode_name = match self.last_mode {
            Some((mode, name)) if mode == decode.mode => name,
            _ => {
                let name = (self.name)(decode.mode);
                self.last_mode = Some((decode.mode, name));
                name
            }
        };
        let row = DecodeRow {
            id: self.next_id,
            mode_name,
            heard_in,
            search: OnceLock::new(),
            decode,
        };
        self.next_id += 1;
        self.rows.push_back(row);
    }

    pub fn extend(&mut self, decodes: impl IntoIterator<Item = Decode>) {
        for d in decodes {
            self.push(d);
        }
    }

    pub fn clear(&mut self) {
        self.view = Matches::default();
        self.rows.clear();
        self.counts.clear();
        self.dropped = 0;
    }

    pub fn clear_mode(&mut self, mode: ModeId) {
        self.view = Matches::default();
        self.rows.retain(|r| r.heard_in != mode);
        self.counts.remove(mode.0);
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    #[cfg(test)]
    pub fn row(&self, index: usize) -> Option<&DecodeRow> {
        self.rows.get(index)
    }

    pub fn find(&self, id: u64) -> Option<&DecodeRow> {
        // Constant-time access until a clear has left a gap.
        if let Ok(index) = usize::try_from(id.checked_sub(self.rows.front()?.id)?)
            && let Some(row) = self.rows.get(index).filter(|row| row.id == id)
        {
            return Some(row);
        }
        self.rows
            .get(self.rows.binary_search_by_key(&id, |r| r.id).ok()?)
    }

    /// Visit at most `budget` rows. Returns true while older rows remain.
    /// Finish with `usize::MAX` for a complete snapshot, e.g. before export.
    pub fn search(&mut self, filter: &str, mode: Option<ModeId>, budget: usize) -> bool {
        let v = &mut self.view;
        let len = self.rows.len();
        if v.mode != mode || v.filter != filter {
            filter.clone_into(&mut v.filter);
            v.mode = mode;
            v.tokens = filter.split_whitespace().map(str::to_lowercase).collect();
            v.ids.clear();
            v.start = len;
            v.end = len;
        }
        // The visited rows form a single interval. Incorporate live arrivals
        // first. After a long pause restart at the newest rows if the tail
        // alone would exceed the entire budget.
        let fresh = len - v.end;
        if fresh > budget {
            v.ids.clear();
            v.start = len;
            v.end = len;
        } else if fresh != 0 {
            for row in self.rows.range(v.end..) {
                if row.matches(mode, &v.tokens) {
                    v.ids.push_back(row.id);
                }
            }
            v.end = len;
        }
        if v.start != 0 {
            let left = if fresh > budget {
                budget
            } else {
                budget - fresh
            };
            let start = v.start.saturating_sub(left);
            for row in self.rows.range(start..v.start).rev() {
                if row.matches(mode, &v.tokens) {
                    v.ids.push_front(row.id);
                }
            }
            v.start = start;
        }
        v.start != 0
    }

    /// Matches so far in chronological order. Call `search` after adding rows.
    pub fn ids(&self) -> &VecDeque<u64> {
        &self.view.ids
    }
}

#[derive(Debug, Default)]
struct Matches {
    mode: Option<ModeId>,
    filter: String,
    tokens: Vec<String>,
    ids: VecDeque<u64>,
    start: usize,
    end: usize,
}

impl DecodeRow {
    fn matches(&self, mode: Option<ModeId>, tokens: &[String]) -> bool {
        if mode.is_some_and(|m| self.heard_in != m) {
            return false;
        }
        if tokens.is_empty() {
            return true;
        }
        let text = self.search.get_or_init(|| {
            let fields = self
                .decode
                .fields
                .iter()
                .map(|(k, v)| k.len() + v.len() + 2)
                .sum::<usize>();
            let mut text = String::with_capacity(
                self.mode_name.len() + 1 + self.decode.summary.len() + fields,
            );
            text.push_str(self.mode_name);
            text.push(' ');
            text.push_str(&self.decode.summary);
            for (key, value) in &self.decode.fields {
                text.push(' ');
                text.push_str(key);
                text.push('=');
                text.push_str(value);
            }
            if text.is_ascii() {
                text.make_ascii_lowercase();
            } else {
                text = text.to_lowercase();
            }
            text.into_boxed_str()
        });
        tokens.iter().all(|token| text.contains(token.as_str()))
    }
}
