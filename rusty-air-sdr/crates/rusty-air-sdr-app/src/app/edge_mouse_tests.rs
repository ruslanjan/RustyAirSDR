// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The mouse on the edges of the channel: a drag changes the filter of the receiver, and nothing else.

use super::*;
use crate::channel_edges::Side;
use crate::format::channel_band;
use egui::Key;
use rusty_air_sdr_core::Receiver;

/// The window with a receiver that takes each setting before the next frame, as the engine does.
struct Bench {
    r: Rig,
    rx: Box<dyn Receiver>,
}

impl Bench {
    /// `mode` on 100.02 MHz, with the view `zoom` times narrower than 2.4 MHz.
    fn new(mode: &'static str, sets: &[(&str, &str)], zoom: f32) -> Bench {
        let mut rx = rusty_air_sdr_modes::registry::receiver(ModeId(mode)).unwrap();
        for (k, v) in sets {
            rx.set_param(k, v).unwrap();
        }
        let mut b = Bench { r: Rig::new(), rx };
        b.r.app.s.mode = ModeId(mode);
        (b.r.app.s.offset, b.r.app.s.tune_step, b.r.app.s.zoom) = (20_000.0, 100.0, zoom);
        Arc::make_mut(&mut b.r.app.snap).mode = Some(ModeId(mode));
        for _ in 0..3 {
            b.answer();
            b.r.run(vec![]);
        }
        b
    }

    fn answer(&mut self) {
        for (k, v) in self.r.app.s.params.get(self.r.app.s.mode.0).into_iter().flatten() {
            self.rx.set_param(k, v).unwrap();
        }
        Arc::make_mut(&mut self.r.app.snap).params = self.rx.params();
    }

    fn value(&self, key: &str) -> f64 {
        self.r.app.s.params[self.r.app.s.mode.0][key].parse().unwrap()
    }

    /// The edges of the receiver's filter, Hz from the channel.
    fn band(&self) -> (f64, f64) {
        channel_band(self.r.app.s.mode, &self.rx.params())
    }

    /// The place of an edge on the spectrum.
    fn edge(&self, side: Side) -> Pos2 {
        let (lo, hi) = self.band();
        self.r.in_spectrum(100.02e6 + if side == Side::Low { lo } else { hi })
    }

    /// The phone layout, in this window.
    fn phone(&mut self) {
        self.r.app.s.prefs.phone = crate::prefs::PhoneLayout::On;
        for _ in 0..3 {
            self.r.run(vec![]);
        }
        assert!(self.r.app.mobile.on);
    }

    /// The middle of a handle.
    fn handle(&self, side: Side) -> Pos2 {
        let g = &self.r.app.geom;
        let axis = crate::app::central::Axis { view: g.view.unwrap(), x0: g.x.0, x1: g.x.1 };
        self.r.app.edge_handles(g.spectrum.unwrap(), self.r.app.band(), axis).into_iter().find(|h| h.0 == side).unwrap().2
    }

    fn hz(&self, points: f32) -> f64 {
        let g = &self.r.app.geom;
        f64::from(points) * g.view.unwrap().rate / f64::from(g.x.1 - g.x.0)
    }

    fn press(&mut self, p: Pos2) {
        self.r.move_to(p);
        self.r.button(p, PointerButton::Primary, true);
        self.answer();
    }

    fn to(&mut self, p: Pos2) {
        self.r.move_to(p);
        self.answer();
    }

    fn release(&mut self, p: Pos2) {
        self.r.button(p, PointerButton::Primary, false);
        self.answer();
        self.r.run(vec![]);
    }

    /// The channel, the view and the radio.
    fn place(&self) -> (f64, f64, f32, Band) {
        let a = &self.r.app;
        (a.s.offset, a.s.center, a.s.zoom, a.geom.view.unwrap())
    }
}

