// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the workspace tabs: each tab and each sub-tab draws, and the
//! Sweep finds the channels of the simulated radio ("bandsim").

use super::pages::{HAM_TABS, SCAN_TABS, Show, ham_header};
use super::*;
use eframe::App as _;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use std::time::{Duration, Instant};

type State = (RustyAirSdrApp, eframe::Frame);

fn harness(app: RustyAirSdrApp) -> Harness<'static, State> {
    Harness::builder().with_size(egui::vec2(1600.0, 1000.0)).with_max_steps(60).with_accessibility_check(false).build_ui_state(
        |ui, (app, frame): &mut State| app.ui(ui, frame),
        (app, eframe::Frame::_new_kittest()),
    )
}

fn new_app() -> RustyAirSdrApp {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx);
    RustyAirSdrApp::new(&cc, Options { no_engine: true, ..Options::default() })
}

/// A frame with a plain headless context, as the other app tests do.
fn plain_frames(app: &mut RustyAirSdrApp, n: usize) {
    let ctx = egui::Context::default();
    let mut frame = eframe::Frame::_new_kittest();
    for _ in 0..n {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 840.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| app.ui(ui, &mut frame));
        out.textures_delta.clear();
        assert!(!ctx.tessellate(out.shapes, out.pixels_per_point).is_empty());
    }
}

#[test]
fn every_tab_and_sub_tab_draws() {
    let mut app = new_app();
    for w in Workspace::ALL {
        app.s.workspace = w;
        plain_frames(&mut app, 3);
    }
    for (tabs, ham) in [(SCAN_TABS, false), (HAM_TABS, true)] {
        app.s.workspace = if ham { Workspace::Ham } else { Workspace::Scan };
        for t in tabs {
            if ham {
                app.s.ham_tab = t.0.into();
            } else {
                app.s.scan_tab = t.0.into();
            }
            plain_frames(&mut app, 2);
            // a page shows its panels and they get no window
            if let Show::Panel(id, _) = t.2 {
                assert!(app.panels.iter().any(|p| p.id() == id), "{}: no panel {id}", t.0);
            }
        }
    }
}

#[test]
fn tab_buttons_switch_the_page_and_are_remembered() {
    let mut h = harness(new_app());
    h.run();
    // RX: the top bar of the receiver
    assert!(h.query_all_by_label("Start").next().is_some());
    click_tab(&mut h, "Scan");
    assert_eq!(h.state().0.s.workspace, Workspace::Scan);
    assert!(h.query_by_label("Start sweep").is_some());
    assert!(h.query_by_label("Whole span").is_some());
    h.get_by_label("Channels").click();
    h.run();
    assert!(h.query_by_label("+ Channel").is_some());
    assert_eq!(h.state().0.s.scan_tab, "Channels");
    h.get_by_label("Radios").click();
    // not run(): the search for radios can take long, and its spinner moves until then
    h.run_steps(8);
    assert!(h.query_by_label_contains("Radio families").is_some());
    click_tab(&mut h, "Ham");
    assert_eq!(h.state().0.s.workspace, Workspace::Ham);
    assert!(h.query_by_label("Awards").is_some());
    click_tab(&mut h, "TX");
    assert_eq!(h.state().0.s.workspace, Workspace::Tx);
    // the settings keep the tab
    let json = serde_json::to_string(&h.state().0.s).unwrap();
    let back: Settings = serde_json::from_str(&json).unwrap();
    assert_eq!(back.workspace, Workspace::Tx);
    assert_eq!(back.scan_tab, "Radios");
}

/// The rows of the channel list of the Sweep page (one Tune button each).
fn channel_count(h: &Harness<'_, State>) -> usize {
    h.query_all_by_label("Tune").count()
}

/// Click a workspace tab (the menu has a "Scan" and a "Ham" too: the tab
/// is the tallest).
fn click_tab(h: &mut Harness<'_, State>, name: &str) {
    h.get_all_by_label(name).max_by(|a, b| a.rect().height().total_cmp(&b.rect().height())).unwrap().click();
    h.run();
}

#[test]
fn sweep_on_the_simulated_radio_fills_the_channel_list() {
    let mut app = new_app();
    app.s.source.kind = SourceType::Device;
    app.s.source.device_driver = "bandsim".into();
    app.s.source.device_args = "signals=401.0:-30/405.5:-35/409.2:-32, center=380, noise=-80".into();
    app.s.workspace = Workspace::Scan;
    app.s.scan_tab = "Sweep range".into();
    app.spawn_engine(true);
    let mut h = harness(app);
    h.run();
    // the bands field holds "390-600": a narrow range is quicker
    h.state_mut().0.panels.iter_mut().find(|p| p.id() == "scan_fastscan").unwrap().load(r#"{"profile":{"name":"Custom","bands":"400-410","min_dur_s":0.0}}"#);
    h.run();
    h.get_by_label("Start sweep").click();
    let t0 = Instant::now();
    let mut n = 0;
    while t0.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(30));
        h.step();
        n = channel_count(&h);
        if n >= 3 {
            break;
        }
    }
    if n < 3 {
        let labels: Vec<String> = h.query_all_by(|_| true).filter_map(|n| n.accesskit_node().label()).filter(|l| l.len() > 3).take(80).collect();
        panic!("{n} channels after {:?}: {labels:?}; engine {:?}", t0.elapsed(), h.state().0.snap.error);
    }
    let mhz: Vec<f64> = h.query_all_by(|_| true).filter_map(|n| n.accesskit_node().label()).filter_map(|l| l.parse().ok()).collect();
    for f in [401.0, 405.5, 409.2] {
        assert!(mhz.iter().any(|x| (x - f).abs() < 0.01), "no row near {f} MHz: {mhz:?}");
    }
    // Tune stops the sweep and tunes the receiver to the channel
    // the accessibility click works for a row that is not on the screen too
    h.get_all_by_label("Tune").next().unwrap().click_accesskit();
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(30));
        h.step();
        let c = h.state().0.s.center;
        if (400e6..=410e6).contains(&c) && h.query_by_label("Start sweep").is_some() {
            break;
        }
    }
    let c = h.state().0.s.center;
    assert!((400e6..=410e6).contains(&c), "centre {c}");
    if h.query_by_label("Start sweep").is_none() {
        let labels: Vec<String> = h.query_all_by(|_| true).filter_map(|n| n.accesskit_node().label()).filter(|l| l.len() > 3).take(60).collect();
        panic!("the sweep did not stop: {labels:?} snap center {} err {:?} running {}", h.state().0.snap.center, h.state().0.snap.error, h.state().0.snap.running);
    }
    h.state_mut().0.engine.shutdown();
}

