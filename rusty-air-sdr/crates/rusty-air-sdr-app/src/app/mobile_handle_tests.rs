// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! A finger on the handles beside the channel: the filter gets wider or narrower.

use super::*;
use crate::app::central::Axis;
use crate::app::plot_touch::marker::{GRAB_X, Grab};
use crate::channel_edges::Side;
use crate::format::channel_band;

/// `mode` on 100.02 MHz with the settings of its receiver, the view 2.4 MHz / `zoom` wide.
fn rig(mode: &'static str, sets: &[(&str, &str)], zoom: f32) -> Rig {
    let mut r = Rig::new();
    r.app.s.mode = ModeId(mode);
    let mut rx = registry::receiver(ModeId(mode)).unwrap();
    for (k, v) in sets {
        rx.set_param(k, v).unwrap();
    }
    let snap = Arc::make_mut(&mut r.app.snap);
    (snap.mode, snap.params) = (Some(ModeId(mode)), rx.params());
    snap.listening_offset = rx.listening_offset();
    (r.app.s.zoom, r.app.s.offset, r.app.s.tune_step) = (zoom, 20_000.0, 100.0);
    r.run(vec![]);
    r.run(vec![]);
    r
}

#[test]
fn shortwave_edges_and_drag_follow_decoder_pitch_without_changing_the_dial() {
    use crate::channel_edges::value_at;
    for (demod, side, sign) in [("usb", Side::High, 1.0), ("lsb", Side::Low, -1.0)] {
        let r = rig("shortwave", &[("demod", demod), ("channel", "500"), ("rtty", "true")], 64.0);
        let at = 500.0 - sign * 1500.0;
        let (lo, hi) = r.app.channel_band();
        assert_eq!(if sign > 0.0 { hi } else { lo }, at + sign * 2900.0);
        let edge = value_at(ModeId("shortwave"), &r.app.channel_params(), side, at + sign * 2400.0);
        assert_eq!(edge, Some(("bandwidth".into(), "2200".into())));
        assert_eq!(r.app.snap.params.iter().find(|p| p.key == "channel").unwrap().value, "500");
    }
}

/// The engine has the settings of the app now.
fn answer(r: &mut Rig) {
    let mode = r.app.s.mode;
    let mut rx = registry::receiver(mode).unwrap();
    for (k, v) in r.app.s.params.get(mode.0).into_iter().flatten() {
        rx.set_param(k, v).unwrap();
    }
    Arc::make_mut(&mut r.app.snap).params = rx.params();
}

fn handles(r: &Rig) -> Vec<(Side, egui::Rect, Pos2)> {
    let (view, x) = (r.view(), r.app.geom.x);
    r.app.edge_handles(r.app.geom.spectrum.unwrap(), r.app.band(), Axis { view, x0: x.0, x1: x.1 })
}

fn handle(r: &Rig, side: Side) -> Pos2 {
    handles(r).into_iter().find(|h| h.0 == side).unwrap_or_else(|| panic!("no handle {side:?}")).1.center()
}

fn hz(r: &Rig, points: f32) -> f64 {
    let (v, x) = (r.view(), r.app.geom.x);
    f64::from(points) * v.rate / f64::from(x.1 - x.0)
}

fn value(r: &Rig, key: &str) -> f64 {
    r.app.s.params[r.app.s.mode.0][key].parse().unwrap()
}

/// At the side of the plot, moving a handle onto the channel line would make a touch there tune instead.
#[test]
fn a_handle_at_the_side_is_still_a_place_to_take_the_filter() {
    for side in [Side::Low, Side::High] {
        for distance in [20.0, 50.0] {
            let mut r = rig("nfm", &[("bandwidth_khz", "8")], 16.0);
            let (left, right) = r.app.geom.x;
            let x = if side == Side::High { right - distance } else { left + distance };
            r.app.s.offset = hz(&r, x - (left + right) / 2.0);
            r.run(vec![]);
            let all = handles(&r);
            let target = all.iter().find(|h| h.0 == side);
            if distance < GRAB_X {
                assert!(target.is_none(), "{side:?}: no room beside the channel {target:?}");
                continue;
            }
            let &(_, place, c) = target.expect("enough room beside the channel");
            assert!(place.contains(c) && r.app.geom.spectrum.unwrap().contains_rect(place));
            r.finger(TouchPhase::Start, c);
            assert_eq!((r.app.mobile.grab, r.app.extras.edges.held()), (Grab::Edge, Some(side)));
        }
    }
}

