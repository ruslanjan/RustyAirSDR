// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The background search of the Wide search window: "Identify all signals"
//! starts it, the switch above the spectrum stops it, and a launch does
//! not start it again.

use super::*;
use crate::panels::Requests;
use rusty_air_sdr_engine::Snapshot;

/// One tick of the panel with `identify_all`; what it asked the app for.
fn tick(p: &mut Search, identify_all: Option<bool>) -> Requests {
    tick_in(p, identify_all, ModeId("nfm"), false)
}

/// One tick in `mode` with the Whole span switch `whole_span`.
fn tick_in(p: &mut Search, identify_all: Option<bool>, mode: ModeId, whole_span: bool) -> Requests {
    let snap = Snapshot::default();
    let st = Station::default();
    let mut req = Requests::default();
    let mut cx = PanelCtx {
        snapshot: &snap,
        new_decodes: &[],
        new_text: &[],
        mode,
        center: 425e6,
        offset: 0.0,
        station: &st,
        identify: None,
        identify_all,
        whole_span,
        follow_calls: false,
        source: None,
        new_memories: &[],
        muted: false,
        requests: &mut req,
    };
    p.tick(&mut cx);
    req
}

fn search() -> Search {
    Search::new(Rc::new(Wide::spawn(WideConfig::default())))
}

#[test]
fn nxdn_voice_follow_stays_available_after_a_traffic_beacon() {
    use rusty_air_sdr_core::Decode;
    let mut p = search();
    let mode = ModeId("nxdn");
    let snap = Snapshot { running: true, mode: Some(mode), center: 0.0, sample_rate: 192_000.0, ..Default::default() };
    let station = Station::default();
    let beacon = |cac| Decode::new(mode, "site").field("type", "site").field("control_carrier", cac);
    for cac in [false, true] {
        let mut req = Requests::default();
        p.tick(&mut PanelCtx {
            snapshot: &snap, new_decodes: &[beacon(cac)], new_text: &[], mode, center: 0.0, offset: 0.0,
            station: &station, identify: None, identify_all: None, whole_span: true,
            follow_calls: true, source: None, new_memories: &[], muted: false, requests: &mut req,
        });
        assert_eq!(p.on_control_channel(p.started.elapsed().as_secs_f64()), cac);
        assert_eq!(p.follower.cfg.near_hz, 2_500.0);
    }
}

#[test]
fn whole_span_follows_nxdn_voice_without_a_grant() {
    use rusty_air_sdr_core::Complex32;
    use rusty_air_sdr_dsp::{Mixer, Resampler};
    use rusty_air_sdr_engine::{Tap, TapCtx, TapEvent, Tuning};
    use std::time::Duration;

    let mode = ModeId("nxdn");
    let Some(mut generator) = registry::generator(mode) else { return };
    let channel_rate = registry::info(mode).unwrap().sample_rate;
    let mut p = search();
    let center = 146_000_000.0;
    let rate = 192_000.0;
    let snap = Snapshot { running: true, mode: Some(mode), center, sample_rate: rate, ..Default::default() };
    let station = Station::default();
    let mut req = Requests::default();
    let mut cx = PanelCtx {
        snapshot: &snap, new_decodes: &[], new_text: &[], mode, center, offset: 0.0,
        station: &station, identify: None, identify_all: None, whole_span: true,
        follow_calls: true, source: None, new_memories: &[], muted: false, requests: &mut req,
    };
    p.tick(&mut cx);
    let mut tap = p.wide.tap();
    let tuning = Tuning { mode, center, offset: 0.0, source_rate: rate, channel_rate, dc_shift: 0.0 };
    let mut ctx = TapCtx::default();
    let mut signal = vec![Complex32::default(); (channel_rate * 4.0) as usize];
    generator.generate(&mut signal);
    let (mut base, mut span) = (Vec::new(), Vec::new());
    Resampler::new(channel_rate, rate).process(&signal, &mut base);
    // A channel halfway between two 12.5 kHz grid points.
    Mixer::new(rate, 31_250.0).process(&base, &mut span);
    for batch in span.chunks(49_152) {
        for samples in batch.chunks(8192) {
            tap.event(&TapEvent::Iq { samples, tuning: &tuning }, &mut ctx);
        }
        assert!(p.wide.wait_idle(Duration::from_secs(30)));
        p.tick(&mut cx);
        if cx.requests.follow {
            assert_eq!(cx.requests.offset, Some(31_250.0));
            return;
        }
    }
    panic!("the NXDN call did not move the dial");
}

