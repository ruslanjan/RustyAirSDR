// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Who owns a capture's result, how a request ends (stop, end of file,
//! retune), and the slice kept around one signal: the same answer as the
//! whole span gives, whatever the size of the engine's blocks.

use super::*;
use crate::sigid::mode_tests::in_span;
use rusty_air_sdr_core::ModeId;
use std::time::{Duration, Instant};

const CENTER: f64 = 392.75e6;

fn tuning(center: f64, rate: f64) -> Tuning {
    Tuning {
        mode: ModeId("fm"),
        center,
        offset: 0.0,
        source_rate: rate,
        channel_rate: 48e3,
        dc_shift: 0.0,
    }
}

/// A tone `hz` from the centre in a little noise.
fn tone(n: usize, rate: f64, hz: f64) -> Vec<Complex32> {
    let nz = crate::sigid::tests::noise(n, 0.003, 9);
    (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * hz * i as f64 / rate;
            Complex32::new(a.cos() as f32, a.sin() as f32) * 0.3 + nz[i]
        })
        .collect()
}

fn feed(tap: &mut IdentifierTap, x: &[Complex32], t: &Tuning, block: usize) {
    for ch in x.chunks(block) {
        tap.event(
            &TapEvent::Iq {
                samples: ch,
                tuning: t,
            },
            &mut TapCtx::default(),
        );
    }
}