/// On Results the receiver can answer before the Spectrum tab draws the next marker.
#[test]
fn changing_or_resetting_the_width_on_results_supersedes_the_old_marker() {
    for (preset, answered) in [(true, false), (true, true), (false, false), (false, true)] {
        let mut r = rig("nfm", &[], 16.0);
        r.app.mobile.tab = PhoneTab::Results;
        r.app.set_param("bandwidth_khz".into(), "8.3".into());
        if answered {
            answer(&mut r);
            r.run(vec![]);
        }
        if preset {
            r.app.set_param("width".into(), "25 kHz".into());
        } else {
            r.app.reset_mode();
        }
        answer(&mut r);
        r.app.mobile.tab = PhoneTab::Spectrum;
        r.run(vec![]);
        let (lo, hi) = r.app.channel_band();
        assert_eq!(hi - lo, if preset { 25_000.0 } else { 12_500.0 });
    }
}

#[test]
fn a_quick_handle_drag_counts_movement_in_the_release_frame() {
    let mut r = rig("am", &[], 64.0);
    let (view, from) = (r.view(), handle(&r, Side::High));
    let to = from + vec2(18.0, 0.0);
    r.finger(TouchPhase::Start, from);
    r.run(vec![
        Rig::touch(1, TouchPhase::Move, to),
        Event::PointerMoved(to),
        Rig::touch(1, TouchPhase::End, to),
        Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Default::default() },
        Event::PointerGone,
    ]);
    assert!((r.app.channel_band().1 - 5000.0 - hz(&r, 18.0)).abs() <= 51.0);
    assert_eq!((r.app.s.offset, r.view()), (20_000.0, view));
    assert_eq!((r.app.mobile.grab, r.app.extras.edges.held()), (Grab::None, None));
}

#[test]
fn a_finger_on_a_handle_moves_the_edge_and_nothing_else() {
    for (mode, side, dx, key, was, unit) in [
        ("am", Side::High, 25.0, "bandwidth_khz", 10_000.0, 1e3),
        ("am", Side::Low, 25.0, "bandwidth_khz", 10_000.0, 1e3),
        ("nfm", Side::Low, -20.0, "bandwidth_khz", 12_500.0, 1e3),
        ("usb", Side::High, 20.0, "high_cut_hz", 3_000.0, 1.0),
        ("lsb", Side::Low, -20.0, "high_cut_hz", 3_000.0, 1.0),
    ] {
        let mut r = rig(mode, &[], 64.0);
        let (view, a) = (r.view(), handle(&r, side));
        r.finger(TouchPhase::Start, a);
        assert_eq!((r.app.mobile.grab, r.app.extras.edges.held()), (Grab::Edge, Some(side)), "{mode}: held at once");
        let mut last = None;
        for k in 1..=5 {
            r.finger(TouchPhase::Move, a + vec2(dx * k as f32 / 5.0, 5.0));
            if k >= 2 {
                let now = value(&r, key);
                assert!(last != Some(now), "{mode}: live");
                last = Some(now);
                // the marker goes with the finger before the engine answers
                let (lo, hi) = r.app.channel_band();
                assert!((hi - lo - (channel_width(mode, key, now * unit))).abs() < 1.0, "{mode}: {lo} {hi} for {now}");
            }
        }
        r.finger(TouchPhase::End, a + vec2(dx, 5.0));
        answer(&mut r);
        r.run(vec![]);
        let k = if key == "bandwidth_khz" { 2.0 } else { 1.0 };
        let want = was + k * hz(&r, dx) * side.sign();
        assert!((value(&r, key) * unit - want).abs() <= 51.0, "{mode}: {} for {want}", value(&r, key));
        assert_eq!((r.app.s.offset, r.app.s.center, r.view()), (20_000.0, 100e6, view), "{mode}");
        assert_eq!((r.app.mobile.grab, r.app.extras.edges.held()), (Grab::None, None), "{mode}: let go");
    }
}

