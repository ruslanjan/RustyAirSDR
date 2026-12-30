// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The width of the channel on the phone's Spectrum tab: beside the plot that shows it.

use super::*;
use egui::accesskit::Role;
use rusty_air_sdr_modes::registry;

#[path = "mobile_handle_tests.rs"]
mod edges;

const SIZES: [egui::Vec2; 4] = [vec2(320.0, 568.0), PHONE, vec2(568.0, 320.0), vec2(844.0, 390.0)];

/// A phone that runs `mode`, with the settings of its receiver.
fn phone(mode: &'static str, sets: &[(&str, &str)], size: egui::Vec2) -> Harness<'static, State> {
    let mut app = new_app();
    app.s.mode = ModeId(mode);
    let mut rx = registry::receiver(ModeId(mode)).unwrap();
    for (k, v) in sets {
        rx.set_param(k, v).unwrap();
    }
    app.snap = Arc::new(Snapshot {
        running: true,
        center: 100e6,
        sample_rate: 2.4e6,
        mode: Some(ModeId(mode)),
        spectrum: vec![-95.0; 4096],
        params: rx.params(),
        ..Snapshot::default()
    });
    let mut h = harness(app, size);
    h.run();
    h.run();
    assert!(h.state().0.mobile.on && h.state().0.mobile.tab == PhoneTab::Spectrum);
    h
}

fn slider(h: &Harness<'static, State>, name: &str) -> Option<egui::Rect> {
    h.query_by(|x| x.role() == Role::Slider && x.label().is_some_and(|l| l == name)).map(|n| n.rect())
}

/// The slider is finger sized, on the screen and not over the plots, which still have their height (320 points on the
/// side have no room for a waterfall, with this control or without it).
fn beside_the_plot(h: &Harness<'static, State>, r: egui::Rect, size: egui::Vec2) {
    let g = &h.state().0.geom;
    let (spectrum, waterfall) = (g.spectrum.unwrap(), g.waterfall.unwrap());
    let screen = egui::Rect::from_min_size(Pos2::ZERO, size);
    assert!(screen.contains_rect(r) && r.height() >= 44.0 && r.width() >= 60.0, "{size:?}: {r:?}");
    assert!(!spectrum.union(waterfall).intersects(r), "{size:?}: {r:?} covers the plot {spectrum:?} {waterfall:?}");
    assert!(spectrum.height() >= 60.0 && (size.y < 380.0 || waterfall.height() >= 30.0), "{size:?}: {spectrum:?} {waterfall:?}");
}

#[test]
fn voice_filter_presets_and_morse_show_only_their_own_controls() {
    let mut h = phone("lsb", &[], PHONE);
    h.get_by_label("Filter 2.80 kHz").click();
    h.run();
    assert_eq!(h.state().0.mobile.tab, PhoneTab::Results);
    assert!(h.query_by_label("CW pitch (Hz)").is_none());
    let narrow = h.get_by_label("Narrow");
    assert!(narrow.rect().height() >= 44.0 && narrow.rect().right() <= PHONE.x);
    narrow.click();
    h.run();
    assert_eq!(h.state().0.channel_band(), (-2450.0, -350.0));
    h.get_by_label("CW").click();
    h.run();
    assert_eq!(h.state().0.channel_band(), (-250.0, 250.0));
    assert!(slider(&h, "CW pitch (Hz)").is_some());
    assert!(h.query_by_label("Narrow").is_none());
}

#[test]
fn zoom_to_filter_and_fine_tune_keep_the_manual_step() {
    let mut h = phone("usb", &[], PHONE);
    h.state_mut().0.s.tune_step = 5_000.0;
    h.get_by_label("Zoom to filter").click();
    h.run();
    let view = h.state().0.geom.view.unwrap();
    assert!((view.center - 100_001_600.0).abs() < 1.0 && (view.rate - 11_200.0).abs() < 1.0);
    h.get_by_label("+10 Hz").click();
    h.run();
    assert_eq!(h.state().0.s.offset, 10.0);
    assert_eq!(h.state().0.s.tune_step, 5_000.0);
}

#[test]
fn the_width_is_beside_the_spectrum_on_the_phone() {
    for size in SIZES {
        for mode in ["am", "nfm"] {
            let h = phone(mode, &[], size);
            beside_the_plot(&h, slider(&h, "Bandwidth (kHz)").unwrap_or_else(|| panic!("{size:?} {mode}: no width; {:?} {:?}", h.state().0.geom.spectrum, h.state().0.geom.waterfall)), size);
        }
        // both cuts of a sideband, or one of them and a list for the other
        let mut h = phone("usb", &[], size);
        if slider(&h, "Low cut (Hz)").is_none() {
            assert!(size != PHONE, "{size:?}: room for both");
            beside_the_plot(&h, slider(&h, "High cut (Hz)").unwrap_or_else(|| panic!("{size:?}: no cut")), size);
            let at = h.get_by(|n| n.role() == Role::ComboBox && n.label().is_some_and(|l| l == "High cut (Hz)")).rect().center();
            tap(&mut h, at);
            h.get_by(|n| n.role() == Role::Button && n.label().is_some_and(|l| l == "Low cut (Hz)")).click();
            h.run();
            beside_the_plot(&h, slider(&h, "Low cut (Hz)").unwrap_or_else(|| panic!("{size:?}: no other cut")), size);
        } else {
            beside_the_plot(&h, slider(&h, "Low cut (Hz)").unwrap(), size);
            beside_the_plot(&h, slider(&h, "High cut (Hz)").unwrap(), size);
        }
    }
}

fn tap(h: &mut Harness<'static, State>, p: Pos2) {
    h.event(Event::PointerMoved(p));
    for pressed in [true, false] {
        h.event(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Default::default() });
    }
    h.run();
}

