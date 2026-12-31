// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! A finger that drags the picture through the bands: it moves as if there were no radio to tune.

use super::*;
use std::time::{Duration, Instant};

fn radio(zoom: f32, pan: f64) -> Rig {
    let mut r = Rig::new();
    r.app.s.source.kind = SourceType::RtlUsb;
    (r.app.s.zoom, r.app.view_pan) = (zoom, pan);
    r.run(vec![]);
    r.run(vec![]);
    r
}

#[test]
fn the_picture_is_under_the_finger_in_the_same_frame() {
    // At a cropped edge the radio moves. Inside the band only the view moves.
    for (zoom, pan) in [(1.0, 0.0), (8.0, 0.84e6), (8.0, 0.0)] {
        let mut r = radio(zoom, pan);
        r.app.s.prefs.middle_80 = true;
        r.run(vec![]);
        r.run(vec![]);
        let mut a = r.in_waterfall(r.view().center) + vec2(60.0, 0.0);
        r.finger(TouchPhase::Start, a);
        a.x -= 20.0;
        r.finger(TouchPhase::Move, a);
        let (f, x) = (r.view().center, r.x(r.view().center));
        for k in 1..=6 {
            let dx = -2.0 * k as f32;
            r.finger(TouchPhase::Move, a + vec2(dx, 0.0));
            assert!((r.x(f) - x - dx).abs() < 0.5, "zoom {zoom}: {dx} points, the picture {}", r.x(f) - x);
        }
    }
}

#[test]
fn a_tap_on_an_old_waterfall_row_uses_its_original_scale() {
    let mut r = radio(1.0, 0.0);
    r.app.s.prefs.middle_80 = true;
    for _ in 0..20 {
        r.run(vec![]);
    }
    r.app.s.center = 100.6e6;
    Arc::make_mut(&mut r.app.snap).center = r.app.s.center;
    r.run(vec![]);
    let mut p = r.in_waterfall(100.3e6);
    p.y = r.app.geom.waterfall.unwrap().top() + 12.0;
    r.tap(p);
    assert!((r.app.s.center + r.app.s.offset - 99.7e6).abs() < 5e3);
}

#[test]
fn a_zoomed_swipe_has_room_to_reverse_after_one_hop() {
    let mut r = radio(5.0, 205e3);
    r.app.s.prefs.middle_80 = true;
    let snap = Arc::make_mut(&mut r.app.snap);
    snap.sample_rate = 912e3;
    snap.usable = Some((-355_680.0, 369_360.0));
    r.run(vec![]);
    let initial = r.view().center;
    let start = r.in_waterfall(initial) + vec2(40.0, 0.0);
    r.finger(TouchPhase::Start, start);
    let mut changes = 0;
    // Cross the touch drag threshold in the first event.
    for i in (5..=20).chain((0..20).rev()) {
        let before = r.app.s.center;
        r.finger(TouchPhase::Move, start - vec2(4.0 * i as f32, 0.0));
        if before != r.app.s.center {
            changes += 1;
            Arc::make_mut(&mut r.app.snap).center = r.app.s.center;
        }
        assert_eq!(r.app.s.center + r.app.s.offset, 100e6);
    }
    r.finger(TouchPhase::End, start);
    r.run(vec![]);
    assert_eq!(changes, 1);
    assert!((r.view().center - initial).abs() < 1.0, "{initial} -> {}", r.view().center);
}

#[test]
fn a_zoomed_swipe_to_lower_frequencies_requests_samples_before_the_filter_edge() {
    let mut r = radio(5.0, -200e3);
    r.app.s.prefs.middle_80 = true;
    let snap = Arc::make_mut(&mut r.app.snap);
    snap.sample_rate = 912e3;
    snap.usable = Some((-355_680.0, 369_360.0));
    r.run(vec![]);
    r.run(vec![]);
    let p = r.in_waterfall(r.view().center) - vec2(75.0, 0.0);
    r.drag(p, p + vec2(145.0, 0.0));
    assert!(r.app.s.center < 100e6);
    assert!(r.view().lo() >= 100e6 - 355_680.0);
    assert!((r.app.s.center + r.app.s.offset - 100e6).abs() < 1.0);
}

