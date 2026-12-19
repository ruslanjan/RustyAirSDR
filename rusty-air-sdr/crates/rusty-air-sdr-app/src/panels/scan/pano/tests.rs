// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::draw::clamp_view;
use super::*;
use rusty_air_sdr_core::ModeId;
use std::sync::Arc;

fn panel() -> PanoPanel {
    PanoPanel::new(Sh::default())
}

#[test]
fn automatic_resolution_follows_the_range() {
    // a 3 MHz range gets bins under 1 kHz, a whole span coarse ones
    assert!(auto_res_khz(0.0, 3e6) < 1.0);
    assert_eq!(auto_res_khz(0.0, 100e3), 0.5);
    assert_eq!(auto_res_khz(0.0, 6e9), 500.0);
    assert_eq!(auto_res_khz(25.0, 3e6), 25.0, "a picked resolution stays");
}

#[test]
fn the_start_carries_the_options() {
    let mut p = panel();
    p.saved.bands = "430-433".into();
    p.saved.keep_pct = 60.0;
    p.saved.random = false;
    p.saved.settle_ms = 20.0;
    let s = p.start_of(Some(&SourceKind::RtlUsb { index: 0 }), ModeId("nfm"), 2.4e6, false);
    assert_eq!(s.profile.bands, "430-433");
    assert!(s.profile.step_khz < 1.0, "fine bins on a small range: {}", s.profile.step_khz);
    assert_eq!(s.keep_frac, Some(0.6));
    assert!(!s.shuffle);
    assert_eq!(s.settle_s, Some(0.02));
    // 3 MHz in 2 steps: the automatic dwell makes a pass about 0.25 s (several FFTs a step)
    assert!(!s.auto_params && s.speed == ScanSpeed::Normal);
    assert!((s.profile.dwell_ms - 20.0).abs() < 1e-9, "{}", s.profile.dwell_ms);
    assert!(!s.park.identify && !s.park.record, "the panorama never parks");
    p.saved.keep_pct = 0.0;
    p.saved.dwell_ms = 10.0;
    let s = p.start_of(None, ModeId("nfm"), 0.0, false);
    assert_eq!(s.keep_frac, None, "0: the radio's own part");
    assert!(s.speed == ScanSpeed::Normal && s.profile.dwell_ms == 10.0);
    assert!(Saved::default().random, "random order by default");
}

#[test]
fn automatic_dwell_and_line_time() {
    // one step of a small range: the longest automatic dwell
    assert_eq!(auto_dwell_s(1e6, 1.8e6, 0.015), 0.02);
    // a wide range: the radio's shortest (no extra dwell)
    assert_eq!(auto_dwell_s(400e6, 1.8e6, 0.015), 0.0);
    // 25 steps: 10 ms a step less the settle
    assert!((auto_dwell_s(45e6, 1.8e6, 0.002) - 0.008).abs() < 1e-9);
    assert_eq!(auto_line_s(0.0, 0.06), 0.1);
    assert_eq!(auto_line_s(0.0, 8.0), 2.0);
    assert_eq!(auto_line_s(0.0, 60.0), 5.0);
    assert_eq!(auto_line_s(0.3, 60.0), 0.3, "a line time set by hand stays");
}

#[test]
fn the_view_stays_inside_the_range() {
    let full = (430.0, 440.0);
    assert_eq!(clamp_view(425.0, 428.0, full, 0.01), (430.0, 433.0));
    assert_eq!(clamp_view(420.0, 450.0, full, 0.01), full);
    let (a, b) = clamp_view(435.0, 435.0, full, 0.01);
    assert!((b - a - 0.01).abs() < 1e-9 && a >= 430.0);
}

fn traces(seq: u64, live: f32) -> Arc<Traces> {
    let n = 1000;
    let mut cur = vec![live; n];
    cur[10] = NO_DB;
    Arc::new(Traces {
        start_hz: 430e6,
        bin_hz: 10e3,
        seq,
        cur: cur.clone(),
        avg: cur.clone(),
        max: cur,
        min: vec![NO_DB; n],
        floor: vec![NO_DB; n],
        coverage: vec![1.0; n],
        mask: vec![false; n],
    })
}

