// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Headless kittest tests of the Transmit page and the TX studio (AccessKit queries and clicks, no GPU).
//! The only targets used are the dummy load and an IQ file: nothing is transmitted.

use super::*;
use crate::panels::Requests;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use rusty_air_sdr_core::Station;
use rusty_air_sdr_engine::Snapshot;
use std::time::{Duration, Instant};

/// `rusty_air_sdr_tx::stop_all` stops every transmission of the process, also that of a test beside it: a test that
/// stops holds this for writing, a test whose transmission must run to its end for reading.
pub(super) static SENDING: std::sync::RwLock<()> = std::sync::RwLock::new(());

/// Draw a panel with a test context, `wide` px wide.
fn harness<P: Panel + 'static>(p: P, wide: f32) -> Harness<'static, P> {
    Harness::builder().with_size(egui::vec2(wide, 1400.0)).with_accessibility_check(false).build_ui_state(
        |ui, p: &mut P| {
            let snap = Snapshot::default();
            let st = Station { callsign: "N0CALL".into(), ..Station::default() };
            let mut r = Requests::default();
            let mut cx = PanelCtx {
                snapshot: &snap,
                new_decodes: &[],
                new_text: &[],
                mode: ModeId("cw"),
                center: 145.5e6,
                offset: 0.0,
                station: &st,
                identify: None,
                identify_all: None,
                whole_span: false,
                follow_calls: false,
                muted: false,
                source: None,
                new_memories: &[],
                requests: &mut r,
            };
            p.tick(&mut cx);
            egui::ScrollArea::vertical().show(ui, |ui| p.ui(ui, &mut cx));
        },
        p,
    )
}

/// Run frames until `done` or 15 s.
fn run_until<P>(h: &mut Harness<'_, P>, done: impl Fn(&P) -> bool) {
    let t = Instant::now();
    while !done(h.state()) && t.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
}

#[test]
fn the_page_shows_the_mode_form_targets_and_safety() {
    for wide in [1400.0, 700.0] {
        let mut h = harness(TxPanel::default(), wide);
        h.run_steps(3);
        h.get_by_label("STOP");
        h.get_by_label_contains("Follow the receiver");
        assert!(h.query_all_by_label("Message").count() >= 2, "the Message choice and the CW message field");
        h.get_by_label_contains("Dummy load");
        h.get_by_label("IQ file");
        h.get_by_label_contains("Network");
        h.get_by_label("Sound card");
        h.get_by_label("Radio");
        h.get_by_label("Safety");
        // the call sign comes from the station
        assert_eq!(h.state().s.safety.callsign, "N0CALL");
        assert_eq!(h.state().s.target, Target::DummyLoad);
    }
}

#[test]
fn a_carrier_goes_to_the_dummy_load_and_is_logged() {
    let _sending = SENDING.read();
    let mut p = TxPanel::default();
    p.s.what = What::Carrier;
    p.s.seconds = 0.3;
    let mut h = harness(p, 1400.0);
    h.run_steps(2);
    h.get_by_label("Start").click();
    h.run_steps(2);
    run_until(&mut h, |p| p.session.is_some());
    assert!(h.state().session.is_some(), "not started: {}", h.state().message);
    run_until(&mut h, |p| !p.sending() && !p.log.is_empty());
    let p = h.state();
    assert!(!p.sending());
    let e = p.log.last().expect("a TX log line");
    assert_eq!(e.target, Target::DummyLoad);
    assert!(e.csv().contains("Dummy load"));
}

#[test]
fn radio_target_without_the_tick_is_refused() {
    let mut p = TxPanel::default();
    p.s.what = What::Carrier;
    p.s.target = Target::Radio;
    p.s.radio_driver = "hackrf".into();
    p.s.safety.radio_output = false;
    let mut h = harness(p, 1400.0);
    h.run_steps(2);
    h.get_by_label_contains("Radio output is off");
    h.get_by_label("Start").click();
    h.run_steps(2);
    run_until(&mut h, |p| p.starting.is_none());
    h.step();
    let p = h.state();
    assert!(p.session.is_none());
    assert!(!p.message.is_empty() && p.message != "starting", "{}", p.message);
}

#[test]
fn push_to_talk_shows_the_hold_button() {
    let mut p = TxPanel::default();
    p.s.what = What::Voice;
    p.s.audio = AudioIn::Microphone;
    let mut h = harness(p, 1400.0);
    h.run_steps(2);
    h.get_by_label_contains("Push to talk");
    // the Start button is replaced by the push-to-talk button
    assert!(h.query_by_label("Start").is_none());
}

