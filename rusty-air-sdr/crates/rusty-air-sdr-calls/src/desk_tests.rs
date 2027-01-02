// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;
use crate::CallHistory;
use rusty_air_sdr_core::{Decode, ModeId};
use std::time::Instant;

fn history(n: usize) -> CallHistory {
    let mut panel = CallHistory::with_desk(CallDesk::default());
    for id in 1..=n {
        panel.push(&[Decode::new(ModeId("tetra"), "call")
            .field("call_id", id)
            .field("network", "test")
            .field("timeslot", 3)
            .field("talkgroup", id)
            .field("voice_frames", 25)
            .field("duration_s", "1.0")
            .field("errors_pct", "0.1")
            .field("wide_freq_hz", 394000000)]);
    }
    assert_eq!(panel.len(), n);
    panel
}

#[test]
fn stable_and_shifted_rows_reuse_owned_fields_and_publish_edits() {
    let mut panel = history(5);
    let now = SystemTime::now();
    let desk = panel.desk.clone().unwrap();
    panel.publish(now);
    let original = desk.lock().calls[2].details.as_ptr();
    panel.publish(now);
    assert_eq!(desk.lock().calls[2].details.as_ptr(), original);
    for id in [2, 4] {
        let c = panel.find_mut(id).unwrap();
        c.note = "edited".into();
        c.encrypted = true;
        c.wide_stream = Some(format!("wide:tetra:1:3:{id}"));
    }
    panel.publish(now);
    assert_eq!(
        desk.lock().calls,
        panel.calls().cloned().collect::<Vec<_>>()
    );
    panel.find_mut(3).unwrap().keep = true;
    panel.publish(now);
    let kept = desk.lock().calls[2].details.as_ptr();
    panel.clear_matching(false);
    panel.publish(now);
    let d = desk.lock();
    assert_eq!(d.calls.len(), 1);
    assert_eq!(d.calls[0].details.as_ptr(), kept);
    assert_eq!(d.calls[0].id, 3);
}

#[test]
fn publication_tracks_tape_lifetime_and_clock_changes_without_new_events() {
    let mut panel = history(6);
    let desk = panel.desk.clone().unwrap();
    let now = SystemTime::now();
    for c in &mut panel.calls {
        c.last = now - HOLD - Duration::from_secs(1);
    }
    panel.find_mut(1).unwrap().active = true;
    panel.find_mut(3).unwrap().last = now - HOLD;
    panel.find_mut(5).unwrap().last = now + Duration::from_secs(60);
    let ids = || desk.lock().calls.iter().map(|c| c.id).collect::<Vec<_>>();
    panel.publish(now);
    assert_eq!(ids(), [1, 3, 5]);
    desk.lock().tapes.insert(
        2,
        Tape {
            secs: 0.8,
            ..Default::default()
        },
    );
    panel.publish(now);
    assert_eq!(ids(), [1, 2, 3, 5]);
    desk.lock().tapes.clear();
    panel.publish(now + Duration::from_secs(1));
    assert_eq!(ids(), [1, 5]);
    panel.publish(now - Duration::from_secs(2));
    assert_eq!(ids(), [1, 2, 3, 4, 5, 6]);
    panel.clear_matching(false);
    panel.publish(now);
    assert!(ids().is_empty());
}