#[test]
fn a_fast_filter_drag_does_not_tune_on_the_first_frame() {
    for waterfall in [false, true] {
        let mut b = Bench::new("fm", &[], 1.0);
        let before = b.place();
        let width = b.band().1;
        let mut from = b.handle(Side::High);
        if waterfall {
            from = b.edge(Side::High);
            from.y = b.r.app.geom.waterfall.unwrap().center().y;
        }
        let to = from - vec2(10.0, 0.0);
        b.r.move_to(from);
        b.r.run(vec![
            Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
            Event::PointerMoved(to),
        ]);
        b.answer();
        assert_eq!(b.place(), before, "a press and movement in the same frame must keep the dial");
        assert!(b.band().1 < width, "the width follows the first movement");
        let end = to - vec2(2.0, 0.0);
        b.release(end);
        assert!((b.band().1 - (width - b.hz(12.0))).abs() < 51.0);
        assert_eq!(b.place(), before);
    }
}

#[test]
fn desktop_handles_tune_broadcast_and_simplex_filters_without_moving_the_dial() {
    for (mode, zoom, dx) in [("fm", 6.0, -48.0), ("simplex_fm", 32.0, 50.0)] {
        let mut b = Bench::new(mode, &[], zoom);
        let before = b.place();
        let a = b.handle(Side::High);
        b.press(a);
        let to = a + vec2(dx, 0.0);
        b.to(to);
        b.release(to);
        assert_eq!(b.place(), before);
        if mode == "fm" {
            assert!(b.band().1 < 100e3);
        } else {
            assert_eq!(b.band(), (-12_500.0, 12_500.0));
        }
    }
}

#[test]
fn a_drag_of_an_edge_changes_the_width_while_it_is_held() {
    for (mode, sets, key, unit) in [
        ("am", &[][..], "bandwidth_khz", 1e3),
        ("nfm", &[("width", "12.5 kHz")], "bandwidth_khz", 1e3),
        ("shortwave", &[("demod", "am")], "bandwidth", 1.0),
    ] {
        for side in [Side::Low, Side::High] {
            for on_waterfall in [false, true] {
                let mut b = Bench::new(mode, sets, 64.0);
                let (place, width) = (b.place(), b.band().1 - b.band().0);
                // 3 points beside the edge: it does not jump to the pointer
                let mut a = b.edge(side) + vec2(3.0, 0.0);
                if on_waterfall {
                    a.y = b.r.app.geom.waterfall.unwrap().center().y;
                }
                b.press(a);
                assert_eq!(b.r.app.extras.edges.held(), Some(side), "{mode}");
                assert!(b.r.app.s.params.is_empty(), "{mode}: a press alone changes nothing");
                let mut last = width;
                for k in 1..=8 {
                    let dx = 5.0 * k as f32 * side.sign() as f32;
                    b.to(a + vec2(dx, 0.0));
                    let want = width + 2.0 * b.hz(dx.abs());
                    if k >= 2 {
                        let got = b.value(key) * unit;
                        assert!((got - want).abs() <= 51.0, "{mode} {side:?}: {got} for {want}");
                        assert!(got > last, "{mode}: live");
                        // the edge that is drawn is under the pointer, and the slider has the same value
                        assert!((b.edge(side).x + 3.0 - (a.x + dx)).abs() < 1.5, "{mode} {side:?}");
                        last = got;
                    }
                }
                b.release(a + vec2(50.0 * side.sign() as f32, 0.0));
                let got = b.value(key) * unit;
                assert!((got - width - 2.0 * b.hz(50.0)).abs() <= 51.0, "{mode}: the place of the release counts: {got}");
                assert_eq!((b.r.app.extras.edges.held(), b.place()), (None, place), "{mode}");
                let (lo, hi) = b.band();
                assert!((lo + hi).abs() < 0.5, "{mode}: about the line");
                assert_eq!(b.r.app.channel_band(), (lo, hi));
            }
        }
    }
}

