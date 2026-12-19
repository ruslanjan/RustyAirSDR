// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Phone layout tests of Scan and Identify: the buttons beside the spectrum and the Sweep range page at 390 x 800.

use super::*;
use egui_kittest::kittest::{NodeT, Queryable};

/// Scan and Identify beside the spectrum on the phone: finger sized, on the screen, off while the receiver is stopped
/// (they look at the samples that come in), and a tap asks the Signal identifier, whose sheet opens.
#[test]
fn scan_and_identify_on_the_phone_spectrum() {
    let mut h = harness(new_app(), PHONE);
    h.run();
    for label in ["Scan", "Identify"] {
        let n = h.get_by_label(label);
        assert!(n.accesskit_node().is_disabled(), "{label} is off while stopped");
        let r = n.rect();
        assert!(r.right() <= PHONE.x + 0.5 && r.height() >= 34.0, "{label}: {r:?}");
    }
    // as if the receiver ran: Scan asks for every signal of the capture and opens the identifier's sheet
    std::sync::Arc::make_mut(&mut h.state_mut().0.snap).running = true;
    h.run();
    h.get_by_label("Scan").click();
    h.step();
    assert!(h.state().0.open_set().contains("wide_identify"));
    h.run();
    assert!(h.query_by_label_contains("Scanning the signals of the capture").is_some());
}

/// Sweep range on the phone (More > Scan): the buttons, the range and the preset are stacked and inside the screen,
/// the hits of the simulated radio are a compact list of finger-sized rows, a tap selects a row (it does not tune),
/// and the detail's Tune stops the sweep and tunes to it.
#[test]
fn sweep_range_on_the_phone() {
    use crate::settings::SourceType;
    use std::time::{Duration, Instant};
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
    h.get_all_by_label("Start").next().unwrap().click_accesskit();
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
    for (l, r) in &found {
        assert!(r.height() >= 40.0 && r.right() <= PHONE.x + 0.5, "{l}: {r:?}");
    }
    let centre_before = h.state().0.s.center;
    let first = found[0].0.clone();
    h.get_by_label(&first).click_accesskit();
    h.step();
    h.step();
    assert!(h.query_by_label("Remove").is_some(), "the detail of the selected row");
    assert_eq!(h.state().0.s.center, centre_before, "a tap selects, it does not tune");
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
