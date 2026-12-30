// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests on the modes' own test signals: TETRA off the air, the proof by
//! the decoders, and the survey of every mode.

use super::tests::{noise, of_mode};
use super::*;

/// Every mode's test signal through the identifier: where its own mode
/// lands. Slow (minutes); run it with `--ignored --nocapture` after a
/// change to the classifier or the scores and compare the last line.
#[test]
#[ignore]
fn survey_all_modes() {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    // `SURVEY=aprs,ft8`: only these, one at a time. The receivers have a time budget, so on a busy computer the
    // full run can lose a proof; check a mode that got worse alone before believing it.
    let only = std::env::var("SURVEY").ok();
    let threads = if only.is_some() { 1 } else { 4 };
    let next = AtomicUsize::new(0);
    let one = &|| {
        let (mut top1, mut top3, mut n) = (0, 0, 0);
        while let Some(d) = rusty_air_sdr_modes::registry::all().get(next.fetch_add(1, Relaxed)) {
            let id = d.info.id;
            if only.as_ref().is_some_and(|o| !o.split(',').any(|m| m == id.0)) {
                continue;
            }
            let Some(mut g) = rusty_air_sdr_modes::registry::generator(id) else {
                println!("{:24} no generator", id.0);
                continue;
            };
            let fs = d.info.sample_rate;
            let secs = capture_seconds(fs).max(1.0);
            let mut x = vec![Complex32::default(); (fs * secs) as usize];
            g.generate(&mut x);
            let p: f64 = x.iter().map(|v| v.norm_sqr() as f64).sum::<f64>() / x.len() as f64;
            let nz = noise(x.len(), (p.sqrt() * 0.03) as f32, 7);
            for (v, q) in x.iter_mut().zip(nz) {
                *v += q;
            }
            let r = identify_verified(
                &x,
                fs,
                &Options {
                    rf_hz: d.info.default_frequency,
                    ..Options::default()
                },
                MAX_TRIES,
            );
            if let Some(c) = r
                .cands
                .iter()
                .find(|c| c.decodes.is_some_and(|n| n > 0) && c.mode != Some(id))
            {
                println!("{}: decoded by {}", id.0, c.name);
            }
            let pos = r.cands.iter().position(|c| c.mode == Some(id));
            n += 1;
            if pos == Some(0) {
                top1 += 1;
            }
            if pos.is_some_and(|p| p < 3) {
                top3 += 1;
            }
            println!(
                "{:24} pos {:?} verdict {:?} | {} | top: {}",
                id.0,
                pos,
                r.verdict,
                r.summary,
                r.cands
                    .iter()
                    .take(3)
                    .map(|c| format!("{} {:.0}/{:.0}%", c.name, c.score, c.confidence * 100.0))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        (top1, top3, n)
    };
    // the lines come in no order: sort them before two runs are compared
    let (top1, top3, n) = std::thread::scope(|s| {
        let all: Vec<_> = (0..threads).map(|_| s.spawn(one)).collect();
        all.into_iter()
            .map(|t| t.join().unwrap())
            .fold((0, 0, 0), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2))
    });
    println!("top1 {top1} top3 {top3} of {n}");
}

/// The test signal of `mode` as a radio hears it: resampled to a span of
/// `fs`, `off` Hz from the centre, with noise `snr` dB under it (in the
/// signal's own width).
pub(crate) fn in_span(mode: &str, fs: f64, off: f64, snr: f64, secs: f64) -> Vec<Complex32> {
    let id = rusty_air_sdr_modes::registry::lookup(mode).unwrap().info.id;
    let info = rusty_air_sdr_modes::registry::info(id).unwrap();
    let mut g = rusty_air_sdr_modes::registry::generator(id).unwrap();
    let mut x = vec![Complex32::default(); (info.sample_rate * secs) as usize];
    g.generate(&mut x);
    let mut y = Vec::new();
    rusty_air_sdr_dsp::Resampler::new(info.sample_rate, fs).process(&x, &mut y);
    let mut z = Vec::new();
    rusty_air_sdr_dsp::Mixer::new(fs, off).process(&y, &mut z);
    let p: f64 = z.iter().map(|v| v.norm_sqr() as f64).sum::<f64>() / z.len().max(1) as f64;
    // noise power in the whole span for `snr` in the mode's width
    let w = info.bandwidth.abs().max(1.0);
    let pn = p / 10f64.powf(snr / 10.0) * fs / w;
    let nz = noise(z.len(), (pn / 2.0).sqrt() as f32, 21);
    for (v, n) in z.iter_mut().zip(nz) {
        *v += n;
    }
    z
}

#[test]
fn tetra_off_the_air() {
    // the report: a TETRA carrier on 392.775 MHz, 25 kHz from the centre of a
    // 2 MHz span, read "FM" and ranked under CODAR and MAC television
    for (fs, off, snr) in [
        (2.4e6, 25e3, 20.0),
        (2.4e6, -300e3, 12.0),
        (2.0e6, 24.751e3, 15.0),
    ] {
        let x = in_span("tetra", fs, off, snr, 1.0);
        // the strongest, the 25 kHz channel, a click with a 200 kHz mode tuned
        for (lo, hi) in [
            (0.0, 0.0),
            (off - 12.5e3, off + 12.5e3),
            (off - 100e3, off + 100e3),
        ] {
            let o = Options {
                rf_hz: 392.75e6,
                lo_hz: lo,
                hi_hz: hi,
                whole: false,
            };
            let r = identify(&x, fs, &o);
            assert_eq!(
                r.f.module,
                Mod::Pi4Dqpsk,
                "{fs} {off} {lo}\n{}",
                to_text(&r)
            );
            assert!((r.f.sym_rate - 18e3).abs() < 1.0, "{}", to_text(&r));
            assert!((r.f.obw_hz - 21.5e3).abs() < 2.5e3, "{}", to_text(&r));
            assert_eq!(r.cands[0].mode, Some(ModeId("tetra")), "{}", to_text(&r));
            assert_eq!(r.verdict, Verdict::Likely, "{}", to_text(&r));
        }
    }
}

#[test]
fn a_misread_class_does_not_sink_the_right_row() {
    // TETRA's own rate, width and band with the class read as FM (what the
    // report showed) still puts TETRA first
    let f = Features {
        valid: true,
        module: Mod::Fm,
        sym_rate: 18e3,
        sym_line_db: 20.0,
        obw_hz: 22_266.0,
        duty: 1.0,
        rf_hz: 392.775e6,
        ..Features::default()
    };
    let mut r = IdResult {
        f,
        ..IdResult::default()
    };
    let o = Options {
        rf_hz: 392.75e6,
        ..Options::default()
    };
    score(&mut r, signatures(), &o, None, None, false);
    r.cands.sort_by(|a, b| b.score.total_cmp(&a.score));
    assert_eq!(r.cands[0].name, "TETRA", "{}", to_text(&r));
}

#[test]
fn the_decoder_proves_it() {
    let x = in_span("tetra", 2.0e6, 24.751e3, 15.0, 1.5);
    let o = Options {
        rf_hz: 392.75e6,
        ..Options::default()
    };
    let r = identify_verified(&x, 2.0e6, &o, MAX_TRIES);
    let top = &r.cands[0];
    assert_eq!(top.mode, Some(ModeId("tetra")), "{}", to_text(&r));
    assert!(top.decodes.is_some_and(|n| n > 0), "{}", to_text(&r));
    assert!(top.confidence >= 0.9, "{}", to_text(&r));
    // 4FSK at 4800 Bd is five modes by its looks: the decoder says which
    for mode in ["dmr", "p25", "nxdn", "pocsag"] {
        let id = rusty_air_sdr_modes::registry::lookup(mode).unwrap().info.id;
        let (x, fs, rf) = of_mode(mode, 2.0, 0.001);
        let o = Options {
            rf_hz: rf,
            ..Options::default()
        };
        let r = identify_verified(&x, fs, &o, MAX_TRIES);
        assert_eq!(r.cands[0].mode, Some(id), "{mode}: {}", to_text(&r));
        assert!(
            r.cands[0].decodes.is_some_and(|n| n > 0),
            "{mode}: {}",
            to_text(&r)
        );
    }
    // noise and an unmodulated carrier prove nothing
    let mut r = identify(&noise(96_000, 0.1, 5), 48e3, &Options::default());
    verify(&noise(96_000, 0.1, 5), 48e3, &mut r, MAX_TRIES);
    assert!(r.cands.is_empty());
}

/// A short burst can look like ordinary narrow FM without a symbol clock.
/// Its digital receiver still gets a chance even when it did not score.
#[test]
fn nxdn_can_prove_a_burst_measured_as_fm() {
    let (x, fs, _) = of_mode("nxdn", 2.0, 0.001);
    let mut r = IdResult {
        f: Features {
            valid: true,
            rf_hz: 146e6,
            obw_hz: 3200.0,
            module: Mod::Fm,
            bursts: 1,
            ..Features::default()
        },
        cands: vec![Candidate {
            mode: Some(ModeId("nfm")),
            score: 80.0,
            ..Candidate::default()
        }],
        ..IdResult::default()
    };
    verify(&noise(x.len(), 0.1, 7), fs, &mut r, MAX_TRIES);
    assert_eq!(r.cands.len(), 1, "unproven modes should stay hidden");
    verify(&x, fs, &mut r, MAX_TRIES);
    assert_eq!(r.cands[0].name, "NXDN48", "{}", to_text(&r));
    assert!(r.cands[0].decodes.is_some_and(|n| n > 0));
    assert_eq!(r.verdict, Verdict::Likely);
}

/// A weak GSM cell in a 2 Msps span: one signal of 200 kHz (not the comb
/// of lines its repeating dummy bursts make) that repeats every GSM frame
/// and is named GSM. Off the air such a cell read "AM", "QAM" or a dozen
/// narrow "pulses".
#[test]
fn a_weak_gsm_cell_is_one_gsm_signal() {
    let fs = 2e6;
    let x = in_span("gsmr", fs, 0.0, 0.0, 2.0);
    let regs = find_regions(&x, fs, 12, 8.0);
    let cell = regs[0];
    assert!(cell.bw_hz > 120e3, "{regs:?}");
    // no fragments of it left beside it
    assert!(
        !regs[1..]
            .iter()
            .any(|r| r.centre_hz > cell.lo_hz && r.centre_hz < cell.hi_hz),
        "{regs:?}"
    );
    let r = identify_signal(&x, fs, 926.4e6, &cell, &RadioInfo::default());
    assert!(r.f.gsm_frame > 0.0, "{}", r.summary);
    assert_eq!(
        r.cands.first().and_then(|c| c.mode).map(|m| m.0),
        Some("gsmr"),
        "{}",
        r.headline
    );
}

/// Cells 5 to 8 dB over the floor, as on the air at 947 and 949 MHz: no lines in the fine bins and under the threshold, still GSM.
/// A hump of the noise as high is no signal.
#[test]
fn a_gsm_cell_under_the_threshold_is_found() {
    let fs = 2e6;
    let near = |r: &&Region| r.centre_hz.abs() < 60e3 && r.bw_hz > 120e3;
    let mut found = 0;
    for snr in [-13.0, -11.0, -9.0] {
        let regs = find_regions(&in_span("gsmr", fs, 594e3, snr, 1.0), fs, 12, 8.0);
        found += usize::from(regs.iter().any(|r| near(&r) && r.snr_db < 8.0));
    }
    assert_eq!(found, 3);
    let hump = super::tests::shaped_noise(1 << 21, fs, 200e3, 5.0);
    let regs = find_regions(&hump, fs, 12, 8.0);
    assert!(regs.is_empty(), "{regs:?}");
}

/// HamDRM (HF only) was the first name for pieces of GSM carriers at 925 and 955 MHz.
#[test]
fn an_hf_mode_is_not_named_at_900_mhz() {
    let score_at = |mhz: f64| {
        let f = Features { valid: true, module: Mod::Ofdm, obw_hz: 2.5e3, duty: 1.0, rf_hz: mhz * 1e6, ..Features::default() };
        let mut r = IdResult { f, ..IdResult::default() };
        score(&mut r, signatures(), &Options { rf_hz: mhz * 1e6, ..Options::default() }, None, None, false);
        calibrate(&mut r);
        r.cands.iter().find(|c| c.name == "HamDRM").map_or((0.0, 0.0), |c| (c.score, c.confidence))
    };
    let (near, far) = (score_at(14.233), score_at(925.8));
    assert!(near.0 > 60.0 && far.0 < near.0 - 25.0 && far.1 < 0.3, "{near:?} {far:?}");
}

#[test]
fn quiet_stereo_broadcast_keeps_its_pilot_below_80_khz() {
    let fs = 240_000.0;
    let x: Vec<_> = (0..120_000)
        .map(|i| {
            let t = std::f64::consts::TAU * i as f64 / fs;
            let phase = 9.0 * (1000.0 * t).sin() + 0.36 * (19_000.0 * t).sin();
            Complex32::from_polar(0.5, phase as f32)
        })
        .collect();
    let r = identify(&x, fs, &Options { rf_hz: 103.5e6, lo_hz: -90e3, hi_hz: 90e3, whole: false });
    assert!(r.f.obw_hz < 80e3 && r.f.fm_pilot, "{:?}", r.f);
    assert_eq!(r.cands.first().and_then(|c| c.mode), Some(ModeId("fm")));
}

/// Pieces of GSM carriers at 927 to 956 MHz were first named after the 225 kHz time signal and MT63.
#[test]
fn a_mode_far_from_its_usual_frequency_loses_points() {
    let row = signatures().iter().find(|s| s.k.mode_id == "eczas").expect("the time signal's row");
    let score_at = |mhz: f64| {
        let f = Features {
            valid: true,
            module: row.k.module,
            obw_hz: row.k.bw.first().copied().unwrap_or(1e3),
            sym_rate: row.k.rates.first().copied().unwrap_or(0.0),
            duty: 1.0,
            rf_hz: mhz * 1e6,
            ..Features::default()
        };
        let mut r = IdResult { f, ..IdResult::default() };
        let o = Options { rf_hz: mhz * 1e6, ..Options::default() };
        score(&mut r, signatures(), &o, None, None, false);
        r.cands.iter().find(|c| c.name == row.k.name).map_or(0.0, |c| c.score)
    };
    assert!(row.def_mhz > 0.0 && row.def_mhz < 1.0, "{}", row.def_mhz);
    let (near, far) = (score_at(row.def_mhz), score_at(927.778));
    assert!(near > 60.0 && far < near - 25.0, "{near} {far}");
}
