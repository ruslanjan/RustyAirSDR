// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the controls of the mode panel: each one shown has an effect.

use super::*;
use eframe::App as _;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use rusty_air_sdr_core::{ModeId, Param, ParamKind, TableOut, TextOut};

type State = (RustyAirSdrApp, eframe::Frame);

fn harness(params: usize) -> Harness<'static, State> {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx);
    let mut app = RustyAirSdrApp::new(&cc, Options { no_engine: true, ..Options::default() });
    app.tab = Tab::Params;
    let list = (0..params).map(|k| Param { key: format!("k{k}"), label: format!("setting {k}"), value: "true".into(), kind: ParamKind::Bool });
    Arc::make_mut(&mut app.snap).params = list.collect();
    let mut h = Harness::builder().with_size(egui::vec2(1400.0, 840.0)).with_max_steps(20).with_accessibility_check(false).build_ui_state(
        |ui, (app, frame): &mut State| app.ui(ui, frame),
        (app, eframe::Frame::_new_kittest()),
    );
    h.run();
    h
}

fn has(h: &Harness<'_, State>, label: &str) -> bool {
    h.query_all_by_label(label).next().is_some()
}

#[test]
fn simple_and_advanced_are_shown_only_when_they_change_the_settings() {
    // a mode with few settings: the two views would show the same rows
    let h = harness(right::SIMPLE_PARAMS);
    assert!(has(&h, "setting 0") && has(&h, "Reset this mode"));
    assert!(!has(&h, "Simple") && !has(&h, "Advanced"));
    // another tab: the choice has nothing to act on
    let mut h = harness(right::SIMPLE_PARAMS + 3);
    assert!(has(&h, "Simple") && has(&h, "Advanced"));
    h.state_mut().0.tab = Tab::Reception;
    h.run();
    assert!(!has(&h, "Simple") && !has(&h, "Advanced"));
}

#[test]
fn simple_and_advanced_change_the_settings_shown() {
    let mut h = harness(right::SIMPLE_PARAMS + 3);
    let last = format!("setting {}", right::SIMPLE_PARAMS + 2);
    assert!(h.state().0.s.simple);
    assert!(has(&h, "setting 0") && !has(&h, &last));
    assert!(has(&h, "3 more settings in the Advanced view."));
    h.get_by_label("Advanced").click();
    h.run();
    assert!(!h.state().0.s.simple && has(&h, &last));
    h.get_by_label("Simple").click();
    h.run();
    assert!(h.state().0.s.simple && !has(&h, &last));
}

/// The harness with the receiver in `mode`.
fn in_mode(h: &mut Harness<'_, State>, id: &'static str) {
    let app = &mut h.state_mut().0;
    app.s.mode = ModeId(id);
    app.mode_picked(false);
    Arc::make_mut(&mut app.snap).mode = Some(ModeId(id));
    h.run();
}

#[test]
fn the_tabs_are_those_the_mode_fills() {
    let mut h = harness(0);
    // AM makes sound only; it opens on its settings, the last tab
    in_mode(&mut h, "am");
    for t in ["Reception", "Settings"] {
        assert!(has(&h, t), "{t}");
    }
    for t in ["Calls", "Decodes", "Text", "Images", "Tables"] {
        assert!(!has(&h, t), "{t}");
    }
    assert_eq!(h.state().0.tab, Tab::Params);
    // something it was not known to make brings its tab, which stays when the thing goes
    let table = TableOut { key: "x".into(), title: "X".into(), columns: vec!["a".into()], rows: vec![] };
    Arc::make_mut(&mut h.state_mut().0.snap).tables = Arc::new(vec![Arc::new(table)]);
    h.run();
    assert!(has(&h, "Tables (1)"));
    Arc::make_mut(&mut h.state_mut().0.snap).tables = Arc::new(vec![]);
    h.run();
    assert!(has(&h, "Tables"));
    // each mode opens on what it is picked for, before any signal
    for (id, tab, there, not) in [
        ("dmr", Tab::Calls, "Calls", "Images"),
        ("noaa_apt", Tab::Images, "Images", "Calls"),
        ("navtex", Tab::Text, "Decodes", "Images"),
        ("cw", Tab::Text, "Tables", "Images"),
        ("ft8", Tab::Decodes, "Text", "Images"),
        ("sstv", Tab::Images, "Decodes", "Calls"),
        ("ais", Tab::Decodes, "Decodes", "Calls"),
        ("adsb", Tab::Aircraft, "Aircraft", "Images"),
        ("vdl2", Tab::Aircraft, "Tables", "Calls"),
    ] {
        in_mode(&mut h, id);
        assert_eq!(h.state().0.tab, tab, "{id}");
        assert!(has(&h, there) && !has(&h, not), "{id}");
    }
}

