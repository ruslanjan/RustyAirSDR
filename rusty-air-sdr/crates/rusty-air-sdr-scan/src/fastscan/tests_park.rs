// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The scan stays on a step to name a signal: the samples that go to the
//! identifier are a gapless piece of what the radio gave, whatever the size
//! of the blocks, and no hit is left unnamed without a word.

use super::tests_tap::{World, clock, run, start};
use super::*;
use rusty_air_sdr_core::Complex32;

const RATE: f64 = 1e6;
/// The old centre after a retune, as long as in the other tests (8 ms).
const LAG: usize = 8_000;

fn captures(h: &FastScanHandle) -> Vec<Capture> {
    h.take_events(100_000)
        .into_iter()
        .filter_map(|e| match e {
            FastScanEvent::Capture(c) => Some(*c),
            _ => None,
        })
        .collect()
}

/// Where `x` is in `stream` as one gapless piece.
fn find_piece(stream: &[Complex32], x: &[Complex32]) -> Option<usize> {
    let i = stream.iter().position(|s| *s == x[0])?;
    (stream.get(i..i + x.len()) == Some(x)).then_some(i)
}

fn parked_scan(len: usize, speed: ScanSpeed) -> (World, Vec<Capture>) {
    let (c, t) = clock();
    let (mut tap, h) = FastScanTap::with_clock(c);
    let mut w = World::new(&[(100.5e6, 0.05)], 99e6, true);
    (w.len, w.rate, w.keep, w.lag) = (len, RATE, true, LAG);
    let mut s = start("100-101", 2);
    s.speed = speed;
    s.park.identify = true;
    assert!(h.start(s));
    run(&mut tap, &h, &mut w, &t, 4_000_000 / len + 2000);
    assert!(!h.snapshot().running);
    let caps = captures(&h);
    (w, caps)
}

#[test]
fn a_named_signal_gets_every_sample_of_the_stay() {
    for len in [4096, 16_384, 24_000] {
        for speed in [ScanSpeed::Fast, ScanSpeed::Normal] {
            let (w, caps) = parked_scan(len, speed);
            let ids: Vec<_> = caps
                .iter()
                .filter_map(|c| match c {
                    Capture::Identify {
                        samples,
                        rate_hz,
                        freq_hz,
                        session,
                        hit,
                        ..
                    } => Some((samples, *rate_hz, *freq_hz, *session, *hit)),
                    _ => None,
                })
                .collect();
            assert_eq!(ids.len(), 1, "{len} {speed:?}: {caps:?}");
            let (x, rate, f, session, hit) = ids[0];
            assert_eq!((rate, session), (RATE, 1));
            assert!(hit > 0 && (f - 100.5e6).abs() < 5e3, "{f}");
            // 2 s, as the identifier panel takes: not half of it after a time-out
            assert_eq!(x.len(), 2_000_000, "{len} {speed:?}");
            assert!(
                find_piece(&w.kept, x).is_some(),
                "{len} {speed:?}: the capture has gaps"
            );
            assert!(
                !caps
                    .iter()
                    .any(|c| matches!(c, Capture::NotIdentified { .. }))
            );
        }
    }
}

#[test]
fn clearing_channels_discards_the_in_progress_identification() {
    let (c, t) = clock();
    let (mut tap, h) = FastScanTap::with_clock(c);
    let mut w = World::new(&[(100.5e6, 0.05)], 99e6, true);
    (w.rate, w.lag) = (RATE, LAG);
    let mut s = start("100-101", 0);
    s.park.identify = true;
    h.start(s);
    run(&mut tap, &h, &mut w, &t, 40);
    let old = h.snapshot().channels[0].hit.id;
    h.send(FastScanCmd::ClearChannels);
    run(&mut tap, &h, &mut w, &t, 220);
    let fresh = h.snapshot().channels[0].hit.id;
    assert_ne!(fresh, old, "a queued name still refers to the old hit");
    let ids: Vec<_> = captures(&h).into_iter().filter_map(|c| match c {
        Capture::Identify { hit, .. } => Some(hit),
        _ => None,
    }).collect();
    assert_eq!(ids, [fresh]);
}

