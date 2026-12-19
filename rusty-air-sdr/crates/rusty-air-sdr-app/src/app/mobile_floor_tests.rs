// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The Floor slider beside the spectrum in the phone layout.

use super::{PHONE, Rig};
use egui::vec2;

#[test]
fn the_floor_slider_beside_the_spectrum_lifts_and_hides_the_noise() {
    let mut r = Rig::new();
    let s = r.app.geom.floor_slider.unwrap();
    assert!(s.right() <= PHONE.x + 0.5 && s.height() >= 80.0, "inside the screen, long enough for a finger: {s:?}");
    let (bottom0, _) = r.app.spectrum.shown_range().unwrap();
    // the handle is in the middle (0 dB); a drag up a quarter lifts the noise
    r.drag(s.center(), s.center() - vec2(0.0, s.height() / 4.0));
    let lift = r.app.s.waterfall.floor_lift();
    assert!(r.app.s.auto_range && lift > 4.0, "lifted with the automatic levels still on: {lift}");
    r.run(vec![]);
    let (bottom1, _) = r.app.spectrum.shown_range().unwrap();
    assert!(bottom1 < bottom0 - 2.0, "more room under the noise: {bottom0} -> {bottom1}");
    // down past the middle: the noise goes under the bottom of the picture
    let s = r.app.geom.floor_slider.unwrap();
    r.drag(s.center() - vec2(0.0, s.height() / 4.0), s.center() + vec2(0.0, s.height() * 0.45));
    assert!(r.app.s.waterfall.floor_lift() < -8.0, "{}", r.app.s.waterfall.floor_lift());
    // without automatic levels the slider does nothing (Min sets the bottom)
    r.app.s.auto_range = false;
    r.run(vec![]);
    let before = r.app.s.waterfall;
    let s = r.app.geom.floor_slider.unwrap();
    r.drag(s.center(), s.center() - vec2(0.0, s.height() / 3.0));
    assert_eq!(r.app.s.waterfall, before);
}