#[test]
fn a_tab_holds_only_its_mode() {
    use rusty_air_sdr_core::Decode;
    let mut h = harness(0);
    in_mode(&mut h, "ais");
    let app = &mut h.state_mut().0;
    app.decodes.log.push(Decode::new(ModeId("ais"), "ship one"));
    app.text.push(&[TextOut { channel: "rx".into(), text: "old".into() }]);
    h.run();
    assert!(has(&h, "Decodes (1)"));
    // another mode: its list is empty and says why; the switch shows the rows of before
    in_mode(&mut h, "pocsag");
    assert!(has(&h, "Decodes") && !has(&h, "Decodes (1)") && !has(&h, "Text"));
    assert!(has(&h, "The receiver is stopped.") && has(&h, "Start the receiver"));
    h.get_by_label("All modes").click();
    h.run();
    assert!(has(&h, "Decodes (1)"));
    h.get_by_label("All modes").click();
    // Clear takes the rows of this mode only: those of the other mode are not on the screen
    h.state_mut().0.decodes.log.push(Decode::new(ModeId("pocsag"), "a page"));
    h.run();
    h.get_by_label("Clear").click();
    h.run();
    assert_eq!(h.state().0.decodes.count(), 0);
    in_mode(&mut h, "ais");
    assert!(has(&h, "Decodes (1)"));
}

/// Two ends in a decode are no call in a data mode: VDL2, AIS and Z-Wave had a Calls tab with their messages.
#[test]
fn a_data_message_is_no_call() {
    use rusty_air_sdr_core::Decode;
    let mut calls = crate::widgets::calls::CallsPanel::default();
    let two_ends = |m| Decode::new(ModeId(m), "x").field("source", 1).field("destination", 2);
    calls.push(&[two_ends("vdl2"), two_ends("ais")]);
    assert_eq!(calls.len(), 0);
    calls.push(&[two_ends("p25")]);
    assert_eq!(calls.len(), 1);
}

/// "Receiving" is said of the channel the user is on: another channel of the span that is locked is not it.
#[test]
fn receiving_is_said_of_the_own_channel() {
    let mut h = harness(0);
    for size in [egui::vec2(1400.0, 840.0), egui::vec2(390.0, 800.0)] {
        h.set_size(size);
        for (here, any, text) in [(true, true, "Receiving"), (false, true, "Searching"), (false, false, "Searching")] {
            let snap = Arc::make_mut(&mut h.state_mut().0.snap);
            (snap.running, snap.receiver_status.locked, snap.status.locked) = (true, here, any);
            h.run_steps(3);
            let all: Vec<_> = h.query_all_by_label(text).map(|n| n.rect()).collect();
            assert!(!all.is_empty() && all.iter().all(|r| r.right() <= size.x), "{text} at {size:?}: {all:?}");
            assert!(any == here || h.query_all_by_label_contains("another channel is active").next().is_some());
        }
    }
}

/// Before the first start the engine has the mode and no receiver yet: that is not "no settings".
#[test]
fn a_stopped_mode_does_not_say_it_has_no_settings() {
    let mut h = harness(0);
    in_mode(&mut h, "fm");
    assert!(h.query_by_label_contains("show here once the receiver runs").is_some() && has(&h, "Start the receiver"));
    Arc::make_mut(&mut h.state_mut().0.snap).running = true;
    h.run_steps(2);
    assert!(has(&h, "This mode has no settings."));
}

