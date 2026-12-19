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
fn identify_all_starts_and_the_switch_stops_the_search() {
    let mut p = search();
    assert_eq!(tick(&mut p, None).search_on, Some(false));
    assert_eq!(p.applied, None);
    assert_eq!(tick(&mut p, Some(true)).search_on, Some(true));
    assert!(p.applied.is_some(), "the worker runs the search");
    // it stays on from frame to frame (and in any mode) until it is stopped
    assert_eq!(tick(&mut p, None).search_on, Some(true));
    assert_eq!(tick(&mut p, Some(false)).search_on, Some(false));
    assert_eq!(p.applied, None, "the worker's search is off");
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
        assert_eq!(q.applied, None, "{s}");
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
    assert_eq!(p.applied.as_ref().map(|a| a.force.as_str()), Some("dmr"), "Whole span alone forces the mode");
    tick_in(&mut p, Some(true), ModeId("dmr"), true);
    assert_eq!(p.applied.as_ref().map(|a| a.force.as_str()), Some(""), "Identify all classifies");
    tick_in(&mut p, Some(false), ModeId("dmr"), true);
    assert_eq!(p.applied.as_ref().map(|a| a.force.as_str()), Some("dmr"));
}