/// Manual wall-clock comparison with the previous full copy and linear
/// lookup. No timing threshold in CI. Use a release build and one test thread.
#[test]
#[ignore = "manual call history timing"]
fn time_call_history() {
    use std::hint::black_box;
    fn measure(mut run: impl FnMut()) -> (u128, u128) {
        let mut times = Vec::new();
        for i in 0..110 {
            let t = Instant::now();
            run();
            if i >= 10 {
                times.push(t.elapsed().as_nanos());
            }
        }
        times.sort_unstable();
        (times[49], times[94])
    }
    for n in [100, 2000] {
        let panel = history(n);
        let baseline = CallDesk::default();
        let now = SystemTime::now();
        let full = measure(|| {
            let mut d = baseline.lock();
            let held = |c: &Call| d.tapes.get(&c.id).is_some_and(|t| t.secs > 0.0);
            d.calls = panel
                .calls()
                .filter(|c| {
                    c.active
                        || now.duration_since(c.last).is_ok_and(|t| t <= HOLD)
                        || c.last > now
                        || held(c)
                })
                .cloned()
                .collect();
            black_box(&d.calls);
        });
        let reuse = measure(|| panel.publish(black_box(now)));
        assert_eq!(
            baseline.lock().calls,
            panel.desk.as_ref().unwrap().lock().calls
        );
        let ids = panel.visible_ids(false);
        let scan = measure(|| {
            for &id in &ids {
                black_box(panel.calls().find(|c| c.id == id));
            }
        });
        let binary = measure(|| {
            for &id in &ids {
                black_box(panel.find(id));
            }
        });
        println!(
            "rows {n} p50/p95 ns per full pass, publication {full:?} -> {reuse:?}, lookup {scan:?} -> {binary:?}"
        );
    }
}

#[test]
fn displayed_calls_follow_annotations_filters_and_clear() {
    let mut h = history(6);
    let original = h.displayed_ids(true);
    assert_eq!(original.as_ref(), h.visible_ids(true));
    h.tick(SystemTime::now());
    assert!(Arc::ptr_eq(&original, &h.displayed_ids(true)));
    h.search = "stAtIon".into();
    assert!(h.displayed_ids(true).is_empty());
    let (keep, note, _) = h.annotations_mut(2).unwrap();
    *keep = true;
    *note = "Station".into();
    assert_eq!(&*h.displayed_ids(true), &[2]);
    h.only_kept = true;
    h.search.clear();
    assert_eq!(&*h.displayed_ids(true), &[2]);
    h.only_kept = false;
    h.mode = Some(ModeId("ais"));
    assert!(h.displayed_ids(true).is_empty());
    h.all_modes = true;
    assert_eq!(h.displayed_ids(true).len(), 6);
    h.push(&[Decode::new(ModeId("dmr"), "call").field("talkgroup", 55)]);
    assert_eq!(h.displayed_ids(false).len(), 7);
    assert_eq!(h.displayed_ids(true).len(), 6);
    h.clear_matching(true);
    assert_eq!(&*h.displayed_ids(true), &[2]);
    assert_eq!(original.len(), 6, "prior immutable snapshot is unchanged");
}

#[test]
fn cached_longest_sort_tracks_live_time_and_expiry() {
    use crate::Sort;
    let mut h = history(2);
    let now = SystemTime::now();
    h.scope(true, Some(ModeId("tetra")), 390e6);
    let mut d = Decode::new(ModeId("tetra"), "voice").field("talkgroup", 99).field("voice","on");
    d.time = now;
    h.push(&[d]);
    h.sort = Sort::Longest;
    assert_ne!(h.displayed_ids(false)[0], 3);
    h.sort = Sort::Newest;
    h.tick(now + Duration::from_secs(2));
    h.sort = Sort::Longest;
    assert_eq!(h.displayed_ids(false)[0], 3);
    h.only_active = true;
    assert_eq!(&*h.displayed_ids(false), &[3]);
    h.tick(now + Duration::from_secs(3600));
    assert!(h.displayed_ids(false).is_empty());
    h.only_active = false;
    assert_ne!(h.displayed_ids(false)[0], 3);
    h.desk.as_ref().unwrap().lock().tapes.insert(3, Tape { secs: 8., ..Default::default() });
    h.tick(now + Duration::from_secs(3601));
    assert_eq!(h.displayed_ids(false)[0], 3);
    h.only_active = true;
    h.push(&[Decode::new(ModeId("tetra"), "new").field("talkgroup", 7)]);
    assert_eq!(h.displayed_ids(false).len(), 1);
    h.scope(false, None, 0.);
    assert!(h.displayed_ids(false).is_empty());
}

