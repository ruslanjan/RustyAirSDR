// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Phone layout tests of Scan and Identify: the buttons beside the spectrum and the Sweep range page at 390 x 800;
//! "name new signals" names the channels, and "Name" (name again) is finger sized and reachable in the list.

use super::*;
use crate::settings::{SourceType, Workspace};
use egui_kittest::kittest::{NodeT, Queryable};
use std::time::{Duration, Instant};

/// Identify all and Identify beside the spectrum on the phone: finger sized, on the screen, off while the receiver is stopped
/// (they look at the samples that come in), and a tap asks the Signal identifier, whose sheet opens.
#[test]
fn scan_and_identify_on_the_phone_spectrum() {
    let mut h = harness(new_app(), PHONE);
    h.run();
    for label in ["Identify all", "Identify"] {
        let n = h.get_by_label(label);
        assert!(n.accesskit_node().is_disabled(), "{label} is off while stopped");
        let r = n.rect();
        assert!(r.right() <= PHONE.x + 0.5 && r.height() >= 34.0, "{label}: {r:?}");
    }
    // as if the receiver ran: Identify all asks for every signal of the capture and opens the identifier's sheet
    let snap = std::sync::Arc::make_mut(&mut h.state_mut().0.snap);
    snap.running = true;
    snap.center = 100e6;
    snap.sample_rate = 2e6;
    snap.spectrum = vec![-90.0; 512];
    h.run();
    h.get_by_label("Identify all").click();
    h.step();
    assert!(h.state().0.open_set().contains("wide_identify"));
    h.run();
    assert!(h.query_by_label_contains("Identifying all signals of the capture").is_some());
    let find = h.get_by_label("Find transponders");
    assert!(find.rect().height() >= 44.0 && find.rect().right() <= PHONE.x + 0.5);
    find.click();
    h.run_steps(2);
    let until = Instant::now() + Duration::from_secs(5);
    while h.query_by_label("No transponder in the spectrum.").is_none() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
        h.run_steps(1);
    }
    h.get_by_label("No transponder in the spectrum.");
    let snap = std::sync::Arc::make_mut(&mut h.state_mut().0.snap);
    snap.sample_rate = 10e6;
    snap.spectrum = vec![-90.0; 4096];
    snap.spectrum[2457..3276].fill(-40.0);
    h.get_by_label("Find transponders").click();
    h.run_steps(2);
    let until = Instant::now() + Duration::from_secs(5);
    while h.query_by_label_contains("MHz · SNR").is_none() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
        h.run_steps(1);
    }
    for label in ["MHz · SNR", "Roll-off"] {
        assert!(h.get_by_label_contains(label).rect().right() <= PHONE.x + 0.5);
    }
}

