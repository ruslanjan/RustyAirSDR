// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The phone's Results tab shows only the tabs of the right panel that the mode fills (review finding 9).

use super::*;

#[test]
fn the_phone_shows_only_the_tabs_of_the_mode() {
    let mut app = new_app();
    app.s.mode = ModeId("fm");
    let mut h = harness(app, PHONE);
    h.run();
    h.get_by_label("Results").click();
    h.run();
    assert_eq!(h.state().0.mobile.tab, PhoneTab::Results);
    let settings = h.get_by_label("Settings").rect();
    assert!(settings.right() <= PHONE.x + 0.5, "{settings:?}");
    for t in ["Calls", "Images", "Tables", "Text"] {
        assert!(h.query_by_label(t).is_none(), "FM has no {t} tab on the phone");
    }
    // the tabs of FM fit in one row
    let reception = h.get_by_label("Reception").rect();
    assert!((reception.center().y - settings.center().y).abs() < 1.0, "{settings:?} {reception:?}");
    // a voice mode has its Calls tab, and it opens
    h.state_mut().0.s.mode = ModeId("dmr");
    h.run();
    h.get_by_label("Calls").click();
    h.run();
    assert_eq!(h.state().0.tab, Tab::Calls);
}