/// An error takes a part of a short screen: there the control gives way before the plot does.
#[test]
fn the_width_does_not_push_the_plot_away() {
    for (size, there) in [(PHONE, true), (vec2(320.0, 640.0), true), (vec2(320.0, 568.0), false)] {
        let mut h = phone("am", &[], size);
        Arc::make_mut(&mut h.state_mut().0.snap).error = Some("audio: the audio device is not available.".into());
        h.run();
        h.run();
        let r = slider(&h, "Bandwidth (kHz)");
        assert_eq!(r.is_some(), there, "{size:?}");
        if let Some(r) = r {
            beside_the_plot(&h, r, size);
        }
    }
}

#[test]
fn only_the_width_that_the_receiver_uses_is_there() {
    let h = phone("usb", &[("detector", "CW")], PHONE);
    assert!(h.query_by_label("CW filter (Hz)").is_some() && h.query_by_label("250").is_some());
    assert!(h.query_by_label("High cut (Hz)").is_none());
    // no other mode has a control there: the plot goes down to the tabs
    let bottom = |mode| phone(mode, &[], PHONE).state().0.geom.waterfall.unwrap().bottom();
    assert_eq!(bottom("fm"), bottom("am"));
    assert!(bottom("dmr") == bottom("dvb") && bottom("dmr") > bottom("am") + 44.0);
}

/// A finger on the slider: the setting goes out in each frame, and the marker is on the screen.
#[test]
fn a_finger_on_the_width_changes_it_at_once() {
    let mut h = phone("nfm", &[], PHONE);
    let r = slider(&h, "Bandwidth (kHz)").unwrap();
    let value = |h: &Harness<'static, State>| h.state().0.s.params.get("nfm").and_then(|p| p.get("bandwidth_khz")).cloned();
    let at = |k: f32| pos2(egui::lerp(r.left()..=r.right(), k), r.center().y);
    h.event(Event::PointerMoved(at(0.5)));
    h.event(Event::PointerButton { pos: at(0.5), button: PointerButton::Primary, pressed: true, modifiers: Default::default() });
    h.step();
    let mut last = value(&h);
    for k in 1..=5 {
        h.event(Event::PointerMoved(at(0.5 + 0.05 * k as f32)));
        h.step();
        let now = value(&h);
        assert!(now.is_some() && now != last, "{now:?} after {last:?}");
        last = now;
    }
    h.event(Event::PointerButton { pos: at(0.75), button: PointerButton::Primary, pressed: false, modifiers: Default::default() });
    h.step();
    assert_eq!(value(&h), last);
}

