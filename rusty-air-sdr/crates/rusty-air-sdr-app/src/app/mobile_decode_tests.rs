// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;
use crate::widgets::{decodes::DecodePanel, empty::Empty};
use rusty_air_sdr_core::Decode;

#[test]
fn phone_search_repaints_until_an_older_match_is_visible() {
    let mut panel = DecodePanel::default();
    panel.log.push(Decode::new(ModeId("ais"), "Beacon"));
    panel.log.extend((0..5000).map(|_| Decode::new(ModeId("ais"), "Ship")));
    panel.filter = "beacon".into();
    let mut h = Harness::builder().with_size(PHONE).build_ui_state(
        |ui, p: &mut DecodePanel| {
            crate::widgets::phone_bar::touch_sized(ui);
            p.ui(ui, &Empty::test());
        },
        panel,
    );
    h.run();
    assert_eq!(h.state().log.ids(), &[1]);
    assert!(h.query_by_label_contains("Searching older").is_none());
    assert!(h.query_by_label_contains("No row matches").is_none());
}