/// Sweep range on the phone (More > Scan): the buttons, the range and the preset are stacked and inside the screen,
/// the hits of the simulated radio are a compact list of finger-sized rows, a tap selects a row (it does not tune),
/// and the detail's Tune stops the sweep and tunes to it.
#[test]
fn sweep_range_on_the_phone() {
    let mut app = new_app();
    app.s.source.kind = SourceType::Device;
    app.s.source.device_driver = "bandsim".into();
    app.s.source.device_args = "signals=401.0:-30/405.5:-35/409.2:-32, center=380, noise=-80".into();
    app.s.workspace = Workspace::Scan;
    app.s.scan_tab = "Sweep range".into();
    app.spawn_engine(true);
    let mut h = harness(app, PHONE);
    h.run();
    h.state_mut().0.panels.iter_mut().find(|p| p.id() == "scan_fastscan").unwrap().load(r#"{"profile":{"name":"Custom","bands":"400-410","min_dur_s":0.0}}"#);
    h.run();
    let start = h.get_by_label("Start sweep").rect();
    let whole = h.get_by_label("Whole span").rect();
    let range = h.get_by_label("Range, MHz").rect();
    for r in [start, whole] {
        assert!(r.right() <= PHONE.x + 0.5 && r.height() >= 34.0, "finger sized, inside the screen: {r:?}");
    }
    assert!(range.top() > start.bottom(), "the range is under the buttons: {range:?} {start:?}");
    // the receiver first: the phone layout's first frames restart the engine, and a sweep sent to the old one is lost
    // (a fast machine may have it running already: the top button then says Stop)
    if let Some(start) = h.query_all_by_label("Start").next() {
        start.click_accesskit();
    }
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(30));
        h.step();
    }
    h.get_by_label("Start sweep").click_accesskit();
    let rows = |h: &Harness<'_, State>| -> Vec<(String, egui::Rect)> {
        h.query_all_by(|_| true)
            .filter_map(|n| n.accesskit_node().label().map(|l| (l, n.rect())))
            .filter(|(l, _)| l.starts_with("40") && l.contains("  ") && l.contains(" dB"))
            .collect()
    };
    let t0 = Instant::now();
    let mut found = Vec::new();
    while t0.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(30));
        h.step();
        found = rows(&h);
        if found.len() >= 3 {
            break;
        }
    }
    if found.len() < 3 {
        let labels: Vec<String> = h.query_all_by(|_| true).filter_map(|n| n.accesskit_node().label().or(n.accesskit_node().value())).filter(|l| l.len() > 3).take(120).collect();
        panic!("{found:?}: {labels:?} err {:?} msg", h.state().0.snap.error);
    }
    assert!(h.query_by_label_contains("Stop sweep returns the radio to").is_some(), "the banner says where the radio goes back to");
    // the top readout stays on the frequency the radio goes back to, not on the step now
    let sw = h.state().0.extras.sweep.expect("the sweep says where the radio goes back to");
    let back = sw.back_center + sw.back_offset;
    let readout = h.state().0.readout_hz();
    assert!((readout - back).abs() < 1.0 && !(400e6..=410e6).contains(&readout), "readout {readout} back {back} now {}", sw.now_hz);
    // the numbers of the sweep engine are under Advanced (folded)
    assert!(h.query_by_label_contains("Sweep engine").is_none(), "the engine numbers are not on the page");
    for (l, r) in &found {
        assert!(r.height() >= 40.0 && r.right() <= PHONE.x + 0.5, "{l}: {r:?}");
    }
    let first = found[0].0.clone();
    h.get_by_label(&first).click_accesskit();
    h.step();
    h.step();
    assert!(h.query_by_label("Remove").is_some(), "the detail of the selected row");
    // a tune stops the sweep: the sweep still runs, so the tap only selected
    assert!(h.query_by_label("Stop sweep").is_some(), "a tap selects, it does not tune");
    let tune = h.get_all_by_label("Tune").next().unwrap();
    assert!(tune.rect().height() >= 34.0, "{:?}", tune.rect());
    tune.click_accesskit();
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(30));
        h.step();
        if (400e6..=410e6).contains(&h.state().0.s.center) && h.query_by_label("Start sweep").is_some() {
            break;
        }
    }
    assert!((400e6..=410e6).contains(&h.state().0.s.center), "centre {}", h.state().0.s.center);
    h.state_mut().0.engine.shutdown();
}

fn labels(h: &Harness<'static, State>) -> Vec<String> {
    h.query_all_by(|_| true).filter_map(|n| n.accesskit_node().label()).filter(|l| l.len() > 3).take(80).collect()
}

/// Step the app until `done` or `secs` pass.
fn wait(h: &mut Harness<'static, State>, secs: u64, mut done: impl FnMut(&Harness<'static, State>) -> bool) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_millis(30));
        h.step();
        if done(h) {
            return true;
        }
    }
    false
}

#[test]
fn sweep_names_signals_and_name_again_on_the_phone() {
    let mut app = new_app();
    app.s.source.kind = SourceType::Device;
    app.s.source.device_driver = "bandsim".into();
    // a 12 kHz wide signal: a pure carrier on one step soon reads as a steady spur
    app.s.source.device_args = "signals=401.0:-30:12, center=380, noise=-80".into();
    app.s.workspace = Workspace::Scan;
    app.s.scan_tab = "Sweep range".into();
    app.spawn_engine(true);
    let mut h = harness(app, PHONE);
    // the receiver runs first (a runner without a sound card shows its error line above the page)
    assert!(wait(&mut h, 20, |h| h.state().0.snap.running), "the receiver did not start");
    h.run();
    h.state_mut().0.panels.iter_mut().find(|p| p.id() == "scan_fastscan").unwrap().load(r#"{"profile":{"name":"Custom","bands":"400-402","min_dur_s":0.0},"identify":true}"#);
    h.run();
    // by its node, not its place: a status line (no sound card on a CI runner) can move the page between frames
    h.get_by_label("Start sweep").click_accesskit();
    let named = wait(&mut h, 120, |h| h.query_by_label("Name").is_some());
    assert!(named, "no Name button: {:?}", labels(&h));
    // a finger pushes the page up (the plots are not under it any more)
    h.event(egui::Event::PointerMoved(pos2(200.0, 300.0)));
    h.event(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -800.0), phase: TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: egui::Modifiers::NONE });
    h.run();
    let r = h.get_by_label("Name").rect();
    assert!(r.height() >= 44.0 && r.left() >= 0.0 && r.right() <= PHONE.x + 0.5 && r.top() >= 0.0 && r.bottom() <= PHONE.y - 60.0, "finger sized, on the screen above the tabs: {r:?}");
    h.get_by_label("Name").click();
    h.run();
    // asked again: no second "Name" until the sweep has named it once more
    assert!(h.query_by_label("Name").is_none(), "{:?}", labels(&h));
    h.state_mut().0.engine.shutdown();
}