/// Where there is room for one cut, it is the one that a handle moves; and the note with the value is beside the handle.
#[test]
fn the_row_shows_the_cut_whose_handle_is_dragged() {
    use crate::app::central::Axis;
    use crate::channel_edges::Side;
    for size in SIZES {
        for zoom in [64.0, 128.0] {
            let mut h = phone("usb", &[], size);
            h.state_mut().0.s.zoom = zoom;
            h.run();
            for (side, name, dx) in [(Side::Low, "Low cut (Hz)", 12.0), (Side::High, "High cut (Hz)", -8.0)] {
                let app = &h.state().0;
                let g = app.geom;
                let axis = Axis { view: g.view.unwrap(), x0: g.x.0, x1: g.x.1 };
                let all = app.edge_handles(g.spectrum.unwrap(), app.band(), axis);
                let c = all.iter().find(|x| x.0 == side).unwrap_or_else(|| panic!("{size:?} {zoom} {side:?}: no handle")).2;
                h.event(Event::PointerMoved(c));
                h.event(Event::PointerButton { pos: c, button: PointerButton::Primary, pressed: true, modifiers: Default::default() });
                h.step();
                h.event(Event::PointerMoved(c + vec2(dx, 0.0)));
                h.step();
                h.step();
                assert!(slider(&h, name).is_some(), "{size:?}: {name} is not in the row");
                let app = &h.state().0;
                let c = app.edge_handles(app.geom.spectrum.unwrap(), app.band(), axis).into_iter().find(|x| x.0 == side).unwrap().2;
                let held = egui::Rect::from_center_size(c, vec2(15.0, 32.0));
                let note = app.extras.edges.note.get().unwrap();
                assert!(!note.intersects(held), "{size:?} {zoom} {side:?}: the note {note:?} is over {held:?}");
                assert!(app.geom.spectrum.unwrap().expand(0.5).contains_rect(note), "{size:?}: {note:?}");
                h.event(Event::PointerButton { pos: c, button: PointerButton::Primary, pressed: false, modifiers: Default::default() });
                h.step();
                h.step();
                // it stays after the drag
                assert!(slider(&h, name).is_some(), "{size:?}: {name}");
            }
        }
    }
}

/// On its side: the name of the setting and the slider are at the same height.
#[test]
fn the_name_is_level_with_its_slider() {
    let h = phone("am", &[], vec2(844.0, 390.0));
    let name = h.get_by(|n| n.role() == Role::Label && n.value().is_some_and(|l| l == "Bandwidth (kHz)")).rect();
    let y = slider(&h, "Bandwidth (kHz)").unwrap().center().y;
    assert!((name.center().y - y).abs() < 1.5, "{name:?} beside {y}");
    let all = h.get_by_label("All").rect();
    assert!((all.center().y - y).abs() < 1.5, "{all:?} beside {y}");
}

#[test]
fn the_span_label_leaves_the_zoom_buttons_clear() {
    for size in [SIZES[0], PHONE] {
        let h = phone("fm", &[], size);
        let all = h.get_by_label("All").rect();
        let span = h.query_by(|n| n.role() == Role::Label && n.value().is_some_and(|v| v.starts_with("BW "))).map(|node| node.rect());
        if size == PHONE {
            assert!(span.is_some(), "zoom button {all:?}");
        }
        if let Some(r) = span {
            assert!(r.left() >= all.right(), "{size:?}: {r:?} overlaps {all:?}");
        }
    }
}