#[test]
fn a_preset_keeps_the_settings_but_not_the_safety() {
    let mut p = TxPanel::default();
    p.s.offset_khz = 12.0;
    p.s.safety.radio_output = true;
    assert!(p.save_preset("twelve"));
    p.s.offset_khz = 0.0;
    p.s.safety.radio_output = false;
    p.use_preset(0);
    assert_eq!(p.s.offset_khz, 12.0);
    assert!(!p.s.safety.radio_output);
    assert!(!p.s.presets[0].body.safety.radio_output);
}

#[test]
fn the_studio_makes_a_signal_and_shows_its_measurements() {
    let mut h = harness(studio::StudioPanel::default(), 1400.0);
    h.run_steps(2);
    h.get_by_label("Generate").click();
    h.run_steps(2);
    run_until(&mut h, |p| p.shown.is_some());
    h.run_steps(2);
    assert!(h.state().shown.is_some(), "{}", h.state().error);
    h.get_by_label("Save to IQ file");
    h.get_by_label("Play to the dummy load");
    h.get_by_label("Multi-tone").click();
    h.run_steps(2);
    assert_eq!(h.state().s.test.kind, rusty_air_sdr_tx::studio::TestKind::MultiTone);
}

#[test]
fn a_stop_during_the_start_sends_nothing() {
    let _alone = SENDING.write();
    let mut p = TxPanel::default();
    p.s.what = What::Carrier;
    p.s.seconds = 5.0;
    let mut h = harness(p, 1400.0);
    h.run_steps(2);
    // as Start in a frame, and the Stop button of Android's notification before the next one
    h.state_mut().s.target = Target::DummyLoad;
    let snap = Snapshot::default();
    let st = Station::default();
    let mut r = Requests::default();
    let cx = PanelCtx {
        snapshot: &snap,
        new_decodes: &[],
        new_text: &[],
        mode: ModeId("cw"),
        center: 145.5e6,
        offset: 0.0,
        station: &st,
        identify: None,
        identify_all: None,
        whole_span: false,
        follow_calls: false,
        muted: false,
        source: None,
        new_memories: &[],
        requests: &mut r,
    };
    h.state_mut().start(&cx);
    assert!(h.state().transmitting().is_some_and(|t| t == "145.500 MHz"), "{}", h.state().message);
    h.state_mut().stop_all();
    run_until(&mut h, |p| !p.sending());
    h.step();
    let p = h.state();
    assert!(!p.sending());
    assert_eq!(p.message, "stopped");
    assert!(p.session.as_ref().is_none_or(|s| s.stats().samples == 0));
}

/// No microphone is needed: without one nothing is sent, and the button stays held all the same.
#[test]
fn push_to_talk_holds_for_seconds() {
    let _alone = SENDING.write();
    let mut p = TxPanel::default();
    p.s.what = What::Voice;
    p.s.audio = AudioIn::Microphone;
    let mut h = harness(p, 390.0);
    h.run_steps(2);
    let at = h.get_by_label("PUSH TO TALK (hold)").rect().center();
    h.hover_at(at);
    h.drag_at(at);
    h.run_steps(300);
    assert!(h.state().ptt_down, "still held");
    assert!(h.state().transmit_state().is_none(), "no bar that moves the button");
    h.drop_at(at);
    h.run_steps(2);
    assert!(!h.state().ptt_down);
}

#[test]
fn halt_stops_a_transmission_that_is_still_starting() {
    let _alone = SENDING.write();
    let mut p = TxPanel::default();
    let (tx, rx) = channel::<Started>();
    (p.starting, p.on_air) = (Some(rx), (Target::DummyLoad, 145.5));
    // the form does not change what is on the air
    p.s.center_mhz = 7.0;
    assert_eq!(p.transmit_state().as_deref(), Some("SENDING (no RF): 145.500000 MHz (TX page)"));
    p.transmit_halt();
    assert!(p.transmit_state().is_none() && p.sending(), "busy until the worker let the radio go");
    let token = p.cancel.clone();
    assert!(token.check().is_err(), "the worker opens no radio");
    tx.send(Err("stopped".into())).unwrap();
    p.poll_session();
    assert!(!p.sending() && p.message == "stopped", "{}", p.message);
}
