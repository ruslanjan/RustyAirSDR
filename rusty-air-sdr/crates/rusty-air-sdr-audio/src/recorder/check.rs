// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The checks of the file of a running audio recording (see [`crate::storage`]).

use super::*;

impl RecWriter {
    /// A recording whose file is gone ends and says so.
    pub(super) fn check_file(&mut self) {
        if self.file.is_some()
            && let Some(Err(e)) = self.watch.as_ref().map(storage::Watch::check)
        {
            self.error = format!("the recording ended: {e}");
            self.file = None;
        } else if storage::LATE_ERRORS {
            self.sync_file();
        }
    }

    /// Asks the storage for the errors of what was written so far; one ends the recording.
    pub(super) fn sync_file(&mut self) {
        if let Some(Err(e)) = self.file.as_mut().map(Sink::sync_file) {
            self.error = format!("the disk is full or cannot be written: {e}");
            self.file = None;
        }
    }
}