#[test]
fn the_identifier_gets_one_continuous_capture_with_its_own_tuning() {
    let (c, t) = clock();
    let (mut tap, h) = FastScanTap::with_clock(c);
    let mut w = World::new(&[(100.5e6, 0.05)], 99e6, true);
    (w.rate, w.lag, w.keep) = (RATE, LAG, true);
    let mut s = start("100-101", 0);
    s.park.identify = true;
    h.start(s);
    run(&mut tap, &h, &mut w, &t, 40);
    tap.step(&rusty_air_sdr_engine::TapEvent::Started, &mut Vec::new());
    run(&mut tap, &h, &mut w, &t, 40);
    w.dc_shift = 35e3;
    w.kept.clear();
    run(&mut tap, &h, &mut w, &t, 220);
    let caps = captures(&h);
    let interrupted = caps.iter().filter(|c| matches!(c, Capture::NotIdentified { .. })).count();
    assert_eq!(interrupted, 2);
    let (shift, x) = caps.iter().find_map(|c| match c {
        Capture::Identify { dc_shift, samples, .. } => Some((*dc_shift, samples)),
        _ => None,
    }).expect("name it again with the new tuning");
    assert_eq!(shift, w.dc_shift);
    assert!(find_piece(&w.kept, x).is_some());
}

#[test]
fn a_retune_during_the_stay_names_the_signal_at_the_next_look() {
    let (c, t) = clock();
    let (mut tap, h) = FastScanTap::with_clock(c);
    let mut w = World::new(&[(100.5e6, 0.05)], 99e6, true);
    (w.len, w.rate, w.keep, w.lag) = (16_384, RATE, true, LAG);
    let mut s = start("100-101", 0);
    s.park.identify = true;
    h.start(s);
    run(&mut tap, &h, &mut w, &t, 40);
    let at = w.centre;
    // someone else moves the radio for a moment
    w.centre = 120e6;
    run(&mut tap, &h, &mut w, &t, 3);
    w.centre = at;
    run(&mut tap, &h, &mut w, &t, 400);
    h.stop();
    run(&mut tap, &h, &mut w, &t, 3);
    let caps = captures(&h);
    let why = caps.iter().find_map(|c| match c {
        Capture::NotIdentified { why, .. } => Some(why.clone()),
        _ => None,
    });
    assert!(why.is_some_and(|w| w.contains("retuned")), "{caps:?}");
    let x = caps
        .iter()
        .find_map(|c| match c {
            Capture::Identify { samples, .. } => Some(samples),
            _ => None,
        })
        .expect("named after the retune");
    assert_eq!(x.len(), 2_000_000);
    assert!(
        find_piece(&w.kept, x).is_some(),
        "no samples of the other centre in it"
    );
}

#[test]
fn two_new_signals_are_both_named_and_a_channel_can_be_named_again() {
    let (c, t) = clock();
    let (mut tap, h) = FastScanTap::with_clock(c);
    let mut w = World::new(&[(100.3e6, 0.05), (100.6e6, 0.05)], 99e6, true);
    (w.len, w.rate, w.lag) = (16_384, RATE, LAG);
    let mut s = start("100-101", 0);
    s.park.identify = true;
    h.start(s);
    run(&mut tap, &h, &mut w, &t, 600);
    let named = |caps: &[Capture]| -> Vec<u64> {
        caps.iter()
            .filter_map(|c| match c {
                Capture::Identify { hit, .. } => Some(*hit),
                _ => None,
            })
            .collect()
    };
    let caps = captures(&h);
    let first = named(&caps);
    assert_eq!(
        first.len(),
        2,
        "both new signals of one step are named: {first:?}"
    );
    // the list's "Name again"
    h.send(FastScanCmd::Identify(first[1]));
    run(&mut tap, &h, &mut w, &t, 300);
    assert_eq!(named(&captures(&h)), vec![first[1]]);
    // a new start is a new session
    h.stop();
    run(&mut tap, &h, &mut w, &t, 3);
    let mut s = start("100-101", 1);
    s.park.identify = true;
    h.start(s);
    run(&mut tap, &h, &mut w, &t, 600);
    let caps = captures(&h);
    assert!(
        caps.iter()
            .any(|c| matches!(c, Capture::Identify { session: 2, .. })),
        "{caps:?}"
    );
}