#[test]
fn the_edges_of_a_sideband_are_its_two_cuts() {
    for (mode, side, dx, key, other) in [
        ("usb", Side::High, -30.0, "high_cut_hz", "low_cut_hz"),
        ("usb", Side::Low, 30.0, "low_cut_hz", "high_cut_hz"),
        ("lsb", Side::Low, 30.0, "high_cut_hz", "low_cut_hz"),
        ("lsb", Side::High, -30.0, "low_cut_hz", "high_cut_hz"),
    ] {
        let mut b = Bench::new(mode, &[], 256.0);
        let place = b.place();
        let a = b.edge(side);
        b.press(a);
        b.to(a + vec2(dx, 0.0));
        b.release(a + vec2(dx, 0.0));
        let was = if key == "low_cut_hz" { 200.0 } else { 3_000.0 };
        let toward = if key == "low_cut_hz" { 1.0 } else { -1.0 };
        let got = b.value(key);
        assert!((got - was - toward * b.hz(30.0)).abs() <= 6.0, "{mode} {side:?}: {got}");
        assert!(!b.r.app.s.params[mode].contains_key(other), "{mode}: the other cut stays");
        assert_eq!(b.place(), place);
        // far past the other edge: the limits of the setting
        let a = b.edge(side);
        b.press(a);
        b.to(a + vec2(10.0 * dx, 0.0));
        b.release(a + vec2(10.0 * dx, 0.0));
        assert_eq!(b.value(key), if key == "low_cut_hz" { 1_000.0 } else { 1_500.0 });
    }
}

#[test]
fn elsewhere_the_mouse_tunes_as_before() {
    let mut b = Bench::new("am", &[], 64.0);
    // a click on an edge tunes there
    let a = b.edge(Side::High);
    b.press(a);
    b.release(a);
    assert!((b.r.app.s.offset - 25_000.0).abs() <= 100.0, "{}", b.r.app.s.offset);
    assert!(b.r.app.s.params.is_empty());
    // a drag from inside the channel and from outside of it takes the channel with it
    for from in [2_000.0, 9_000.0] {
        let mut b = Bench::new("am", &[], 64.0);
        let (a, z) = (b.r.in_spectrum(100.02e6 + from), b.r.in_spectrum(100.03e6));
        b.r.drag(a, z, PointerButton::Primary);
        assert!((b.r.app.s.offset - 30_000.0).abs() <= 100.0, "{}", b.r.app.s.offset);
        assert!(b.r.app.s.params.is_empty());
    }
    // the wheel on an edge, and the right button
    let mut b = Bench::new("am", &[], 64.0);
    let a = b.edge(Side::High);
    b.r.wheel(a, 1.0);
    assert_eq!(b.r.app.s.offset, 20_100.0);
    let mut b = Bench::new("am", &[], 64.0);
    let (a, before) = (b.edge(Side::High), b.place().3.center);
    b.r.drag(a, a + vec2(-40.0, 0.0), PointerButton::Secondary);
    assert!((b.place().3.center - before - b.hz(40.0)).abs() < 200.0);
    assert!(b.r.app.s.params.is_empty());
    // a mode without a width that can move
    let mut b = Bench::new("dmr", &[], 8.0);
    let a = b.edge(Side::High);
    b.press(a);
    assert_eq!(b.r.app.extras.edges.held(), None);
    b.release(a);
}

