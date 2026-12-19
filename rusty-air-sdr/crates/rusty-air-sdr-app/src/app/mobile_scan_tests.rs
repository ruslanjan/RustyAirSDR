// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The Sweep page on the phone: "name new signals" names the channels, and
//! "Name" (name again) is finger sized and reachable in the list.

use super::*;
use crate::settings::{SourceType, Workspace};
use egui_kittest::kittest::NodeT;
use std::time::{Duration, Instant};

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
    app.s.scan_tab = "Sweep".into();
    app.spawn_engine(true);
    let mut h = harness(app, PHONE);
    // the receiver runs first (a runner without a sound card shows its error line above the page)
    assert!(wait(&mut h, 20, |h| h.state().0.snap.running), "the receiver did not start");
    h.run();
    h.state_mut().0.panels.iter_mut().find(|p| p.id() == "scan_fastscan").unwrap().load(r#"{"profile":{"name":"Custom","bands":"400-402","min_dur_s":0.0},"identify":true}"#);
    h.run();
    // by its node, not its place: a status line (no sound card on a CI runner) can move the page between frames
    h.get_by_label("Start fast scan").click_accesskit();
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