#[test]
#[ignore = "manual filtered timeline timings"]
fn measure_timeline_filter() {
    use std::hint::black_box;
    for n in [100, 2000] {
        let mut h = history(n);
        h.search = "tetra ended".into();
        let expected = h.visible_ids(true);
        assert_eq!(expected.len(), n);
        let mut times = Vec::new();
        for i in 0..110 {
            let t = Instant::now();
            let fresh = black_box(h.visible_ids(true));
            let before = t.elapsed().as_nanos();
            let t = Instant::now();
            let cached = black_box(h.displayed_ids(true));
            let after = t.elapsed().as_nanos();
            assert_eq!(fresh, &*cached);
            if i >= 10 { times.push((before, after)); }
        }
        times.sort_unstable();
        let old = (times[49].0, times[94].0);
        times.sort_unstable_by_key(|t| t.1);
        println!("{n} rows, p50/p95 ns {old:?} -> {:?}", (times[49].1, times[94].1));
    }
}

#[test]
fn live_search_tracks_changes_on_old_rows() {
    let mut h = history(20);
    h.scope(true, Some(ModeId("tetra")), 390e6);
    let event = || Decode::new(ModeId("tetra"), "voice").field("call_id", 80).field("voice", "on");
    h.search = "active".into();
    assert!(h.displayed_ids(true).is_empty());
    h.push(&[event()]);
    assert_eq!(&*h.displayed_ids(true), &[21]);
    h.scope(false, None, 0.);
    assert!(h.displayed_ids(true).is_empty());
    h.scope(true, Some(ModeId("tetra")), 390e6);
    h.push(&[event()]);
    assert_eq!(&*h.displayed_ids(true), &[22]);
    h.tick(SystemTime::now() + Duration::from_secs(3600));
    assert!(h.displayed_ids(true).is_empty());
    h.search = "ridge".into();
    assert!(h.displayed_ids(true).is_empty());
    h.annotations_mut(12).unwrap().2.push_str("RIDGE");
    assert_eq!(&*h.displayed_ids(true), &[12]);
    h.annotations_mut(12).unwrap().2.clear();
    assert!(h.displayed_ids(true).is_empty());
    h.push(&[event().field("talkgroup", "ridge")]);
    assert_eq!(h.displayed_ids(true).len(), 1);
    h.clear_matching(true);
    assert!(h.displayed_ids(true).is_empty());
}

#[test]
#[ignore = "manual live selection timings"]
fn measure_live_search() {
    let mut h = history(2000);
    h.search = "tetra ended".into();
    let mut times = Vec::new();
    for i in 0..110 {
        h.push(&[Decode::new(ModeId("tetra"), "call").field("call_id", 5000+i)
            .field("talkgroup", i+1).field("duration_s", "1.0")]);
        let t = Instant::now();
        let cached = h.displayed_ids(true);
        let elapsed = t.elapsed().as_nanos();
        assert_eq!(cached.as_ref(), h.visible_ids(true));
        if i >= 10 { times.push(elapsed); }
    }
    times.sort_unstable();
    println!("live search p50 {} p95 {} ns", times[49], times[94]);
}

#[test]
fn release_preserves_voice_evidence_without_claiming_replay() {
    use crate::activity::Reception;
    let mut h = CallHistory::default();
    let event = || Decode::new(ModeId("tetra"), "call").field("call_id", 7).field("timeslot", 2);
    h.push(&[event().field("event", "set-up")]);
    assert_eq!(h.find(1).unwrap().reception(false), Reception::Signalling);
    h.push(&[event().field("voice", "on"), event().field("released", "yes")]);
    let row = h.find(1).unwrap();
    assert!(!row.voice && !row.active);
    assert_eq!(row.reception(false), Reception::Voice);
    assert_eq!(row.reception(true), Reception::Replay);
    h.push(&[Decode::new(ModeId("tetra"), "end").field("call_id", 8)
        .field("duration_s", "1").field("voice_frames", 5)]);
    assert_eq!(h.find(2).unwrap().reception(false), Reception::Voice);
    h.push(&[Decode::new(ModeId("tetra"), "call").field("call_id", 9).field("encrypted", "yes")]);
    assert_eq!(h.find(3).unwrap().reception(true), Reception::Encrypted);
}