#[test]
fn a_narrow_filter_leaves_its_middle_for_tuning() {
    // 10 kHz are 7 points wide here
    let mut b = Bench::new("am", &[], 3.0);
    let w = b.edge(Side::High).x - b.edge(Side::Low).x;
    assert!((5.0..9.0).contains(&w), "{w}");
    for dx in [-3.0, 0.0, 3.0] {
        let mid = b.r.in_spectrum(100.02e6) + vec2(dx, 0.0);
        b.press(mid);
        assert_eq!(b.r.app.extras.edges.held(), None, "{dx}");
        b.release(mid);
        b.r.app.s.offset = 20_000.0;
    }
    for (side, dx) in [(Side::Low, -3.0), (Side::High, 3.0)] {
        let mut b = Bench::new("am", &[], 3.0);
        let p = b.edge(side) + vec2(dx, 0.0);
        b.press(p);
        assert_eq!(b.r.app.extras.edges.held(), Some(side));
        b.to(p + vec2(4.0 * dx, 0.0));
        b.release(p + vec2(4.0 * dx, 0.0));
        assert_eq!(b.r.app.s.offset, 20_000.0);
        assert_eq!(b.value("bandwidth_khz"), 20.0, "the limit of AM");
    }
    // the whole band: the filter is a line, and the mouse has the channel only
    let mut b = Bench::new("am", &[], 1.0);
    let p = b.edge(Side::High) + vec2(3.0, 0.0);
    b.press(p);
    assert_eq!(b.r.app.extras.edges.held(), None);
}