/// The mode, band and transmit rows are over the tabs that operate only; a map or an antenna page has its room, and
/// nothing opens by itself over a page that was picked.
#[test]
fn the_ham_header_is_there_where_it_is_used() {
    let full: Vec<_> = HAM_TABS.iter().filter(|t| ham_header(t.0) == "header").map(|t| t.0).collect();
    assert_eq!(full, ["Operate", "Contest"]);
    for size in [egui::vec2(1400.0, 860.0), egui::vec2(390.0, 800.0)] {
        for (tab, call, arm) in [("Operate", true, true), ("Log", true, false), ("Map", false, false), ("Antenna", false, false)] {
            let mut app = new_app();
            (app.s.workspace, app.s.ham_tab) = (Workspace::Ham, tab.into());
            app.mobile.tab = crate::widgets::phone_bar::PhoneTab::More;
            let mut h = harness(app);
            h.set_size(size);
            h.run_steps(4);
            let has = |l: &str| h.query_all_by_label(l).next().is_some();
            assert_eq!((has("Callsign"), has("Arm TX")), (call, arm), "{tab} at {size:?}");
            assert!(!has("Station setup"), "{tab}: no window by itself");
        }
    }
}

/// On the phone the ham header scrolls with the page, but what stops a transmission stays on the screen.
#[test]
fn halt_tx_does_not_scroll_away_on_the_phone_while_armed() {
    for tab in ["Operate", "Log", "Map"] {
        let mut app = new_app();
        (app.s.workspace, app.s.ham_tab) = (Workspace::Ham, "Operate".into());
        app.mobile.tab = crate::widgets::phone_bar::PhoneTab::More;
        let mut h = harness(app);
        h.set_size(egui::vec2(390.0, 800.0));
        h.run_steps(4);
        h.get_by_label("Arm TX").click();
        h.run_steps(3);
        h.state_mut().0.s.ham_tab = tab.into();
        h.run_steps(3);
        h.hover_at(egui::pos2(195.0, 600.0));
        for _ in 0..10 {
            h.event(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -400.0), modifiers: Default::default(), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel });
            h.run_steps(3);
        }
        for label in ["Halt TX", "ARMED: click to disarm"] {
            let all: Vec<_> = h.query_all_by_label(label).map(|n| n.rect()).collect();
            assert!(all.len() == 1 && all[0].top() > 100.0 && all[0].bottom() < 700.0, "{tab}: {label} at {all:?}");
        }
        h.get_by_label("Halt TX").click();
        h.run_steps(3);
        assert!(h.query_by_label("ARMED: click to disarm").is_none());
    }
}

/// The FT8 station goes on while another page is on the screen: every page says so and stops it.
#[test]
fn an_armed_transmitter_is_on_every_page() {
    use crate::widgets::phone_bar::PhoneTab;
    for size in [egui::vec2(1400.0, 860.0), egui::vec2(390.0, 800.0)] {
        for page in [Workspace::Rx, Workspace::Tx, Workspace::Scan] {
            let mut app = new_app();
            (app.s.workspace, app.s.ham_tab, app.mobile.tab) = (Workspace::Ham, "Operate".into(), PhoneTab::More);
            let mut h = harness(app);
            h.set_size(size);
            h.run_steps(4);
            h.get_by_label("Arm TX").click();
            h.run_steps(3);
            assert_eq!(h.query_all_by_label("Halt TX").count(), 1, "one button on the Ham page");
            h.state_mut().0.s.workspace = page;
            h.run_steps(3);
            let bar = h.get_by_label_contains("ARMED: FT8 to dummy load").rect();
            assert!(bar.bottom() < size.y && bar.right() <= size.x, "{page:?} at {size:?}: {bar:?}");
            h.get_by_label("Halt TX").click();
            h.run_steps(3);
            assert!(h.query_by_label_contains("ARMED").is_none() && h.query_by_label("Halt TX").is_none(), "{page:?} at {size:?}");
            h.state_mut().0.s.workspace = Workspace::Ham;
            h.run_steps(3);
            assert!(h.query_by_label("Arm TX").is_some(), "disarmed");
        }
    }
}
