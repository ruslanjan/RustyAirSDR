// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the switches above the spectrum on the phone: Identify all,
//! Whole span and Follow calls.

use super::*;

/// Identify all (each carrier in the mode found) and Whole span (each carrier in this mode) are one or the other: the
/// phone's header switch stops Identify all, and "Identify all signals" turns Whole span off (it would skip the
/// identification). A Follow calls switch left on in P25 does nothing in broadcast FM, where it is hidden.
#[test]
fn identify_all_and_whole_span_are_one_or_the_other_on_the_phone() {
    let mut app = new_app();
    app.s.mode = ModeId("dmr");
    // as "Identify all signals" of the spectrum's menu
    app.start_identify_all();
    let mut h = harness(app, PHONE);
    h.run();
    h.run();
    assert!(h.query_by_label("Monitoring all: stop").is_some());
    let r = h.get_by_label("Whole span").rect();
    assert!(r.right() <= PHONE.x + 0.5 && r.height() >= 34.0, "finger sized: {r:?}");
    h.get_by_label("Whole span").click();
    h.run();
    assert!(h.state().0.s.whole_span);
    assert!(!h.state().0.search_on && h.query_by_label("Monitoring all: stop").is_none(), "Identify all stopped");

    let mut app = new_app();
    app.s.mode = ModeId("dmr");
    app.s.whole_span = true;
    app.s.follow_calls = true;
    app.start_identify_all();
    assert!(!app.s.whole_span && !app.s.follow_calls && app.identify_all == Some(true));
    // P25 follows its control channel's grants, which Identify all does not stop
    app.s.mode = ModeId("p25");
    app.s.follow_calls = true;
    app.start_identify_all();
    assert!(app.s.follow_calls && app.follow_calls_here());
    app.s.mode = ModeId("fm");
    assert!(app.s.follow_calls && !app.follow_calls_here(), "the stored switch is not applied where it is hidden");
}