/// One meaning per word on the phone: the spectrum header says "Identify all" (no bare "Scan" button; "Scan" is
/// only the page), and the Scan page's Hunt tab is titled Hunt, not "Scanner".
#[test]
fn scan_words_on_the_phone() {
    let mut h = harness(new_app(), PHONE);
    h.run();
    let all = h.get_by_label("Identify all").rect();
    assert!(all.right() <= PHONE.x + 0.5 && all.height() >= 34.0, "Identify all: {all:?}");
    assert!(h.query_by_label("Scan").is_none(), "no button called Scan beside the spectrum");
    h.state_mut().0.s.workspace = Workspace::Scan;
    h.state_mut().0.s.scan_tab = "Hunt".into();
    h.run();
    assert!(h.query_by_label_contains("Scanner").is_none());
}

/// The Trunking follower (sub-tab "Trunking") and the Scheduler (under Automate) are on the Scan page, no longer only
/// items of the Scan menu: on the phone the tabs wrap inside the screen, and a tap shows the panel on the page, with
/// no sheet over it.
#[test]
fn scheduler_and_trunking_follower_are_scan_tabs_on_the_phone() {
    let mut app = new_app();
    app.s.workspace = Workspace::Scan;
    let mut h = harness(app, PHONE);
    h.run();
    for (tab, panel) in [("Automate", "scan_scheduler"), ("Trunking", "toolbox_trunking")] {
        let r = h.get_by_label(tab).rect();
        assert!(r.left() >= 0.0 && r.right() <= PHONE.x + 0.5, "{tab} inside the screen: {r:?}");
        h.get_by_label(tab).click();
        h.run();
        assert_eq!(h.state().0.s.scan_tab, tab);
        // on the page (the Scan menu greys its tick then: a tick there would do nothing), not a sheet over it
        assert!(h.state().0.page_panels_last.contains(&panel), "{panel} is on the page");
        assert!(!h.state().0.open_set().contains(panel), "no sheet over the page");
    }
}

/// Scan > Channels with two channels, the receiver stopped.
fn app_with_two_channels() -> RustyAirSdrApp {
    let mut app = new_app();
    app.s.workspace = Workspace::Scan;
    app.s.scan_tab = "Channels".into();
    let saved = r#"{"set":SET}"#;
    let mut set = rusty_air_sdr_scan::channels::ChannelSet::new(0.0);
    set.set_span(app.s.center, 2e6);
    for off in [-200e3, 200e3] {
        set.add(app.s.center + off, "nfm", 12_500.0, 16).unwrap();
    }
    let saved = saved.replace("SET", &serde_json::to_string(&set).unwrap());
    app.panels.iter_mut().find(|p| p.id() == "scan_channels").unwrap().load(&saved);
    app
}

/// Scan > Channels on a phone: every control of a channel is on the screen, finger sized and with words, so that a
/// channel can be recorded and removed; two channels are one column.
#[test]
fn channels_of_the_scan_page_fit_the_phone() {
    for size in [PHONE, egui::vec2(320.0, 800.0), egui::vec2(800.0, 390.0)] {
        let app = app_with_two_channels();
        let mut h = harness(app, size);
        h.run();
        // the top bar has a Mute too
        let top = h.get_by_label("+ Channel").rect().bottom();
        let mut lefts = Vec::new();
        for label in ["Mute", "Solo", "Rec", "Remove"] {
            let all: Vec<egui::Rect> = h.get_all_by_label(label).map(|n| n.rect()).filter(|r| r.top() > top).collect();
            assert_eq!(all.len(), 2, "{label}");
            for r in all {
                assert!(r.left() >= 0.0 && r.right() <= size.x + 0.5 && r.height() >= 44.0, "{label} at {size}: {r:?}");
                if label == "Mute" {
                    lefts.push(r.left());
                }
            }
        }
        if size.x < 600.0 {
            assert_eq!(lefts[0], lefts[1], "one column");
        }
        for label in ["+ Channel", "Mute all", "Unmute all"] {
            let r = h.get_by_label(label).rect();
            assert!(r.right() <= size.x + 0.5 && r.height() >= 44.0, "{label} at {size}: {r:?}");
        }
        h.get_all_by_label("Raise the squelch").next().unwrap().click_accesskit();
        h.run();
        assert!(h.query_by_label("-38 dB").is_some());
        // on its side the phone shows the card after a scroll: not a tap at a place on the screen
        h.get_all_by_label("Remove").next().unwrap().click_accesskit();
        h.run();
        assert_eq!(h.get_all_by_label("Remove").count(), 1);
    }
}

