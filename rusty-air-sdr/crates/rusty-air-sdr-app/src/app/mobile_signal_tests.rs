// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;
use rusty_air_sdr_core::Decode;

#[test]
fn signal_only_call_explains_why_there_is_no_replay() {
    for size in [PHONE, vec2(1024., 700.), vec2(1400., 860.)] {
        let mut app = new_app();
        app.show_tab(Some("calls:tetra"));
        app.panels.retain(|p| p.id() != "audio_recorder");
        let d = || Decode::new(ModeId("tetra"), "wide").field("call_id", 7)
            .field("timeslot", 2).field("wide_freq_hz", 390701600);
        app.calls.push(&[
            d().field("event", "set-up").field("type", "grant").field("this_carrier", "yes"),
            d().field("event", "release").field("released", "yes"),
        ]);
        let mut h = harness(app, size);
        h.run_steps(5);
        h.get_by_label("Timeline").click();
        h.run_steps(4);
        h.get_by_label_contains("Timeline call").click();
        h.run_steps(4);
        h.get_by_label("Only call signalling was received. No voice frames were decoded for replay.");
        assert!(h.query_by_label("Play").is_none());
    }
}
