// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;
use rusty_air_sdr_core::ModeId;
use rusty_air_sdr_engine::Tuning;
use std::time::{Duration, Instant};

#[test]
fn capture_a_tone_and_identify_it() {
    let cap = Capture::new();
    assert!(matches!(cap.state(), CaptureState::Idle));
    let mut tap = cap.tap();
    let fs = 250e3;
    let t = Tuning {
        mode: ModeId("fm"),
        center: 100e6,
        offset: 0.0,
        source_rate: fs,
        channel_rate: 48e3,
        dc_shift: 0.0,
    };
    let mut seed = 12345u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 40) as f32 / (1u64 << 24) as f32 - 0.5
    };
    let blk: Vec<Complex32> = (0..250_000)
        .map(|i| {
            let a = std::f64::consts::TAU * 40e3 * i as f64 / fs;
            Complex32::new(a.cos() as f32, a.sin() as f32) * 0.3
                + Complex32::new(rnd(), rnd()) * 0.003
        })
        .collect();
    let mut ctx = TapCtx::default();
    // not armed: nothing kept
    tap.event(
        &TapEvent::Iq {
            samples: &blk,
            tuning: &t,
        },
        &mut ctx,
    );
    assert!(matches!(cap.state(), CaptureState::Idle));
    // 1 s: a carrier goes down to 4 kHz, and 2048 samples at that rate are needed
    cap.start(Job::All { max_n: 4 }, 1.0, None);
    for ch in blk.chunks(16_384) {
        tap.event(
            &TapEvent::Iq {
                samples: ch,
                tuning: &t,
            },
            &mut ctx,
        );
    }
    let end = Instant::now() + Duration::from_secs(30);
    let res = loop {
        if let CaptureState::Done(r) = cap.state() {
            break r;
        }
        assert!(Instant::now() < end, "{:?}", cap.state());
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(res.found.len(), 1);
    assert!((res.found[0].0.centre_hz - 40e3).abs() < 1e3);
    assert_eq!(
        res.found[0].1.f.module,
        sigid::Mod::Carrier,
        "{}",
        sigid::to_text(&res.found[0].1)
    );
    cap.cancel();
    assert!(matches!(cap.state(), CaptureState::Idle));
}
