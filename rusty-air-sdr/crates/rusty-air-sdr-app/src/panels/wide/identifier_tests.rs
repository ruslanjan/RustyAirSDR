// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Headless kittest tests of the Signal identifier window: what it shows
//! for a TETRA carrier and what its buttons ask the app to do.

use super::*;
use crate::panels::Requests;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use rusty_air_sdr_core::Complex32;
use rusty_air_sdr_engine::Snapshot;
use rusty_air_sdr_engine::Tap as _;

const RATE: f64 = 2.0e6;
const CENTER: f64 = 392.75e6;
const OFF: f64 = 25e3;

struct State {
    panel: Identifier,
    /// Where the radio is now.
    center: f64,
    req: Requests,
    /// The spectrum and the centre that it was made at.
    spectrum: (Vec<f32>, f64),
    /// The engine reads a source.
    running: bool,
}

/// The TETRA test signal `OFF` Hz from the centre of a 2 MHz span, in noise.
fn tetra_span() -> Vec<Complex32> {
    let info = registry::info(ModeId("tetra")).expect("the tetra mode");
    let mut g = registry::generator(info.id).expect("its generator");
    let mut x = vec![Complex32::default(); (info.sample_rate * 1.6) as usize];
    g.generate(&mut x);
    let (mut y, mut z) = (Vec::new(), Vec::new());
    rusty_air_sdr_dsp::Resampler::new(info.sample_rate, RATE).process(&x, &mut y);
    rusty_air_sdr_dsp::Mixer::new(RATE, OFF).process(&y, &mut z);
    let mut s = 0x2545_F491_4F6C_DD1Du64;
    for v in &mut z {
        let mut r = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 40) as f32 / (1u64 << 24) as f32 - 0.5
        };
        *v += Complex32::new(r(), r()) * 0.05;
    }
    z
}

fn harness(job: Job, center: f64) -> Harness<'static, State> {
    harness_w(job, center, 520.0)
}

fn harness_w(job: Job, center: f64, width: f32) -> Harness<'static, State> {
    let panel = Identifier::new(Rc::new(Wide::spawn(WideConfig::default())));
    panel.cap.run_now(job, &tetra_span(), CENTER, RATE);
    harness_of(panel, center, true, width)
}

fn harness_of(panel: Identifier, center: f64, running: bool, width: f32) -> Harness<'static, State> {
    let state = State {
        panel,
        center,
        req: Requests::default(),
        spectrum: (Vec::new(), center),
        running,
    };
    Harness::builder()
        .with_size(egui::vec2(width, 900.0))
        .with_accessibility_check(false)
        .build_ui_state(
            |ui, s: &mut State| {
                let snap = Snapshot {
                    center: s.center,
                    sample_rate: RATE,
                    running: s.running,
                    spectrum: s.spectrum.0.clone(),
                    spectrum_at: Some(rusty_air_sdr_engine::SpectrumAt { center: s.spectrum.1, dc_shift: 0.0 }),
                    ..Snapshot::default()
                };
                let st = Station::default();
                let mut cx = PanelCtx {
                    snapshot: &snap,
                    new_decodes: &[],
                    new_text: &[],
                    mode: ModeId("fm"),
                    center: s.center,
                    offset: 0.0,
                    station: &st,
                    identify: None,
                    identify_all: None,
                    whole_span: false,
                    follow_calls: false,
                    muted: false,
                    source: None,
                    new_memories: &[],
                    requests: &mut s.req,
                };
                s.panel.ui(ui, &mut cx);
            },
            state,
        )
}

#[test]
fn tetra_is_named_with_its_confidence_and_decode_tunes_to_it() {
    // "Tuned channel" with the 200 kHz FM broadcast mode set, as in the report
    let mut h = harness(
        Job::At {
            hz: OFF,
            width_hz: 200e3,
        },
        CENTER,
    );
    h.run_steps(3);
    h.get_by_label_contains("Most likely TETRA");
    h.get_by_label_contains("% sure");
    h.get_by_label("decoder reads it");
    // the reasons are open for a single signal
    h.get_by_label_contains("symbol rate 18000 Bd matches");
    h.get_all_by_label("Decode")
        .next()
        .expect("a Decode button")
        .click();
    h.run_steps(2);
    let r = &h.state().req;
    assert_eq!(r.mode, Some(ModeId("tetra")));
    assert!(r.start);
    assert_eq!(r.center, None);
    assert!(
        r.offset.is_some_and(|o| (o - OFF).abs() < 500.0),
        "{:?}",
        r.offset
    );
    h.get_by_label_contains("Decoding 392.77");
}

#[test]
fn the_transponders_stay_at_their_frequencies_when_the_radio_moves() {
    let mut h = harness(Job::At { hz: OFF, width_hz: 200e3 }, CENTER + 1e6);
    // a carrier 400 kHz wide, 300 kHz above the centre of the picture; the radio is 1 MHz further already
    let hz = |i: usize| (i as f64 / 4096.0 - 0.5) * RATE;
    let db = (0..4096).map(|i| if (hz(i) - 300e3).abs() < 200e3 { -40.0 } else { -90.0 }).collect();
    h.state_mut().spectrum = (db, CENTER);
    h.state_mut().panel.tp_min_rs = 100e3;
    h.run_steps(2);
    h.get_by_label("Find transponders").click();
    h.run_steps(2);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while h.state_mut().panel.tps.busy() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.run_steps(1);
    }
    h.get_by_label_contains("393.049");
    h.state_mut().spectrum.1 = CENTER + 1e6;
    h.run_steps(2);
    h.get_by_label_contains("393.049");
}