#[test]
fn a_fast_swipe_keeps_the_last_complete_frame_until_the_radio_catches_up() {
    let mut r = radio(1.0, 0.0);
    r.app.s.prefs.middle_80 = true;
    r.run(vec![]);
    let start = r.in_waterfall(100.5e6);
    r.drag(start, start - vec2(130.0, 0.0));
    let requested = r.app.s.center;
    assert!(requested > 100.24e6);
    assert!(r.view().hi() <= 101.2e6 && r.view().lo() >= 98.8e6);
    Arc::make_mut(&mut r.app.snap).center = requested;
    r.run(vec![]);
    assert_eq!(r.view().center, requested);
    assert_eq!(r.view().rate, 1.92e6);
}

#[test]
fn the_engine_is_asked_for_a_finer_part_of_the_same_size_all_the_way() {
    for (zoom, pan) in [(1.0, 0.0), (8.0, 1.05e6)] {
        let mut r = radio(zoom, pan);
        let a = r.in_waterfall(r.view().center) + vec2(100.0, 0.0);
        r.finger(TouchPhase::Start, a);
        for k in 1..=20 {
            // the samples stay at 100 MHz: the screen reaches far over the edge of them
            r.finger(TouchPhase::Move, a - vec2(10.0 * k as f32, 0.0));
            match r.app.spectrum_view {
                None => assert_eq!(zoom, 1.0),
                Some((lo, hi)) => {
                    assert!(zoom > 1.0, "the whole band has no finer part");
                    assert!(lo >= 0.0 && hi <= 1.0 + 1e-9 && (hi - lo - 0.125).abs() < 1e-9, "{lo}..{hi}");
                }
            }
        }
        assert!(r.app.s.center > 100.02e6);
    }
}

#[test]
fn the_dial_follows_the_requested_centre_while_the_plot_waits_for_samples() {
    let mut r = radio(1.0, 0.0);
    let center = |r: &mut Rig| {
        r.run(vec![]);
        assert_eq!(r.view().center, r.app.picture().0.center);
        r.app.display_band().center
    };
    r.app.s.center = 101e6;
    assert_eq!(center(&mut r), 101e6, "not sent yet");
    // a slow radio: it is on its way for some seconds
    let ago = |s| Instant::now().checked_sub(Duration::from_secs(s));
    (r.app.sent.center, r.app.last_center_send) = (Some(101e6), ago(5));
    Arc::make_mut(&mut r.app.snap).center_done = Some(100e6);
    assert_eq!(center(&mut r), 101e6);
    // it is there: its own number of the centre is shown
    (Arc::make_mut(&mut r.app.snap).center, Arc::make_mut(&mut r.app.snap).center_done) = (100.9999e6, Some(101e6));
    assert_eq!(center(&mut r), 100.9999e6);
    // it refused: back to the samples at once
    Arc::make_mut(&mut r.app.snap).center = 100e6;
    assert_eq!(center(&mut r), 100e6);
    // no answer at all
    Arc::make_mut(&mut r.app.snap).center_done = None;
    assert_eq!(center(&mut r), 101e6);
    if let Some(t) = ago(20) {
        r.app.last_center_send = Some(t);
        assert_eq!(center(&mut r), 100e6);
    }
}

#[test]
fn what_the_user_listens_to_goes_on_while_the_radio_moves() {
    for (zoom, pan) in [(1.0, 0.0), (8.0, 1.05e6)] {
        let mut r = radio(zoom, pan);
        r.app.s.offset = 200_000.0;
        r.app.followed_offset = Some(200_000.0);
        r.run(vec![]);
        let a = r.in_waterfall(r.view().center) + vec2(60.0, 0.0);
        r.finger(TouchPhase::Start, a);
        let mut center = 100e6;
        for k in 1..=60 {
            let dx = 7.3 * k as f32 * if k % 20 < 10 { 1.0 } else { -0.5 };
            r.finger(TouchPhase::Move, a - vec2(dx.clamp(-90.0, 110.0), 0.0));
            assert_eq!(r.app.s.center + r.app.s.offset, 100.2e6, "zoom {zoom}, move {k}");
            center = r.app.s.center.max(center);
        }
        assert!(center > 100.05e6, "{center}");
        let before = r.view();
        r.finger(TouchPhase::End, a);
        r.run(vec![]);
        // the channel can be out of the view: the view does not go back to it
        assert_eq!(r.view(), before);
    }
}