/// A row that was picked in one mode does not stay open beside the list of another.
#[test]
fn a_picked_row_goes_with_its_mode() {
    use rusty_air_sdr_core::Decode;
    let mut h = harness(0);
    in_mode(&mut h, "dmr");
    let app = &mut h.state_mut().0;
    app.calls.push(&[Decode::new(ModeId("dmr"), "a call").field("kind", "group").field("source", 1).field("destination", 9)]);
    app.decodes.log.push(Decode::new(ModeId("dmr"), "one"));
    h.run_steps(2);
    let app = &mut h.state_mut().0;
    assert!(app.calls.selected.is_some(), "the desktop picks the first call");
    (app.decodes.selected, app.calls.phone_details) = (Some(0), true);
    in_mode(&mut h, "p25");
    let app = &h.state().0;
    assert_eq!((app.calls.selected, app.calls.phone_details, app.decodes.selected), (None, false, None));
}

/// The Reception tab speaks of the tuned channel too, and a source that failed is no "Searching".
#[test]
fn every_place_has_the_same_state() {
    let mut h = harness(0);
    in_mode(&mut h, "dmr");
    h.state_mut().0.tab = Tab::Reception;
    let snap = Arc::make_mut(&mut h.state_mut().0.snap);
    (snap.running, snap.receiver_status.locked, snap.status.locked) = (true, false, true);
    h.run_steps(3);
    assert!(!has(&h, "Receiving") && has(&h, "Searching"));
    Arc::make_mut(&mut h.state_mut().0.snap).status.locked = false;
    let snap = Arc::make_mut(&mut h.state_mut().0.snap);
    // the lock of before stays in the status when the radio is lost
    (snap.receiver_status.locked, snap.failed, snap.error) = (true, true, Some("the radio is busy".into()));
    h.run_steps(3);
    assert!(!has(&h, "Receiving") && has(&h, "Error"), "the Reception tab");
    h.state_mut().0.tab = Tab::Calls;
    h.run_steps(3);
    assert!(!has(&h, "Searching") && has(&h, "Error") && has(&h, "Retry"));
    assert!(has(&h, "It cannot receive now. the radio is busy"));
}

/// A file whose rate or centre cannot be read is an error, not the test signal in its place.
#[test]
fn a_source_that_cannot_be_read_is_an_error() {
    let mut h = harness(0);
    in_mode(&mut h, "dmr");
    let app = &mut h.state_mut().0;
    app.s.source.kind = crate::settings::SourceType::File;
    app.s.source.file_path = "/x.cs8".into();
    (app.s.source.file_rate, app.s.source.file_center) = ("48000".into(), "abc".into());
    app.spawn_engine(true);
    app.tab = Tab::Calls;
    h.run_steps(5);
    std::thread::sleep(std::time::Duration::from_millis(300));
    h.run_steps(3);
    assert!(!h.state().0.snap.running, "nothing plays");
    assert!(has(&h, "Error") && has(&h, "Retry") && !has(&h, "Receiving"));
}

/// A radio takes seconds to open. The button is Stop meanwhile, and Start again once it was pressed.
#[test]
fn a_radio_that_opens_is_starting_and_can_be_stopped() {
    for size in [egui::vec2(1400.0, 860.0), egui::vec2(390.0, 800.0)] {
        let mut h = harness(0);
        in_mode(&mut h, "fm");
        h.set_size(size);
        let snap = Arc::make_mut(&mut h.state_mut().0.snap);
        // the lock of the last run is still there
        (snap.running, snap.starting, snap.receiver_status.locked) = (false, true, true);
        h.run_steps(3);
        assert!(has(&h, "Starting") && !has(&h, "Receiving") && !has(&h, "This mode has no settings."), "{size:?}");
        h.get_by_label("Stop").click();
        h.run_steps(3);
        assert!(has(&h, "Stopped") && has(&h, "Start") && !has(&h, "Starting"), "{size:?}");
    }
}

/// The error and its button are on the tabs that open first, also when they have something to show.
#[test]
fn the_settings_and_reception_say_the_error() {
    for (params, tab) in [(0, Tab::Params), (3, Tab::Params), (0, Tab::Reception)] {
        let mut h = harness(params);
        h.state_mut().0.tab = tab;
        let snap = Arc::make_mut(&mut h.state_mut().0.snap);
        (snap.running, snap.failed, snap.error) = (true, true, Some("source: the radio is in use".into()));
        h.run_steps(3);
        assert!(h.query_by_label_contains("It cannot receive now. source: the radio is in use").is_some() && has(&h, "Retry"), "{params} {tab:?}");
    }
}

#[path = "right_voice_tests.rs"]
mod voice;