#[test]
fn waterfall_lines_come_at_the_line_time_and_only_with_news() {
    let mut p = panel();
    p.saved.line_s = 0.05;
    p.snap.running = true;
    p.snap.pass = 1;
    p.snap.traces = Some(traces(1, -90.0));
    p.feed_waterfall(999.0);
    assert!(p.times.is_empty(), "no line before the first pass is done");
    p.snap.pass = 2;
    p.feed_waterfall(1000.0);
    assert_eq!(p.times.len(), 1, "the first line at once");
    p.feed_waterfall(1000.1);
    assert_eq!(p.times.len(), 1, "too soon");
    std::thread::sleep(Duration::from_millis(60));
    p.feed_waterfall(1000.2);
    assert_eq!(p.times.len(), 1, "nothing new measured: no line");
    p.snap.traces = Some(traces(2, -80.0));
    p.feed_waterfall(1000.3);
    assert_eq!(p.times.len(), 2);
    assert_eq!(p.times.front(), Some(&1000.3), "newest first");
    assert_eq!(p.wf.width(), 1000, "one column per bin");
    // stopped: the waterfall stays as it is
    p.snap.running = false;
    p.snap.traces = Some(traces(3, -70.0));
    std::thread::sleep(Duration::from_millis(60));
    p.feed_waterfall(1000.4);
    assert_eq!(p.times.len(), 2);
    // another range: a new waterfall
    p.snap.running = true;
    let mut t = (*traces(4, -70.0)).clone();
    t.start_hz = 100e6;
    p.snap.traces = Some(Arc::new(t));
    p.feed_waterfall(1000.5);
    assert_eq!(p.times.len(), 1);
}

#[test]
fn the_sweep_and_the_panorama_do_not_run_together() {
    use crate::panels::scan::harness::{Rig, harness};
    use egui_kittest::kittest::Queryable;
    let sh = Sh::default();
    sh.get().sweeping = true;
    let mut h = harness(Rig::new(Box::new(PanoPanel::new(sh.clone()))));
    h.run();
    h.get_by_label("Start panorama").click();
    h.run();
    assert!(h.query_by_label_contains("Sweep tab is scanning").is_some());
    assert!(!sh.get().panorama);
    // the Sweep gone, the panorama starts the receiver and waits for it
    sh.get().sweeping = false;
    h.get_by_label("Start panorama").click();
    h.run();
    assert!(sh.get().panorama);
    assert!(h.state().req.start || h.query_by_label("Stop").is_some());
}

#[test]
fn a_click_marks_and_tune_here_tunes() {
    use crate::panels::scan::harness::{Rig, harness};
    use egui_kittest::kittest::Queryable;
    let mut p = panel();
    p.snap.traces = Some(traces(1, -90.0));
    let mut h = harness(Rig::new(Box::new(p)));
    h.run();
    assert!(h.query_by_label("Tune here").is_none(), "no marker yet");
    // a click in the middle of the waterfall (430-439.99 MHz over the width)
    let wf = h.get_by_label_contains("Click: mark a frequency").rect();
    let pos = egui::pos2(58.0 + (1400.0 - 64.0) / 2.0, wf.bottom() + 400.0);
    h.hover_at(pos);
    h.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
    h.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
    h.run();
    assert!(h.state().tunes.is_empty(), "a click does not tune");
    h.get_by_label_contains("Marker 43");
    h.get_by_label("Tune here").click();
    h.run();
    let t = *h.state().tunes.last().expect("tuned");
    assert!((t - 435e6).abs() < 0.1e6, "{t}");
}

#[test]
fn the_sweep_waits_for_the_panorama() {
    use crate::panels::scan::harness::{Rig, harness};
    use egui_kittest::kittest::Queryable;
    let sh = Sh::default();
    sh.get().panorama = true;
    let mut h = harness(Rig::new(Box::new(crate::panels::scan::fast::FastPanel::new(sh.clone()))));
    h.run();
    h.get_by_label("Start fast scan").click();
    h.run();
    assert!(h.query_by_label_contains("Panorama tab is scanning").is_some());
    assert!(!sh.get().sweeping);
}
