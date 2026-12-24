// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! A Start that the engine did not answer yet (`leave.rs` counts it as work).

use rusty_air_sdr_engine::Snapshot;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The engine surely took a command after this time, unless something blocks
/// it (it shows itself stopped each 100 ms until it takes one).
const TAKEN: Duration = Duration::from_millis(500);

/// A Start that the engine did not answer yet. It counts as work: the user
/// can leave the app in the moment after Start, when no frame comes any more,
/// and Android lets the service start only near the time the app was seen.
#[derive(Debug, Clone)]
pub(in crate::app) struct Begun {
    at: Instant,
    /// The engine's picture at the first look after `TAKEN`: it can be of before the start.
    old: Option<Arc<Snapshot>>,
}

impl Begun {
    pub(in crate::app) fn now() -> Self {
        Begun { at: Instant::now(), old: None }
    }

    /// The engine opens the source or receives, or it could not start: it shows a new picture, but opens no radio.
    pub(in crate::app) fn answered(&mut self, s: &Arc<Snapshot>) -> bool {
        if s.running || s.starting {
            return true;
        }
        if self.at.elapsed() < TAKEN {
            return false;
        }
        !Arc::ptr_eq(self.old.get_or_insert_with(|| s.clone()), s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_is_work_until_the_engine_answers() {
        let shows = |running| Arc::new(Snapshot { running, ..Snapshot::default() });
        assert!(Begun::now().answered(&shows(true)));
        assert!(Begun::now().answered(&Arc::new(Snapshot { starting: true, ..Snapshot::default() })));
        let mut b = Begun::now();
        assert!(!b.answered(&shows(false)) && !b.answered(&shows(false)), "from before the start");
        // the engine is busy and shows nothing new
        b.at = Instant::now().checked_sub(Duration::from_secs(20)).unwrap();
        let last = shows(false);
        assert!(!b.answered(&last) && !b.answered(&last));
        assert!(b.answered(&shows(false)), "it did not start");
    }
}