/// A recording that ends without a sound: its message comes under the cards.
fn end_a_recording(h: &mut Harness<'_, State>) {
    std::sync::Arc::make_mut(&mut h.state_mut().0.snap).running = true;
    h.run();
    h.get_all_by_label("Rec").next().unwrap().click_accesskit();
    h.run();
    std::sync::Arc::make_mut(&mut h.state_mut().0.snap).running = false;
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while h.query_by_label_contains("No file was saved").is_none() {
        assert!(std::time::Instant::now() < end);
        h.step();
    }
    h.run();
}

/// A message makes the page longer than the screen, so a scroll bar comes: no button moves, whatever the height of the phone.
#[test]
fn the_scroll_bar_of_a_scan_page_moves_no_button() {
    for height in (640..=1040).step_by(20) {
        let mut h = harness(app_with_two_channels(), egui::vec2(390.0, height as f32));
        h.run();
        let rects = |h: &Harness<'_, State>| -> Vec<egui::Rect> {
            ["Rec", "Remove", "Raise the squelch", "Mute all"].iter().flat_map(|l| h.get_all_by_label(l).map(|n| n.rect()).collect::<Vec<_>>()).collect()
        };
        let before = rects(&h);
        end_a_recording(&mut h);
        assert_eq!(rects(&h), before, "{height}");
    }
}

/// The squelch of a card on a phone: a swipe over it leaves it alone, and at the end of the range the button is grey.
#[test]
fn a_swipe_leaves_the_squelch_of_a_channel_alone() {
    let mut h = harness(app_with_two_channels(), PHONE);
    h.run();
    for label in ["Lower the squelch", "Raise the squelch"] {
        let from = h.get_all_by_label(label).next().unwrap().rect().center();
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        h.event(egui::Event::PointerMoved(from));
        h.event(button(from, true));
        h.run();
        for i in 1..=6 {
            h.event(egui::Event::PointerMoved(from - egui::vec2(0.0, 20.0 * i as f32)));
            h.run();
        }
        h.event(button(from - egui::vec2(0.0, 120.0), false));
        h.run();
        assert_eq!(h.query_all_by_label("-40 dB").count(), 2, "{label}");
    }
    for (label, end, taps) in [("Raise the squelch", "0 dB", 20), ("Lower the squelch", "-120 dB", 60)] {
        for _ in 0..taps {
            let b = h.get_all_by_label(label).next().unwrap();
            assert!(!b.accesskit_node().is_disabled());
            b.click_accesskit();
            h.run();
        }
        assert!(h.query_by_label(end).is_some(), "{end}");
        assert!(h.get_all_by_label(label).next().unwrap().accesskit_node().is_disabled(), "{end}");
    }
}

/// At the end of the page a message that goes away leaves its space, or all cards would slide down under the finger. The
/// space goes once it is out of sight.
#[test]
fn a_message_that_goes_away_at_the_end_of_the_page_moves_no_button() {
    for size in [PHONE, egui::vec2(320.0, 800.0), egui::vec2(800.0, 390.0)] {
        let mut h = harness(app_with_two_channels(), size);
        h.run();
        let scroll = |h: &mut Harness<'_, State>, y: f32| {
            h.event(egui::Event::PointerMoved(egui::pos2(size.x / 2.0, size.y * 0.7)));
            h.event(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, y),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Default::default(),
            });
            h.run_steps(60);
        };
        let last = |h: &Harness<'_, State>| h.get_all_by_label("Rec").last().unwrap().rect();
        end_a_recording(&mut h);
        scroll(&mut h, -3000.0);
        let before = last(&h);
        h.get_by_label("Hide messages").click_accesskit();
        h.run();
        assert!(h.query_by_label_contains("No file was saved").is_none());
        assert_eq!(last(&h), before, "{size}");
        scroll(&mut h, 3000.0);
        scroll(&mut h, -3000.0);
        assert!(last(&h).top() > before.top() + 40.0, "{size}: no empty space is left");
    }
}

