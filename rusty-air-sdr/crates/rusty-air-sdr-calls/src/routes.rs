// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Choose the call that owns each recording stream. The recorder supplies
//! timing decisions and handles delivery. This pass borrows stream names
//! until there is an actual change to send to the audio worker.

/// The combined audio channel of the tuned receiver.
pub const MAIN: &str = "";
use crate::Call;
use std::collections::HashMap;
use std::time::SystemTime;

/// Keep the first tuned frequency for each main call. A background call
/// supplies its own carrier, even if start and end arrived in one frame.
pub fn changes(
    calls: &[Call],
    previous: &HashMap<String, u64>,
    frequencies: &mut HashMap<u64, f64>,
    tuned: f64,
    live: impl Fn(&Call) -> bool,
    in_tail: impl Fn(u64) -> bool,
) -> Option<HashMap<String, u64>> {
    let mut next: HashMap<&str, (u64, SystemTime)> = HashMap::new();
    for c in calls {
        if let Some(hz) = c.wide_freq_hz {
            if let Some(key) = c.wide_stream.as_deref()
                && !c.encrypted
                && !c.elsewhere()
                && (live(c) || in_tail(c.id))
            {
                frequencies.insert(c.id, hz);
                next.insert(key, (c.id, c.last));
            }
            continue;
        }
        if !live(c) {
            continue;
        }
        frequencies.entry(c.id).or_insert(tuned);
        // A TETRA setup or grant alone cannot own a slot.
        if c.mode.0 == "tetra" && !c.voice {
            continue;
        }
        // Latest live call wins for each slot and for the combined output.
        let slot = (!c.slot.is_empty()).then_some(c.slot.as_str());
        for key in std::iter::once(MAIN).chain(slot) {
            let owner = next.entry(key).or_insert((c.id, c.last));
            if c.last > owner.1 {
                *owner = (c.id, c.last);
            }
        }
    }
    if next.len() == previous.len()
        && next
            .iter()
            .all(|(&key, (id, _))| previous.get(key) == Some(id))
    {
        return None;
    }
    Some(
        next.into_iter()
            .map(|(k, (id, _))| (k.to_owned(), id))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CallHistory;
    use rusty_air_sdr_core::{Decode, ModeId};
    use std::time::Duration;

    #[test]
    fn main_and_slot_owners_change_only_when_their_calls_change() {
        let mut panel = CallHistory::default();
        for (id, slot) in [(1, 1), (2, 2), (3, 1)] {
            let mut d = Decode::new(ModeId("dmr"), "voice")
                .field("call_id", id)
                .field("talkgroup", id)
                .field("slot", slot)
                .field("voice", "on");
            d.time = SystemTime::UNIX_EPOCH + Duration::from_secs(id);
            panel.push(&[d]);
        }
        let calls: Vec<_> = panel.calls().cloned().collect();
        let mut freq = HashMap::new();
        let routes = changes(
            &calls,
            &HashMap::new(),
            &mut freq,
            410e6,
            |_| true,
            |_| false,
        )
        .unwrap();
        assert_eq!((routes[MAIN], routes["1"], routes["2"]), (3, 3, 2));
        assert!(changes(&calls, &routes, &mut freq, 411e6, |_| true, |_| false).is_none());
        assert_eq!(freq[&1], 410e6);
        let updated = changes(&calls, &routes, &mut freq, 411e6, |c| c.id != 3, |_| false).unwrap();
        assert_eq!((updated[MAIN], updated["1"], updated["2"]), (2, 1, 2));
        assert_eq!(
            changes(&[], &updated, &mut freq, 411e6, |_| true, |_| false),
            Some(HashMap::new())
        );
    }
}
