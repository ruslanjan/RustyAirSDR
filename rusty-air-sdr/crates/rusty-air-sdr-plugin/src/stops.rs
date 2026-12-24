// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Which plugins stopped in this run of the program, and why. A receiver that stopped shows the reason only while it is
//! on the screen; the Plugins window and the exit code of the CLI need it later too.

use std::collections::BTreeMap;
use std::sync::Mutex;

/// The last stop of each plugin id, and the count of all stops.
static LAST: Mutex<(BTreeMap<String, String>, u64)> = Mutex::new((BTreeMap::new(), 0));

/// The part `what` ("mode acme_x") of the plugin `id` stopped.
pub(crate) fn record(id: &str, what: &str, why: &str) {
    let mut t = LAST.lock().unwrap_or_else(|e| e.into_inner());
    t.0.insert(id.to_owned(), format!("{what} stopped: {}", crate::output::one_line(why)));
    t.1 += 1;
}

/// The last failure of the plugin `id` in this run: "mode acme_x stopped: it panicked at ...".
pub fn last_stop(id: &str) -> Option<String> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).0.get(id).cloned()
}

/// How many times a plugin stopped in this run: a list that shows [`last_stop`] is old when this number changes.
pub fn stop_count() -> u64 {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).1
}
