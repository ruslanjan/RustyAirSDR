// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Presentation, interaction and playback for one receiver's call history.
//! All call merging, query, tuning and expiry decisions live in rusty-air-sdr-calls.

mod activity;
mod phone;
mod replay;
mod timeline;
mod ui;

#[cfg(test)]
mod take_tests;
#[cfg(test)]
mod tests;

pub use rusty_air_sdr_calls::{Call, Listen, ListenCaps, Sort, desk};
use rusty_air_sdr_calls::{CallHistory, known};
use rusty_air_sdr_core::ModeId;

#[cfg(test)]
use rusty_air_sdr_core::Decode;
#[cfg(test)]
use rusty_air_sdr_calls::{End, LISTEN_LINGER, MAX_CALLS, VOICE_MAX};
#[cfg(test)]
use std::time::Duration;

/// Only presentation state belongs in this adapter.
#[derive(Default)]
pub struct CallsPanel {
    history: CallHistory,
    pub selected: Option<u64>,
    pub phone_details: bool,
    pub phone_tools: bool,
    timeline: bool,
    timeline_page: usize,
    pub message: Option<(String, bool)>,
    export_job: super::csv_job::CsvJob,
    pub(crate) replay: replay::Replay,
}

impl std::ops::Deref for CallsPanel {
    type Target = CallHistory;
    fn deref(&self) -> &Self::Target { &self.history }
}
impl std::ops::DerefMut for CallsPanel {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.history }
}

impl CallsPanel {
    pub fn with_desk(desk: desk::CallDesk) -> Self {
        Self { history: CallHistory::with_desk(desk), ..Default::default() }
    }

    pub fn clear(&mut self) {
        let tetra_only = self.show_timeline();
        self.history.clear_matching(tetra_only);
        self.selected = None;
    }

    pub fn show_mode(&mut self, mode: ModeId) {
        if self.mode != Some(mode) {
            self.mode = Some(mode);
            if !self.all_modes {
                (self.selected, self.phone_details) = (None, false);
            }
        }
    }

    pub fn visible(&self) -> Vec<u64> {
        self.history.visible_ids(self.show_timeline())
    }

    fn report_rows(&self) -> Vec<rusty_air_sdr_reports::CallRow> {
        self.visible().into_iter().filter_map(|id| self.find(id)).map(|c| [
            crate::format::iso_utc(c.start), c.mode.0.to_owned(), c.name(), c.from.clone(), c.to.clone(),
            c.length_s().map_or(String::new(), |s| format!("{s:.2}")), c.events.to_string(), c.state().to_owned(),
            c.errors_pct.map_or(String::new(), |e| format!("{e:.1}")), c.keep.to_string(), c.note.clone(), c.tags.clone(),
        ]).collect()
    }

    #[cfg(test)]
    pub(crate) fn csv(&self) -> String { rusty_air_sdr_reports::calls_csv(&self.report_rows()) }
}
