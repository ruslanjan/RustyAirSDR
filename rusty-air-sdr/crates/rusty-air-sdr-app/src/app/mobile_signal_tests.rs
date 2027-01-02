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

#[test]
fn radio_page_distinguishes_audio_and_iq_loss_without_hover() {
    let mut app = new_app();
    let snap = std::sync::Arc::make_mut(&mut app.snap);
    snap.dropped = 12;
    snap.audio_dropped = 5;
    snap.source_notes = vec!["IQ samples lost (8 since the start). Queue timeout 8, queue full 0, driver reported 0.".into()];
    let mut h = harness(app, PHONE);
    h.get_by_label("Radio").click();
    h.run();
    for label in ["Audio drops 5, other blocks or decodes dropped 7", "Queue timeout 8"] {
        let r = h.get_by_label_contains(label).rect();
        assert!(r.left() >= 0.0 && r.right() <= PHONE.x, "{label} {r:?}");
    }
    assert!(h.state().0.diagnostics().contains("Audio drops 5"));
}