#[test]
fn tune_follows_a_radio_that_moved() {
    // the radio went 300 kHz up after the capture: the button tunes to the
    // signal's frequency, not to its old offset
    let mut h = harness(
        Job::One {
            lo_hz: 0.0,
            hi_hz: 0.0,
        },
        CENTER + 300e3,
    );
    h.run_steps(3);
    h.get_all_by_label("Tune")
        .next()
        .expect("a Tune button")
        .click();
    h.run_steps(2);
    let r = &h.state().req;
    assert_eq!(r.mode, None);
    assert!(
        r.offset.is_some_and(|o| (o - (OFF - 300e3)).abs() < 500.0),
        "{:?}",
        r.offset
    );
    // out of the span: the centre moves
    let mut h = harness(
        Job::One {
            lo_hz: 0.0,
            hi_hz: 0.0,
        },
        100e6,
    );
    h.run_steps(3);
    h.get_all_by_label("Tune")
        .next()
        .expect("a Tune button")
        .click();
    h.run_steps(2);
    let r = &h.state().req;
    assert!(
        r.center.is_some_and(|c| (c - (CENTER + OFF)).abs() < 500.0),
        "{:?}",
        r.center
    );
    assert_eq!(r.offset, Some(0.0));
}

#[test]
fn all_signals_lists_each_with_a_confidence() {
    let mut h = harness(Job::All { max_n: 12 }, CENTER);
    h.run_steps(3);
    assert!(h.query_all_by_label_contains("Most likely TETRA").count() == 1);
    assert!(h.query_all_by_label_contains(" %").count() >= 2);
}

#[test]
fn the_capture_buttons_are_off_while_stopped() {
    let panel = Identifier::new(Rc::new(Wide::spawn(WideConfig::default())));
    let mut h = harness_of(panel, CENTER, false, 520.0);
    h.run_steps(2);
    for b in ["Strongest", "Identify tuned", "Identify all signals"] {
        assert!(h.get_by_label(b).accesskit_node().is_disabled(), "{b}");
    }
    h.get_by_label_contains("Start the radio or a recording first");
    // the automatic duration is named, with what it gives at this rate
    h.get_by_label_contains("One signal 2.00 s · All signals 2.00 s");
    h.state_mut().running = true;
    h.run_steps(2);
    assert!(!h.get_by_label("Identify all signals").accesskit_node().is_disabled());
    h.get_by_label("Identify all signals").click();
    h.run_steps(2);
    assert!(matches!(
        h.state().panel.cap.state(),
        CaptureState::Collecting(_)
    ));
    h.get_by_label("Cancel");
}

#[test]
fn a_capture_that_ended_says_why_and_offers_try_again() {
    let panel = Identifier::new(Rc::new(Wide::spawn(WideConfig::default())));
    let mut tap = panel.cap.tap();
    let mut h = harness_of(panel, CENTER, true, 520.0);
    h.run_steps(2);
    h.get_by_label("Identify tuned").click();
    h.run_steps(2);
    // the receiver stops before the samples are there
    tap.event(
        &rusty_air_sdr_engine::TapEvent::Stopped,
        &mut rusty_air_sdr_engine::TapCtx::default(),
    );
    h.run_steps(2);
    h.get_by_label_contains("Stopped: the receiver stopped");
    h.get_by_label("Try again").click();
    h.run_steps(2);
    assert!(matches!(
        h.state().panel.cap.state(),
        CaptureState::Collecting(_)
    ));
}

#[test]
fn the_result_says_what_was_captured_and_where() {
    let mut h = harness(
        Job::At {
            hz: OFF,
            width_hz: 25e3,
        },
        CENTER,
    );
    h.run_steps(3);
    h.get_by_label_contains("s at 392.75");
    h.get_by_label_contains("asked for 392.775");
}

#[test]
fn a_click_on_a_row_selects_it_and_does_not_tune() {
    let mut h = harness(Job::All { max_n: 12 }, CENTER);
    h.run_steps(3);
    // the surest signal is selected: its detail is shown and it is marked on the spectrum
    h.get_by_label("Retry");
    let first = h.state().panel.selected;
    assert!(first.is_some());
    let rows: Vec<String> = h
        .query_all_by(|_| true)
        .filter_map(|n| egui_kittest::kittest::NodeT::accesskit_node(&n).label())
        .filter(|l| l.starts_with("392.") && l.len() == 8)
        .collect();
    let other = rows.iter().find(|l| !l.starts_with("392.77")).cloned();
    if let Some(l) = other {
        h.get_by_label(&l).click();
        h.run_steps(2);
        assert_ne!(h.state().panel.selected, first);
    }
    let r = &h.state().req;
    assert_eq!(
        (r.center, r.offset, r.mode),
        (None, None, None),
        "selecting does not tune"
    );
}

/// The phone: a compact list of finger-sized rows that fit the width; the detail has Tune and Decode.
#[test]
fn a_narrow_window_gets_a_compact_list() {
    let mut h = harness_w(Job::All { max_n: 12 }, CENTER, 380.0);
    h.run_steps(3);
    let rows: Vec<egui::Rect> = h
        .query_all_by(|_| true)
        .filter(|n| {
            egui_kittest::kittest::NodeT::accesskit_node(n)
                .label()
                .is_some_and(|l| l.starts_with("392.") && l.contains("  "))
        })
        .map(|n| n.rect())
        .collect();
    assert!(!rows.is_empty());
    for r in &rows {
        assert!(r.height() >= 40.0 && r.right() <= 380.5, "{r:?}");
    }
    let tune = h.get_by_label("Tune").rect();
    assert!(tune.height() >= 34.0, "{tune:?}");
    h.get_all_by_label("Decode").next().expect("Decode");
}