/// The width of the marker for a value of `key` in Hz, with the other cut as it is at the start.
fn channel_width(mode: &str, key: &str, hz: f64) -> f64 {
    assert!(mode.ends_with("sb") == (key == "high_cut_hz"));
    if key == "high_cut_hz" { hz - 200.0 } else { hz }
}

#[test]
fn the_handles_leave_the_marker_and_the_view_free() {
    let mut r = rig("am", &[], 64.0);
    // 2 points inside the marker's place it is the marker, on the spectrum too
    let line = pos2(r.x(100.02e6), handle(&r, Side::High).y);
    r.finger(TouchPhase::Start, line + vec2(GRAB_X - 2.0, 0.0));
    assert!(matches!(r.app.mobile.grab, Grab::Marker(_)));
    r.finger(TouchPhase::End, line);
    r.run(vec![]);
    r.app.s.offset = 20_000.0;
    r.run(vec![]);
    // above and below a handle, and on the waterfall, the finger moves the view
    let h = handles(&r)[1].1;
    for p in [pos2(h.center().x, h.top() - 3.0), pos2(h.center().x, h.bottom() + 3.0), pos2(h.center().x, r.app.geom.waterfall.unwrap().center().y)] {
        let before = r.view().center;
        r.drag(p, p + vec2(-30.0, 0.0));
        // the first points do not count: they could be a tap
        assert!((r.view().center - before - hz(&r, 30.0)).abs() < hz(&r, 8.0), "{p:?}");
        r.drag(p, p + vec2(30.0, 0.0));
    }
    assert!(r.app.s.params.is_empty() && r.app.s.offset == 20_000.0);
    // a tap on a handle tunes there
    let p = handle(&r, Side::High);
    let f = 20_000.0 + hz(&r, p.x - r.x(100.02e6));
    r.tap(p);
    assert!((r.app.s.offset - f).abs() < 200.0, "{} for {f}", r.app.s.offset);
}

#[test]
fn a_narrow_filter_has_handles_away_from_the_line_and_a_line_has_none() {
    let mut r = rig("am", &[("bandwidth_khz", "2")], 64.0);
    let (line, w) = (r.x(100.02e6), 2_000.0 / hz(&r, 1.0));
    assert!((10.0..20.0).contains(&w), "{w}");
    let all = handles(&r);
    assert_eq!(all.len(), 2);
    assert!(all[0].1.right() <= line - GRAB_X && all[1].1.left() >= line + GRAB_X);
    // the edge goes with the finger, from where it was
    let a = handle(&r, Side::High);
    r.drag(a, a + vec2(40.0, 0.0));
    let want = 2_000.0 + 2.0 * hz(&r, 40.0);
    assert!((1e3 * value(&r, "bandwidth_khz") - want).abs() <= 51.0, "{}", value(&r, "bandwidth_khz"));
    // the whole band: the filter is a line, and a finger beside it moves the view
    let r = rig("am", &[], 2.0);
    assert!(handles(&r).is_empty());
    // no width to change, the identify tool, and an edge that is not on the screen
    assert!(handles(&rig("dmr", &[], 4.0)).is_empty());
    assert_eq!(handles(&rig("fm", &[], 4.0)).len(), 2);
    let mut r = rig("usb", &[], 64.0);
    r.app.identify_tool = true;
    assert!(handles(&r).is_empty());
    let mut r = rig("am", &[], 64.0);
    r.app.view_pan = 60_000.0;
    r.run(vec![]);
    assert!(handles(&r).is_empty());
}

/// The narrowest voice filter is 5 points wide here: after the drag that made it so, its handles are still there.
#[test]
fn the_handles_stay_after_a_drag_that_makes_the_filter_narrow() {
    for (mode, side, key) in [("usb", Side::High, "high_cut_hz"), ("lsb", Side::Low, "high_cut_hz"), ("am", Side::High, "bandwidth_khz")] {
        let mut r = rig(mode, &[], 64.0);
        let a = handle(&r, side);
        let far = -200.0 * side.sign() as f32;
        r.drag(a, a + vec2(far, 0.0));
        answer(&mut r);
        r.run(vec![]);
        let (lo, hi) = r.app.channel_band();
        let narrow = (hi - lo) / hz(&r, 1.0);
        assert!(narrow < if mode == "am" { 1.0 } else { 14.0 }, "{mode}: {narrow}");
        assert_eq!(handles(&r).len(), 2, "{mode}");
        // and the next drag there makes it wider again
        let (view, was) = (r.view(), value(&r, key));
        let a = handle(&r, side);
        r.drag(a, a + vec2(30.0 * side.sign() as f32, 0.0));
        assert!(value(&r, key) > was, "{mode}: {} after {was}", value(&r, key));
        assert_eq!((r.app.s.offset, r.view()), (20_000.0, view), "{mode}");
    }
}