/// What "+ Channel" did is said beside it: the cards fill the screen.
#[test]
fn what_plus_channel_did_is_on_the_screen() {
    let mut h = harness(app_with_two_channels(), egui::vec2(320.0, 800.0));
    h.run();
    let at = h.get_all_by_label("Rec").next().unwrap().rect();
    h.get_by_label("+ Channel").click(); // the receiver has not run yet
    h.run();
    let r = h.get_by_label_contains("MHz not added: press Start first").rect();
    assert!(r.right() <= 320.0 && r.bottom() < at.top(), "{r:?}");
    assert_eq!(h.get_all_by_label("Rec").next().unwrap().rect(), at);
}

/// The rows of the Scan, Ham and TX pages wrap at the edge of the phone: each had its last controls past it.
#[test]
fn no_row_of_a_page_runs_off_the_phone() {
    for (w, tab, labels) in [
        (Workspace::Scan, "Hunt", &["Lock for a time", "proven only", "Found 0", "Locked out 0"][..]),
        (Workspace::Scan, "Channels", &["Unmute all", "add the catches of the hunt"]),
        (Workspace::Scan, "Lists", &["Hunt list  0", "Copy to the hunt list"]),
        (Workspace::Scan, "Log", &["Descending", "Save results…", "Clear"]),
        (Workspace::Scan, "Panorama", &["Range MHz", "Full device range", "Levels…"]),
        (Workspace::Ham, "Map", &["Labels", "Clear tracks"]),
        (Workspace::Ham, "Antenna", &["Compute"]),
        (Workspace::Tx, "", &["From the receiver", "Sound card", "until stopped"]),
    ] {
        let mut app = new_app();
        app.s.workspace = w;
        (app.s.scan_tab, app.s.ham_tab) = (tab.into(), tab.into());
        app.mobile.tab = crate::widgets::phone_bar::PhoneTab::More;
        let mut h = harness(app, PHONE);
        h.run_steps(4);
        for l in labels {
            let r = h.query_all_by_label(l).next().unwrap_or_else(|| panic!("{tab}: no {l}")).rect();
            assert!(r.left() >= 0.0 && r.right() <= PHONE.x + 0.5, "{tab}: {l} is cut off: {r:?}");
        }
    }
}

/// Everything under Advanced of the Sweep range page is inside the screen, each field has its own name, and the switch
/// of the HackRF's firmware is off without a HackRF.
#[test]
fn the_advanced_sweep_options_fit_a_phone() {
    for size in [vec2(320.0, 1600.0), vec2(390.0, 1600.0)] {
        let mut app = new_app();
        app.s.workspace = Workspace::Scan;
        app.s.scan_tab = "Sweep range".into();
        let mut h = harness(app, size);
        h.run();
        assert!(h.get_by_label("Channels…").accesskit_node().is_disabled(), "no channels yet");
        h.get_by_label("Advanced").click();
        h.run();
        h.run();
        for label in ["exclude MHz", "priority MHz", "step kHz", "dwell ms", "channel kHz", "settle ms", "floor + dB", "min s", "hang s"] {
            // the control that has the name (a label that names a control is no node of its own)
            let all: Vec<_> = h.get_all_by_label(label).map(|n| n.rect()).collect();
            assert!(!all.is_empty(), "{label}");
            assert!(all.iter().all(|r| r.left() >= 0.0 && r.right() <= size.x + 0.5), "{label} at {}: {all:?}", size.x);
        }
        for label in ["record hits", "Save preset", "Delete preset", "max-hold", "Reset traces"] {
            let r = h.get_by_label(label).rect();
            assert!(r.right() <= size.x + 0.5, "{label} at {}: {r:?}", size.x);
        }
        let fw = h.get_by_label("HackRF firmware sweep");
        assert!(fw.accesskit_node().is_disabled() && fw.rect().right() <= size.x + 0.5, "only a HackRF has it");
    }
}

/// A phone held sideways has the desktop's row of buttons: the preset list wraps to a line of its own, whole.
#[test]
fn the_sweep_preset_is_whole_on_a_phone_held_sideways() {
    for w in [640.0, 780.0, 844.0] {
        let mut app = new_app();
        app.s.workspace = Workspace::Scan;
        app.s.scan_tab = "Sweep range".into();
        let mut h = harness(app, vec2(w, 360.0));
        h.run();
        assert!(h.state().0.mobile.on);
        let boxes: Vec<_> = h.get_all_by_role(egui::accesskit::Role::ComboBox).map(|n| n.rect()).filter(|r| r.is_finite()).collect();
        assert!(!boxes.is_empty() && boxes.iter().all(|r| r.right() <= w + 0.5), "{w}: {boxes:?}");
    }
}