fn wait_done(cap: &Capture) -> Arc<CaptureResult> {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        match cap.state() {
            CaptureState::Done(r) => return r,
            CaptureState::Failed(f) => panic!("failed: {f:?}"),
            _ => {}
        }
        assert!(Instant::now() < end, "{:?}", cap.state());
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_idle_workers(cap: &Capture) {
    let end = Instant::now() + Duration::from_secs(60);
    while cap.busy() > 0 {
        assert!(Instant::now() < end, "the worker never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn an_older_job_never_answers_a_newer_request() {
    let rate = 250e3;
    let x = tone(250_000, rate, 40e3);
    let t = tuning(100e6, rate);
    let cap = Capture::new();
    let mut tap = cap.tap();
    cap.start(Job::All { max_n: 4 }, 0.5, None);
    feed(&mut tap, &x, &t, 16_384);
    assert!(matches!(
        cap.state(),
        CaptureState::Working | CaptureState::Done(_)
    ));
    // a new request before any of its samples came: the +40 kHz answer of
    // the old job must not show
    cap.start(
        Job::At {
            hz: -60e3,
            width_hz: 12.5e3,
        },
        0.5,
        Some(100e6),
    );
    wait_idle_workers(&cap);
    assert!(
        matches!(cap.state(), CaptureState::Collecting(p) if p == 0.0),
        "{:?}",
        cap.state()
    );
    // its own samples: its own answer
    feed(&mut tap, &x, &t, 16_384);
    let r = wait_done(&cap);
    assert_eq!(
        r.job,
        Job::At {
            hz: -60e3,
            width_hz: 12.5e3
        }
    );
    assert_eq!(r.requested_rf, Some(100e6 - 60e3));
    assert!(
        (r.found[0].0.centre_hz + 60e3).abs() < 15e3,
        "{:?}",
        r.found[0].0
    );
}

#[test]
fn a_cancel_is_not_undone_by_the_job_that_ran() {
    let rate = 250e3;
    let x = tone(250_000, rate, 40e3);
    let cap = Capture::new();
    let mut tap = cap.tap();
    cap.start(Job::All { max_n: 4 }, 0.5, None);
    feed(&mut tap, &x, &tuning(100e6, rate), 24_000);
    cap.cancel();
    wait_idle_workers(&cap);
    assert!(
        matches!(cap.state(), CaptureState::Idle),
        "{:?}",
        cap.state()
    );
}

#[test]
fn workers_are_bounded_and_the_newest_waits() {
    let rate = 250e3;
    let x = tone(250_000, rate, 40e3);
    let t = tuning(100e6, rate);
    let cap = Capture::new();
    let mut tap = cap.tap();
    for _ in 0..5 {
        cap.start(Job::All { max_n: 4 }, 0.5, None);
        feed(&mut tap, &x, &t, 50_000);
        assert!(cap.busy() <= MAX_WORKERS);
    }
    let r = wait_done(&cap);
    assert_eq!(r.found.len(), 1);
    wait_idle_workers(&cap);
}

#[test]
fn the_end_of_a_file_ends_the_request() {
    let rate = 250e3;
    let t = tuning(100e6, rate);
    // half of one second, then the end: identified, and said to be short
    let cap = Capture::new();
    let mut tap = cap.tap();
    cap.start(Job::All { max_n: 4 }, 1.0, None);
    feed(&mut tap, &tone(125_000, rate, 40e3), &t, 16_384);
    assert!(matches!(cap.state(), CaptureState::Collecting(_)));
    tap.event(&TapEvent::EndOfInput, &mut TapCtx::default());
    let r = wait_done(&cap);
    assert_eq!(r.cut, Some(Cut::EndOfInput));
    assert!((r.secs - 0.5).abs() < 0.01, "{}", r.secs);
    // a fifth of it: too little data
    cap.start(Job::All { max_n: 4 }, 1.0, None);
    feed(&mut tap, &tone(50_000, rate, 40e3), &t, 16_384);
    tap.event(&TapEvent::EndOfInput, &mut TapCtx::default());
    match cap.state() {
        CaptureState::Failed(Failure::EndOfInput { got_s, want_s }) => {
            assert!(
                (got_s - 0.2).abs() < 0.01 && want_s == 1.0,
                "{got_s} {want_s}"
            );
        }
        s => panic!("{s:?}"),
    }
}

#[test]
fn a_stop_ends_the_request() {
    let rate = 250e3;
    let cap = Capture::new();
    let mut tap = cap.tap();
    cap.start(Job::All { max_n: 4 }, 1.0, None);
    feed(
        &mut tap,
        &tone(50_000, rate, 40e3),
        &tuning(100e6, rate),
        16_384,
    );
    tap.event(&TapEvent::Stopped, &mut TapCtx::default());
    assert!(
        matches!(cap.state(), CaptureState::Failed(Failure::Stopped)),
        "{:?}",
        cap.state()
    );
    // a block after the stop does not bring it back
    feed(
        &mut tap,
        &tone(50_000, rate, 40e3),
        &tuning(100e6, rate),
        16_384,
    );
    assert!(matches!(
        cap.state(),
        CaptureState::Failed(Failure::Stopped)
    ));
}

#[test]
fn a_retune_keeps_the_frequency_or_ends_the_request() {
    let rate = 1.0e6;
    // the tone at 100.04 MHz
    let at = tone(1_000_000, rate, 40e3);
    let cap = Capture::new();
    let mut tap = cap.tap();
    cap.start(
        Job::At {
            hz: 40e3,
            width_hz: 12.5e3,
        },
        0.5,
        Some(100e6),
    );
    feed(&mut tap, &at[..200_000], &tuning(100e6, rate), 16_384);
    // the radio moves 200 kHz down: the same tone is +240 kHz there
    let moved = tone(1_000_000, rate, 240e3);
    feed(&mut tap, &moved, &tuning(99.8e6, rate), 16_384);
    let r = wait_done(&cap);
    assert_eq!(r.center, 99.8e6);
    assert_eq!(r.requested_rf, Some(100.04e6));
    let rf = r.center + r.found[0].1.f.centre_hz;
    assert!((rf - 100.04e6).abs() < 1e3, "{rf}");
    // moved so far that it left the span: interrupted, not another station
    cap.start(
        Job::At {
            hz: 40e3,
            width_hz: 12.5e3,
        },
        0.5,
        Some(100e6),
    );
    feed(&mut tap, &at[..200_000], &tuning(100e6, rate), 16_384);
    feed(&mut tap, &at[..200_000], &tuning(105e6, rate), 16_384);
    assert!(
        matches!(cap.state(), CaptureState::Failed(Failure::Retuned)),
        "{:?}",
        cap.state()
    );
    // "all signals" of a span that moved: interrupted
    cap.start(Job::All { max_n: 4 }, 0.5, None);
    feed(&mut tap, &at[..200_000], &tuning(100e6, rate), 16_384);
    tap.event(
        &TapEvent::Tuned(&tuning(100.1e6, rate)),
        &mut TapCtx::default(),
    );
    assert!(
        matches!(cap.state(), CaptureState::Failed(Failure::Retuned)),
        "{:?}",
        cap.state()
    );
}

#[test]
fn a_span_request_is_bound_to_the_click_even_before_the_first_block() {
    for job in [Job::All { max_n: 4 }, Job::One { lo_hz: 0.0, hi_hz: 0.0 }] {
        let cap = Capture::new();
        cap.start(job, 0.5, Some(CENTER));
        feed(
            &mut cap.tap(),
            &[Complex32::default(); 128],
            &tuning(CENTER + 1e6, 250e3),
            128,
        );
        assert!(matches!(cap.state(), CaptureState::Failed(Failure::Retuned)));
    }
}

#[test]
fn a_wrapped_carrier_does_not_take_the_last_place_in_identify_all() {
    let rate = 250e3;
    let mut t = tuning(CENTER, rate);
    t.dc_shift = 40e3; // only up to +85 kHz is real
    let mut x = tone(80_000, rate, 100e3);
    for (v, weaker) in x.iter_mut().zip(tone(80_000, rate, -40e3)) {
        *v += weaker * 0.25;
    }
    let cap = Capture::new();
    cap.start(Job::All { max_n: 1 }, 0.3, Some(CENTER));
    feed(&mut cap.tap(), &x, &t, 4096);
    let r = wait_done(&cap);
    assert_eq!(r.found.len(), 1);
    assert!((r.found[0].0.centre_hz + 40e3).abs() < 1e3);
}

#[test]
fn the_tuned_channel_ignores_a_stronger_carrier_beyond_the_valid_edge() {
    let rate = 1e6;
    for side in [-1.0, 1.0] {
        let mut t = tuning(CENTER, rate);
        t.dc_shift = side * 100e3;
        let mut x = tone(650_000, rate, side * 402e3);
        let hz = side * 398e3;
        for (v, weaker) in x.iter_mut().zip(tone(650_000, rate, hz)) {
            *v += weaker * 0.25;
        }
        let cap = Capture::new();
        cap.start(Job::At { hz, width_hz: 12.5e3 }, 0.6, Some(CENTER));
        feed(&mut cap.tap(), &x, &t, 4096);
        let r = wait_done(&cap);
        let (reg, id) = &r.found[0];
        assert!(id.f.valid && (id.f.centre_hz - hz).abs() < 500.0, "{reg:?} {}", id.headline);
        let (lo, hi) = t.valid_span();
        assert!(reg.lo_hz >= lo && reg.hi_hz <= hi, "{reg:?}");
    }
}

#[test]
fn one_signal_gets_its_seconds_at_a_wide_rate() {
    // 10 MS/s: the whole span holds 0.42 s; one narrow signal gets all 2 s
    let (want, got, keep) = plan_seconds(
        &Job::At {
            hz: 1e6,
            width_hz: 12.5e3,
        },
        2.0,
        10e6,
    );
    assert_eq!(want, 2.0);
    assert!((got - 2.0).abs() < 1e-3 && keep < 1e6, "{got} {keep}");
    let (_, got, keep) = plan_seconds(&Job::All { max_n: 12 }, 2.0, 10e6);
    assert!((got - MAX_SAMPLES as f64 / 10e6).abs() < 1e-6 && keep == 10e6);
    // automatic seconds
    let (want, _, _) = plan_seconds(&Job::All { max_n: 12 }, 0.0, 2.4e6);
    assert!((want - sigid::capture_seconds(2.4e6)).abs() < 1e-9);
}

#[test]
fn the_slice_names_tetra_as_the_whole_span_does_whatever_the_block_size() {
    let (rate, off) = (2.4e6, -300e3);
    let x = in_span("tetra", rate, off, 15.0, 2.0);
    let direct = sigid::identify_at(&x, rate, CENTER, off, 25e3, &sigid::RadioInfo::default());
    assert_eq!(
        direct.1.cands[0].mode,
        Some(ModeId("tetra")),
        "{}",
        sigid::to_text(&direct.1)
    );
    for block in [4096, 16_384, 24_000] {
        let cap = Capture::new();
        let mut tap = cap.tap();
        cap.start(
            Job::At {
                hz: off,
                width_hz: 25e3,
            },
            1.9,
            Some(CENTER),
        );
        feed(&mut tap, &x, &tuning(CENTER, rate), block);
        let r = wait_done(&cap);
        assert!(
            r.slice_rate.is_some_and(|s| s < rate / 2.0),
            "a slice is kept"
        );
        // 1.9 s: more than the 4 Mi samples (1.75 s) of the whole span
        assert!((r.secs - 1.9).abs() < 0.01, "{block}: {} s", r.secs);
        let (reg, res) = &r.found[0];
        assert_eq!(
            res.cands[0].mode,
            Some(ModeId("tetra")),
            "{block}: {}",
            sigid::to_text(res)
        );
        assert!(
            res.cands[0].decodes.is_some_and(|d| d > 0),
            "{block}: its decoder reads the slice: {}",
            sigid::to_text(res)
        );
        assert!(
            (res.f.centre_hz - off).abs() < 2e3,
            "{block}: {}",
            res.f.centre_hz
        );
        assert!(
            (reg.centre_hz - direct.0.centre_hz).abs() < 3e3,
            "{block}: {reg:?} vs {:?}",
            direct.0
        );
        assert!(
            (res.f.sym_rate - direct.1.f.sym_rate).abs() < 10.0,
            "{block}"
        );
    }
}

#[test]
fn a_selection_is_cut_out_while_collecting() {
    let (rate, off) = (2.4e6, 300e3);
    let x = in_span("tetra", rate, off, 15.0, 1.0);
    let cap = Capture::new();
    let mut tap = cap.tap();
    cap.start(
        Job::One {
            lo_hz: off - 20e3,
            hi_hz: off + 20e3,
        },
        0.9,
        Some(CENTER),
    );
    feed(&mut tap, &x, &tuning(CENTER, rate), 24_000);
    let r = wait_done(&cap);
    assert!(r.slice_rate.is_some());
    let (reg, res) = &r.found[0];
    assert_eq!((reg.lo_hz, reg.hi_hz), (off - 20e3, off + 20e3));
    assert_eq!(
        res.cands[0].mode,
        Some(ModeId("tetra")),
        "{}",
        sigid::to_text(res)
    );
    assert!((res.f.centre_hz - off).abs() < 2e3);
}

#[test]
fn a_frequency_outside_the_span_is_said_so() {
    let rate = 250e3;
    let cap = Capture::new();
    let mut tap = cap.tap();
    cap.start(
        Job::At {
            hz: 0.0,
            width_hz: 12.5e3,
        },
        0.5,
        Some(101e6),
    );
    feed(
        &mut tap,
        &tone(20_000, rate, 0.0),
        &tuning(100e6, rate),
        16_384,
    );
    assert!(
        matches!(cap.state(), CaptureState::Failed(Failure::OutsideSpan)),
        "{:?}",
        cap.state()
    );
}
