// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;

fn ended(group: u64) -> Decode {
    Decode::new(ModeId("p25"), "end")
        .field("talkgroup", group)
        .field("duration_s", "1")
}

#[test]
fn row_lookup_survives_clear_and_new_calls_after_gaps() {
    let mut panel = CallHistory::default();
    assert!(panel.find(1).is_none());
    panel.push(&[ended(90), ended(20), ended(70), ended(40)]);
    panel.find_mut(2).unwrap().keep = true;
    panel.find_mut(4).unwrap().keep = true;
    panel.clear_matching(false);
    panel.push(&[ended(5)]);

    for id in [0, 1, 3, 6, u64::MAX] {
        assert!(panel.find(id).is_none());
        assert!(panel.find_mut(id).is_none());
    }
    panel.find_mut(4).unwrap().note = "kept".into();
    assert_eq!(panel.find(2).unwrap().to, "20");
    assert_eq!(panel.find(4).unwrap().note, "kept");
    assert_eq!(panel.find(5).unwrap().to, "5");
}

#[test]
fn row_lookup_survives_eviction_behind_a_kept_call() {
    let mut panel = CallHistory::default();
    panel.push(&[ended(1)]);
    panel.find_mut(1).unwrap().keep = true;
    let last = MAX_CALLS as u64 + 2;
    for id in 2..=last {
        panel.push(&[ended(id)]);
    }
    assert_eq!(panel.len(), MAX_CALLS);
    assert!(panel.find(1).unwrap().keep);
    assert!(panel.find(2).is_none());
    assert!(panel.find_mut(3).is_none());
    for id in 4..=last {
        assert_eq!(panel.find(id).unwrap().id, id);
    }
}