/// A finger on the line of a sideband has the channel, and not the low cut that is beside it.
#[test]
fn the_line_of_a_sideband_is_the_fingers_marker() {
    for mode in ["usb", "lsb"] {
        for dx in [-15.0, 0.0, 4.0, 15.0] {
            let mut r = rig(mode, &[], 32.0);
            let a = pos2(r.x(100.02e6) + dx, handle(&r, Side::High).y);
            r.finger(TouchPhase::Start, a);
            assert!(matches!(r.app.mobile.grab, Grab::Marker(_)), "{mode} {dx}");
            r.finger(TouchPhase::Move, a + vec2(40.0, 0.0));
            r.finger(TouchPhase::End, a + vec2(40.0, 0.0));
            assert!(r.app.s.params.is_empty() && r.app.s.offset > 20_000.0, "{mode} {dx}");
        }
    }
}

#[test]
fn a_second_finger_lets_the_edge_go() {
    let mut r = rig("am", &[], 64.0);
    let a = handle(&r, Side::High);
    r.finger(TouchPhase::Start, a);
    r.finger(TouchPhase::Move, a + vec2(20.0, 0.0));
    let had = value(&r, "bandwidth_khz");
    r.run(vec![Rig::touch(2, TouchPhase::Start, a + vec2(-100.0, 0.0))]);
    for k in 1..=4 {
        r.run(vec![Rig::touch(2, TouchPhase::Move, a + vec2(-100.0 - 10.0 * k as f32, 0.0))]);
    }
    assert!(r.app.s.zoom > 66.0, "a pinch: {}", r.app.s.zoom);
    assert_eq!((r.app.mobile.grab, r.app.extras.edges.held()), (Grab::View, None));
    r.run(vec![Rig::touch(2, TouchPhase::End, a + vec2(-140.0, 0.0))]);
    r.finger(TouchPhase::Move, a + vec2(60.0, 0.0));
    r.finger(TouchPhase::End, a + vec2(60.0, 0.0));
    assert_eq!((value(&r, "bandwidth_khz"), r.app.s.offset), (had, 20_000.0));
}

/// The system takes the touch away (a call comes in): no end of it, only the pointer goes.
#[test]
fn a_touch_that_is_taken_away_lets_the_edge_go() {
    let mut r = rig("am", &[], 64.0);
    let a = handle(&r, Side::High);
    r.finger(TouchPhase::Start, a);
    r.finger(TouchPhase::Move, a + vec2(20.0, 0.0));
    let had = value(&r, "bandwidth_khz");
    r.run(vec![Rig::touch(1, TouchPhase::Cancel, a), Event::PointerGone]);
    r.run(vec![]);
    assert_eq!((r.app.mobile.grab, r.app.extras.edges.held(), value(&r, "bandwidth_khz")), (Grab::None, None, had));
}

/// A finger can move the view outside the handles, also in desktop layout.
#[test]
fn desktop_touch_away_from_the_handle_leaves_the_filter_unchanged() {
    let mut r = rig("am", &[], 64.0);
    r.app.s.prefs.phone = crate::prefs::PhoneLayout::Off;
    r.run(vec![]);
    r.run(vec![]);
    assert!(!r.app.mobile.on);
    let (lo, hi) = channel_band(ModeId("am"), &r.app.snap.params);
    assert_eq!((lo, hi), (-5_000.0, 5_000.0));
    let a = pos2(r.x(100.02e6 + hi), r.app.geom.spectrum.unwrap().top() + 6.0);
    r.drag(a, a + vec2(-15.0, 0.0));
    assert!(r.app.s.params.is_empty() && r.app.s.offset == 20_000.0);
}