#[test]
fn follow_lsb_from_a_live_span_requests_the_dial_not_the_audio_peak() {
    use rusty_air_sdr_core::Complex32;
    use rusty_air_sdr_engine::{Tap, TapCtx, TapEvent, Tuning};
    use std::time::Duration;

    let mut p = search();
    let mode = ModeId("lsb");
    let center = 7_100_000.0;
    let rate = 192_000.0;
    let snap = Snapshot { running: true, mode: Some(mode), center, sample_rate: rate, ..Default::default() };
    let station = Station::default();
    let mut req = Requests::default();
    let mut cx = PanelCtx {
        snapshot: &snap, new_decodes: &[], new_text: &[], mode, center, offset: 0.0,
        station: &station, identify: None, identify_all: None, whole_span: false,
        follow_calls: true, source: None, new_memories: &[], muted: false, requests: &mut req,
    };
    p.tick(&mut cx);
    let mut tap = p.wide.tap();
    let tuning = Tuning { mode, center, offset: 0.0, source_rate: rate, channel_rate: 48_000.0, dc_shift: 0.0 };
    let mut ctx = TapCtx::default();
    assert!(p.wide.wait_idle(Duration::from_secs(5)));
    // Two audio components in the lower sideband of a 7.130 MHz station.
    let samples: Vec<_> = (0..192_000).map(|i| {
        let tone = |hz: f64| Complex32::from_polar(0.25, (std::f64::consts::TAU * hz * i as f64 / rate) as f32);
        tone(29_300.0) + tone(28_100.0)
    }).collect();
    for block in samples.chunks(8192) {
        tap.event(&TapEvent::Iq { samples: block, tuning: &tuning }, &mut ctx);
    }
    assert!(p.wide.wait_idle(Duration::from_secs(30)));
    let until = Instant::now() + Duration::from_secs(3);
    while !cx.requests.follow && Instant::now() < until {
        p.tick(&mut cx);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(cx.requests.follow);
    assert_eq!(cx.requests.offset, Some(30_000.0));
}

#[test]
fn identify_all_starts_and_the_switch_stops_the_search() {
    let mut p = search();
    assert_eq!(tick(&mut p, None).search_on, Some(false));
    assert_eq!(p.plan.target, None);
    assert_eq!(tick(&mut p, Some(true)).search_on, Some(true));
    assert!(p.plan.target.is_some(), "the worker runs the search");
    // it stays on from frame to frame (and in any mode) until it is stopped
    assert_eq!(tick(&mut p, None).search_on, Some(true));
    assert_eq!(tick(&mut p, Some(false)).search_on, Some(false));
    assert_eq!(p.plan.target, None, "the worker's search is off");
}

#[test]
fn a_saved_search_does_not_start_at_launch() {
    let mut p = search();
    tick(&mut p, Some(true));
    let saved = p.save().expect("saved");
    // what earlier versions saved: the search on
    let old = r#"{"on":true,"cfg":{"step_hz":25000.0}}"#;
    for s in [saved.as_str(), old] {
        let mut q = search();
        q.load(s);
        assert_eq!(tick(&mut q, None).search_on, Some(false), "{s}");
        assert_eq!(q.plan.target, None, "{s}");
    }
    // the settings stay
    let mut q = search();
    q.load(old);
    assert_eq!(q.cfg.step_hz, 25_000.0);
}

/// DMR with Whole span on, then "Identify all signals": every carrier is classified first, none is given DMR
/// before it is identified (the review's "Identify all can silently skip classification").
#[test]
fn identify_all_is_not_skipped_by_a_forced_mode() {
    let mut p = search();
    tick_in(&mut p, None, ModeId("dmr"), true);
    assert_eq!(p.plan.target.as_ref().map(|a| a.force.as_str()), Some("dmr"), "Whole span alone forces the mode");
    tick_in(&mut p, Some(true), ModeId("dmr"), true);
    assert_eq!(p.plan.target.as_ref().map(|a| a.force.as_str()), Some(""), "Identify all classifies");
    tick_in(&mut p, Some(false), ModeId("dmr"), true);
    assert_eq!(p.plan.target.as_ref().map(|a| a.force.as_str()), Some("dmr"));
}

#[test]
fn retry_only_the_latest_search_and_keep_edits_until_apply() {
    let mut plan = SearchPlan::default();
    let mut cfg = AutoConfig::default();
    cfg.known.push((98e6, "fm".into()));
    plan.update(&cfg, Some("usb"), false);
    plan.send(|_| false);
    assert!(plan.pending);
    cfg.known.clear();
    plan.update(&cfg, Some("lsb"), false);
    plan.send(|request| {
        let sent = request.unwrap();
        assert_eq!(sent.force, "lsb");
        assert_eq!(sent.known.len(), 1);
        true
    });
    plan.update(&cfg, Some("lsb"), false);
    plan.send(|_| panic!("unchanged frame resubmitted"));
    plan.update(&cfg, Some("lsb"), true);
    plan.send(|request| request.unwrap().known.is_empty());
    assert!(!plan.pending);
    plan.update(&cfg, None, false);
    plan.send(|request| request.is_some());
    assert!(plan.pending);
    plan.update(&cfg, None, false);
    plan.send(|request| request.is_none());
    assert!(!plan.pending);
}