#[test]
fn the_edge_of_the_band_takes_the_channel_along() {
    let mut r = radio(1.0, 0.0);
    r.app.s.offset = 1_000_000.0;
    r.run(vec![]);
    // to the right: the radio goes down, and the channel is soon at the upper edge
    let a = r.in_waterfall(99.6e6);
    r.finger(TouchPhase::Start, a);
    for k in 1..=30 {
        r.finger(TouchPhase::Move, a + vec2(6.7 * k as f32, 0.0));
        let (o, f) = (r.app.s.offset, r.app.s.center + r.app.s.offset);
        assert!(o <= 1e6, "an FM station is 200 kHz wide: {o}");
        assert_eq!(f % 10_000.0, 0.0, "on the steps that there were before the drag: {f}");
        assert!(r.app.kept.edge || k <= 3, "move {k}: {o}");
    }
    assert!(r.app.s.center < 99.2e6 && r.app.s.offset > 0.98e6, "{} {}", r.app.s.center, r.app.s.offset);
    // the line that says so goes a second after the finger
    r.finger(TouchPhase::End, a);
    for _ in 0..25 {
        r.run(vec![]);
    }
    assert!(!r.app.kept.edge);
}

#[test]
fn at_the_edge_the_marker_rests() {
    // a view at the upper edge: a tuning step is many points wide
    let mut r = radio(8.0, 1.05e6);
    r.app.s.offset = 1_070_000.0;
    r.app.followed_offset = Some(1_070_000.0);
    r.run(vec![]);
    let a = r.in_waterfall(r.view().center) - vec2(100.0, 0.0);
    // to the right: the view goes to the other edge of the band first, then the radio goes down
    let mut last: Option<f64> = None;
    for _ in 0..12 {
        r.finger(TouchPhase::Start, a);
        for k in 1..=40 {
            r.finger(TouchPhase::Move, a + vec2(6.7 * k as f32, 0.0));
            if r.app.kept.edge {
                let o = r.app.s.offset;
                let points = (o - last.unwrap_or(o)).abs() / (r.view().rate / 300.0);
                assert!(points <= 2.5 && o <= 1.08e6, "the marker jumps by {points} points: {last:?} to {o}");
                last = Some(o);
            }
        }
        r.finger(TouchPhase::End, a);
        r.run(vec![]);
    }
    assert!(last.is_some());
}

#[test]
fn the_steps_stay_where_they_were_before_the_drag() {
    let mut r = radio(1.0, 0.0);
    // a band plan that does not start at 0 Hz
    (r.app.s.center, r.app.s.offset, r.app.s.tune_step) = (100.006_25e6, 0.0, 12_500.0);
    Arc::make_mut(&mut r.app.snap).center = 100.006_25e6;
    r.run(vec![]);
    let a = r.in_waterfall(100.3e6);
    r.drag(a, a - vec2(41.3, 0.0));
    Arc::make_mut(&mut r.app.snap).center = r.app.s.center;
    r.run(vec![]);
    assert_ne!((r.app.s.center - 100.006_25e6) % 12_500.0, 0.0);
    let on = |r: &Rig| (r.app.s.center + r.app.s.offset - 100.006_25e6) / 12_500.0;
    r.tap(r.in_waterfall(100.5e6));
    assert!((r.app.shown_channel() - 100.5e6).abs() < 12e3 && on(&r).fract() == 0.0, "{}", on(&r));
    let n = on(&r);
    r.app.tune_steps(3);
    assert_eq!(on(&r), n + 3.0);
    // the marker under a finger
    let a = pos2(r.x(r.app.shown_channel()), r.app.geom.waterfall.unwrap().center().y);
    r.drag(a, a - vec2(30.0, 0.0));
    assert!(on(&r) < n && on(&r).fract() == 0.0, "{}", on(&r));
    // another way to tune: the steps count from the new centre
    r.app.s.center = 101e6;
    assert_eq!(r.app.on_step(14_000.0, 12_500.0), 12_500.0);
}