#[test]
fn escape_a_lost_window_and_another_mode_let_the_edge_go() {
    let grab = || {
        let mut b = Bench::new("am", &[("bandwidth_khz", "8")], 64.0);
        let a = b.edge(Side::High);
        b.press(a);
        b.to(a + vec2(30.0, 0.0));
        assert!(b.value("bandwidth_khz") > 9.0);
        (b, a)
    };
    // Escape: the width of before, and the rest of the drag does nothing
    let (mut b, a) = grab();
    b.r.run(vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    assert_eq!((b.value("bandwidth_khz"), b.r.app.extras.edges.held()), (8.0, None));
    b.to(a + vec2(60.0, 0.0));
    b.release(a + vec2(60.0, 0.0));
    assert_eq!((b.value("bandwidth_khz"), b.r.app.s.offset), (8.0, 20_000.0));
    // the pointer goes, and its button comes up elsewhere
    let (mut b, a) = grab();
    b.r.run(vec![Event::PointerGone]);
    let at = b.value("bandwidth_khz");
    b.to(a + vec2(60.0, 0.0));
    b.to(a + vec2(-20.0, 0.0));
    assert_eq!((b.value("bandwidth_khz"), b.r.app.s.offset, b.r.app.extras.edges.held()), (at, 20_000.0, None));
    b.release(a);
    // the next press takes it again
    let a = b.edge(Side::High);
    b.press(a);
    assert_eq!(b.r.app.extras.edges.held(), Some(Side::High));
    b.release(a);
    // another mode while it is held: its settings are not touched
    let (mut b, a) = grab();
    b.r.app.s.mode = ModeId("nfm");
    b.r.app.snap = Arc::new(Snapshot { mode: Some(ModeId("nfm")), params: rusty_air_sdr_modes::registry::receiver(ModeId("nfm")).unwrap().params(), ..(*b.r.app.snap).clone() });
    for dx in [60.0, 0.0, 100.0] {
        // no edge of the new mode is marked while the button is down
        b.r.move_to(a + vec2(dx, 0.0));
        assert_eq!(b.r.app.extras.edges.hovered(), None, "{dx}");
    }
    b.r.button(a + vec2(60.0, 0.0), PointerButton::Primary, false);
    b.r.run(vec![]);
    assert_eq!(b.r.app.s.offset, 20_000.0);
    assert!(!b.r.app.s.params.contains_key("nfm") && b.r.app.extras.edges.held().is_none());
    assert_eq!(b.r.app.s.offset, 20_000.0);
}

#[test]
fn the_mouse_on_an_edge_marks_it_and_the_identify_tool_does_not_take_it() {
    let mut b = Bench::new("am", &[], 64.0);
    let a = b.edge(Side::Low);
    b.to(a);
    b.r.run(vec![]);
    assert_eq!(b.r.app.extras.edges.hovered(), Some(Side::Low));
    b.to(a + vec2(20.0, 0.0));
    b.r.run(vec![]);
    assert_eq!(b.r.app.extras.edges.hovered(), None);
    b.r.app.identify_tool = true;
    b.press(a);
    assert_eq!(b.r.app.extras.edges.held(), None);
    b.to(a + vec2(-40.0, 0.0));
    b.release(a + vec2(-40.0, 0.0));
    assert!(b.r.app.s.params.is_empty());
    assert_eq!(b.r.app.s.offset, 20_000.0);
}

/// NFM has the width twice: from a list, and as a number. What was dragged last is there at the next start.
#[test]
fn a_dragged_width_is_kept_over_one_of_the_list() {
    let mut b = Bench::new("nfm", &[], 64.0);
    b.r.app.set_param("width".into(), "25 kHz".into());
    b.answer();
    b.r.run(vec![]);
    let a = b.edge(Side::High);
    b.press(a);
    b.to(a + vec2(-60.0, 0.0));
    b.release(a + vec2(-60.0, 0.0));
    let width = b.value("bandwidth_khz");
    assert!(width < 16.0, "{width}");
    // the next start sends them in this order
    let mut rx = rusty_air_sdr_modes::registry::receiver(ModeId("nfm")).unwrap();
    for (k, v) in &b.r.app.s.params["nfm"] {
        rx.set_param(k, v).unwrap();
    }
    let (lo, hi) = channel_band(ModeId("nfm"), &rx.params());
    assert!((hi - lo - 1e3 * width).abs() < 1.0, "{lo} {hi}");
}

/// The low cut of a sideband is 1 or 2 points from the line in a usual view: the line is for tuning.
#[test]
fn the_line_of_the_channel_tunes_also_with_an_edge_beside_it() {
    for (mode, sets, zoom) in [
        ("usb", &[][..], 32.0),
        ("lsb", &[], 32.0),
        ("usb", &[("low_cut_hz", "0")], 256.0),
        ("usb", &[("detector", "CW")], 128.0),
        ("am", &[("bandwidth_khz", "1")], 64.0),
        ("nfm", &[("bandwidth_khz", "4")], 32.0),
        ("shortwave", &[("demod", "usb")], 32.0),
    ] {
        for (dx, on_waterfall) in [(-4.0, false), (0.0, false), (1.5, true), (4.0, false), (4.0, true)] {
            let mut b = Bench::new(mode, sets, zoom);
            let mut a = b.r.in_spectrum(100.02e6) + vec2(dx, 0.0);
            if on_waterfall {
                a.y = b.r.app.geom.waterfall.unwrap().center().y;
            }
            b.to(a);
            assert_eq!(b.r.app.extras.edges.hovered(), None, "{mode} {dx}: the mark says what a press does");
            let want = 20_000.0 + b.hz(40.0 + dx);
            b.press(a);
            assert_eq!(b.r.app.extras.edges.held(), None, "{mode} {dx}");
            b.to(a + vec2(20.0, 0.0));
            b.to(a + vec2(40.0, 0.0));
            b.release(a + vec2(40.0, 0.0));
            assert!(b.r.app.s.params.is_empty(), "{mode} {dx}");
            assert!((b.r.app.s.offset - want).abs() <= 100.0, "{mode} {dx}: {} for {want}", b.r.app.s.offset);
        }
    }
}

/// The mark and the press agree at each place near the channel.
#[test]
fn what_is_marked_is_what_a_press_takes() {
    for (mode, sets, zoom, phone) in [("usb", &[][..], 32.0, false), ("usb", &[], 64.0, true), ("lsb", &[], 128.0, false), ("am", &[], 8.0, false), ("am", &[], 64.0, true)] {
        let mut b = Bench::new(mode, sets, zoom);
        if phone {
            b.phone();
        }
        let line = b.r.in_spectrum(100.02e6);
        let mut seen = [false; 2];
        for k in -110..=110 {
            let p = line + vec2(2.0 * k as f32, 0.0);
            b.to(p);
            let marked = b.r.app.extras.edges.hovered();
            b.press(p);
            assert_eq!(b.r.app.extras.edges.held(), marked, "{mode} {phone} {k}");
            b.release(p);
            b.r.app.s.offset = 20_000.0;
            b.r.run(vec![]);
            if let Some(s) = marked {
                seen[s as usize] = true;
            }
        }
        assert!(seen[0] || mode == "usb" && !phone, "{mode} {phone}");
        assert!(seen[1], "{mode} {phone}");
    }
}

/// The phone layout in a window of a computer: the handles are for the mouse too, and the line still tunes.
#[test]
fn the_mouse_takes_a_handle_where_one_is_drawn() {
    for (mode, side, dx) in [("am", Side::High, 40.0), ("am", Side::Low, -40.0), ("usb", Side::High, 40.0), ("usb", Side::Low, 40.0)] {
        let mut b = Bench::new(mode, &[], 128.0);
        b.phone();
        let place = b.place();
        let c = b.handle(side);
        assert!((c.x - b.edge(side).x).abs() > 6.0, "{mode}: beside the edge");
        for off in [vec2(0.0, 0.0), vec2(5.0, 10.0), vec2(-5.0, -10.0)] {
            b.to(c + off);
            assert_eq!(b.r.app.extras.edges.hovered(), Some(side), "{mode} {off:?}");
        }
        let before = b.band();
        b.press(c);
        assert_eq!(b.r.app.extras.edges.held(), Some(side), "{mode}");
        b.to(c + vec2(dx, 0.0));
        b.release(c + vec2(dx, 0.0));
        let (now, was) = if side == Side::Low { (b.band().0, before.0) } else { (b.band().1, before.1) };
        assert!((now - was - b.hz(dx)).abs() <= 51.0, "{mode} {side:?}: {was} to {now}");
        assert_eq!(b.place(), place, "{mode}: it does not tune");
        // the line
        let line = b.r.in_spectrum(100.02e6);
        b.press(line);
        assert_eq!(b.r.app.extras.edges.held(), None);
        b.to(line + vec2(50.0, 0.0));
        b.release(line + vec2(50.0, 0.0));
        assert!(b.r.app.s.offset > 20_000.0, "{mode}");
    }
}

/// The receiver of shortwave can listen beside the tuned frequency: the edges are there.
#[test]
fn an_edge_of_a_channel_beside_the_line() {
    let mut b = Bench::new("shortwave", &[("demod", "am"), ("channel", "6000")], 64.0);
    assert_eq!(b.r.app.channel_band(), (1_500.0, 10_500.0));
    for (k, v) in [("demod", "am"), ("channel", "6000")] {
        b.r.app.set_param(k.into(), v.into());
    }
    let a = b.edge(Side::High);
    b.press(a);
    assert_eq!(b.r.app.extras.edges.held(), Some(Side::High));
    b.to(a + vec2(20.0, 0.0));
    b.release(a + vec2(20.0, 0.0));
    let want = 9_000.0 + 2.0 * b.hz(20.0);
    assert!((b.value("bandwidth") - want).abs() <= 51.0, "{} for {want}", b.value("bandwidth"));
    let (lo, hi) = b.r.app.channel_band();
    assert!((lo + hi - 12_000.0).abs() < 1.0);
}

#[test]
#[ignore = "manual bandwidth drag frame timings"]
fn measure_bandwidth_frames() {
    for phone in [false, true] {
        let mut b = Bench::new("fm", &[], 6.0);
        if phone { b.phone(); }
        let place = b.place();
        let from = b.handle(Side::High);
        b.press(from);
        let mut times = Vec::new();
        let mut end = from;
        for i in 0..110 {
            end = from - vec2(8.0 + 3.0 * ((i % 20i32) - 10).abs() as f32, 0.0);
            let start = std::time::Instant::now();
            b.r.move_to(end);
            if i >= 10 { times.push(start.elapsed().as_micros()); }
            b.answer();
            assert!(b.band().1 < 100e3 && b.place() == place);
        }
        b.release(end);
        times.sort_unstable();
        println!("bandwidth phone {phone} us p50 {} p95 {} p99 {}", times[49], times[94], times[98]);
    }
}
