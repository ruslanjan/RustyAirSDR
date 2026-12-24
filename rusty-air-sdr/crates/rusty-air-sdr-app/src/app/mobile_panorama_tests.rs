// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The Panorama tab of the Scan page in the phone layout.

use super::*;

/// The rect of the first node named `label` that is laid out (a control
/// labelled by a name has the same label; a node clipped away has no rect).
use egui_kittest::kittest::NodeT as _;

fn shown(h: &Harness<'_, (RustyAirSdrApp, eframe::Frame)>, label: &str) -> Option<egui::Rect> {
    let n = h.get_all_by_label(label).find(|n| n.accesskit_node().bounding_box().is_some());
    n.map(|n| n.rect())
}

#[test]
fn panorama_fits_a_phone_with_finger_sized_controls() {
    let mut app = new_app();
    app.s.workspace = Workspace::Scan;
    app.s.scan_tab = "Panorama".into();
    let mut h = harness(app, PHONE);
    h.run();
    for label in ["Start panorama", "Reset", "Around tuned"] {
        let r = h.get_by_label(label).rect();
        assert!(r.height() >= 44.0 && r.left() >= 0.0 && r.right() <= PHONE.x + 0.5 && r.bottom() <= PHONE.y, "{label}: {r:?}");
    }
    let r = h.get_by_label("Full device range").rect();
    assert!(r.right() <= PHONE.x + 0.5, "Full device range inside the screen: {r:?}");
    // the options start folded on a phone
    assert!(h.query_by_label("Walk strategy").is_none());
    h.get_by_label("Options").click();
    h.run();
    let tabs = h.get_by_label("Spectrum").rect().top();
    // SigDigger's options, each inside the screen and reachable above the bottom tabs
    for label in ["Sample rate", "Settling time", "Relative BW", "Walk strategy", "Partitioning", "Resolution", "Dwell", "LNB / converter", "Device gains", "Radio AGC", "Export as…", "Palette", "Band plan", "Levels…"] {
        for _ in 0..12 {
            // the name (a control labelled by it has the same label)
            if shown(&h, label).is_some_and(|r| r.bottom() <= tabs) {
                break;
            }
            h.event(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -120.0),
                phase: TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Default::default(),
            });
            h.run();
        }
        let r = shown(&h, label).unwrap_or_else(|| panic!("{label}: not on the page"));
        assert!(r.left() >= 0.0 && r.right() <= PHONE.x + 0.5 && r.bottom() <= tabs, "{label}: inside the screen: {r:?}");
    }
    // the controls of the rows are inside the screen too (sliders with their values)
    for n in h.get_all_by_role(egui::accesskit::Role::Slider) {
        assert!(n.rect().right() <= PHONE.x + 0.5, "slider {:?}", n.rect());
    }
    for n in h.get_all_by_role(egui::accesskit::Role::ComboBox) {
        let r = n.rect();
        assert!(r.right() <= PHONE.x + 0.5 && r.height() >= 44.0, "combo box finger sized and inside: {r:?}");
    }
}

#[test]
fn the_note_on_a_wide_relative_bw_fits_a_phone() {
    let mut app = new_app();
    app.s.workspace = Workspace::Scan;
    app.s.scan_tab = "Panorama".into();
    let mut h = harness(app, PHONE);
    h.run();
    h.get_by_label("Options").click();
    h.run();
    assert!(h.query_by_label_contains("dark stripes can show").is_none(), "not at the radio's own part");
    let slider = h.get_all_by_role(egui::accesskit::Role::Slider).find(|n| n.rect().height() > 0.0 && n.accesskit_node().numeric_value() == Some(25.0));
    slider.expect("the Relative BW slider").focus();
    h.run();
    for _ in 0..13 {
        h.key_press(egui::Key::ArrowRight);
        h.run();
    }
    let r = h.get_by_label_contains("dark stripes can show").rect();
    assert!(r.left() >= 0.0 && r.right() <= PHONE.x + 0.5 && r.width() > 150.0, "inside the screen, not squeezed: {r:?}");
}
