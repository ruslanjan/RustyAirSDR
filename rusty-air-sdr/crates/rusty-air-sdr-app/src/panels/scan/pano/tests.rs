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
    assert!(h.query_by_label_contains("Sweep range tab is sweeping").is_some());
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
    let pos = egui::pos2(58.0 + (1400.0 - 64.0) / 2.0, wf.bottom() + 260.0);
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
    h.get_by_label("Start sweep").click();
    h.run();
    assert!(h.query_by_label_contains("Panorama tab is running").is_some());
    assert!(!sh.get().sweeping);
}

#[test]
fn walk_strategy_and_partitioning_reach_the_scan() {
    let mut p = panel();
    p.saved.bands = "410-431".into();
    let s = p.start_of(Some(&SourceKind::RtlUsb { index: 0 }), ModeId("nfm"), 2.4e6, false);
    assert!(s.shuffle && s.continuous, "Stochastic and Continuous by default, as SigDigger");
    p.saved.random = false;
    p.saved.continuous = false;
    let s = p.start_of(Some(&SourceKind::RtlUsb { index: 0 }), ModeId("nfm"), 2.4e6, false);
    assert!(!s.shuffle && !s.continuous, "Progressive and Discrete");
    // an old save without the new fields loads with their defaults
    let old: Saved = serde_json::from_str(r#"{"bands":"144-146","random":false}"#).unwrap();
    assert!(old.continuous && !old.full_range && old.bandplan.is_empty() && !old.random);
}

#[test]
fn readouts_show_the_width_and_the_steps() {
    let mut p = panel();
    assert_eq!(p.readouts(), ("--".to_owned(), 0));
    p.snap.traces = Some(traces(1, -90.0));
    p.snap.stats.steps = 237;
    let (bw, steps) = p.readouts();
    assert_eq!(bw, "9.99000 MHz", "the whole range when not zoomed");
    assert_eq!(steps, 237);
    p.view = Some((431.0, 432.05));
    assert_eq!(p.readouts().0, "1.05000 MHz", "the width on the screen");
}

#[test]
fn the_waterfall_picture_has_a_row_per_line_newest_on_top() {
    let mut p = panel();
    assert!(p.waterfall_image().is_none(), "nothing yet");
    p.saved.line_s = 0.01;
    p.snap.running = true;
    p.snap.pass = 2;
    p.snap.traces = Some(traces(1, -90.0));
    p.feed_waterfall(1000.0);
    std::thread::sleep(Duration::from_millis(20));
    let mut t = (*traces(2, -90.0)).clone();
    t.cur[500] = -20.0;
    p.snap.traces = Some(Arc::new(t));
    p.feed_waterfall(1000.1);
    let img = p.waterfall_image().unwrap();
    assert_eq!([img.width(), img.height()], [p.wf.width(), 2]);
    let px = img.as_raw().chunks(4).map(|c| egui::Color32::from_rgba_premultiplied(c[0], c[1], c[2], c[3])).collect::<Vec<_>>();
    let col = 500 * p.wf.width() / 1000;
    let lum = |c: egui::Color32| u32::from(c.r()) + u32::from(c.g()) + u32::from(c.b());
    assert!(lum(px[col]) > lum(px[p.wf.width() + col]), "the strong bin in the newest (top) line");
}

#[test]
fn the_band_plan_bands_of_the_view() {
    let plans = rusty_air_sdr_store::bandplan::builtin_plans();
    let eu = plans.iter().find(|p| p.bands.iter().any(|b| b.service == "fm")).expect("a plan with FM");
    let fm = eu.bands.iter().find(|b| b.service == "fm").unwrap();
    let mid = (fm.start_hz + fm.end_hz) / 2.0;
    let got = super::draw::bands_in(eu, mid - 1e5, mid + 1e5);
    assert!(got.iter().any(|b| b.name == fm.name), "the FM band in a view inside it");
    assert!(super::draw::bands_in(eu, 1.0, 2.0).is_empty(), "nothing at 1 Hz");
    let mut p = panel();
    p.set_plans(plans.to_vec());
    assert_eq!(p.plans().len(), plans.len());
}

#[test]
fn a_relative_bw_over_the_radios_own_says_what_it_does() {
    use crate::panels::scan::harness::{Rig, harness};
    use egui_kittest::kittest::Queryable;
    let mut s = Saved::default();
    let rtl = SourceKind::RtlUsb { index: 0 };
    for (keep, own) in [(0.0, None), (30.0, None), (75.0, None), (80.0, Some(75.0)), (90.0, Some(75.0))] {
        s.keep_pct = keep;
        assert_eq!(s.keep_over_own(Some(&rtl), ModeId("nfm")), own, "{keep} %");
    }
    for (keep, shown) in [(0.0, false), (60.0, false), (90.0, true)] {
        let mut p = panel();
        p.saved.keep_pct = keep;
        let mut h = harness(Rig::new(Box::new(p)));
        h.run();
        assert_eq!(h.query_by_label_contains("dark stripes can show").is_some(), shown, "{keep} %");
    }
}
