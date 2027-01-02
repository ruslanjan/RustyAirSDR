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
