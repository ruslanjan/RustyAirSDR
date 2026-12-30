// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings of the analog receivers (`Receiver::params` / `set_param`).

use super::*;

fn value(rx: &dyn Receiver, key: &str) -> String {
    rx.params()
        .into_iter()
        .find(|p| p.key == key)
        .map(|p| p.value)
        .unwrap_or_else(|| panic!("no setting {key}"))
}

#[test]
fn broadcast_filter_rejects_a_neighbour_and_survives_reset() {
    let mut rx = WfmReceiver::new();
    assert_eq!(value(&rx, "bandwidth_khz"), "200");
    assert!(rx.set_param("bandwidth_khz", "201").is_err());
    rx.set_param("bandwidth_khz", "100").unwrap();
    rx.reset();
    assert_eq!(value(&rx, "bandwidth_khz"), "100");
    // A stronger unmodulated neighbour at +80 kHz competes with the centre.
    let iq: Vec<_> = (0..48_000)
        .map(|n| Complex32::from_polar(4.0, std::f32::consts::TAU * (n % 3) as f32 / 3.0) + 1.0)
        .collect();
    rx.process(&iq, &mut RxOutput::default());
    assert!(rx.carrier_offset_hz().abs() < 100.0);
    rx.set_param("bandwidth_khz", "200").unwrap();
    rx.process(&iq, &mut RxOutput::default());
    assert!(rx.carrier_offset_hz() > 10_000.0);
}

#[test]
fn nfm_width_presets_and_typed_bandwidth() {
    let mut rx = NfmReceiver::new();
    assert_eq!(value(&rx, "width"), "12.5 kHz");
    assert_eq!(value(&rx, "bandwidth_khz"), "12.5");
    rx.set_param("width", "25 kHz").unwrap();
    assert_eq!(value(&rx, "bandwidth_khz"), "25");
    rx.set_param("bandwidth_khz", "4.42").unwrap();
    assert_eq!(value(&rx, "width"), "custom");
    assert!((rx.config().bandwidth_hz - 4_420.0).abs() < 0.01);
    rx.set_param("width", "6.25 kHz").unwrap();
    assert_eq!(value(&rx, "bandwidth_khz"), "6.25");
    // bad values are refused and change nothing
    for (k, v) in [
        ("width", "9 kHz"),
        ("bandwidth_khz", "0"),
        ("bandwidth_khz", "NaN"),
        ("squelch", "x"),
        ("nothing", "1"),
    ] {
        assert!(rx.set_param(k, v).is_err(), "{k}={v}");
    }
    assert_eq!(value(&rx, "bandwidth_khz"), "6.25");
    // a retune (reset) keeps the settings
    rx.reset();
    assert_eq!(value(&rx, "width"), "6.25 kHz");
}

#[test]
fn nfm_every_setting_round_trips() {
    let mut rx = NfmReceiver::new();
    for p in rx.params() {
        rx.set_param(&p.key, &p.value)
            .unwrap_or_else(|e| panic!("{}: {e}", p.key));
        if let rusty_air_sdr_core::ParamKind::Choice(options) = &p.kind {
            for o in options {
                rx.set_param(&p.key, o)
                    .unwrap_or_else(|e| panic!("{}={o}: {e}", p.key));
            }
        }
    }
}

#[test]
fn nfm_squelch_modes() {
    let mut r = Rng(9);
    let noise: Vec<Complex32> = (0..48_000)
        .map(|_| Complex32::new(0.05 * r.gauss() as f32, 0.05 * r.gauss() as f32))
        .collect();
    // off: noise is heard, and it is not a lock
    let mut rx = NfmReceiver::new();
    rx.set_param("squelch", "Off").unwrap();
    let out = run(&mut rx, &noise, 4096);
    assert!(!out.status.locked && out.audio[24_000..].iter().any(|v| v.abs() > 1e-3));
    // level: the noise (about -24 dBFS in the channel) is under -10 dBFS and above -60 dBFS
    rx.set_param("squelch", "Level").unwrap();
    rx.set_param("squelch_db", "-10").unwrap();
    rx.reset();
    assert!(!run(&mut rx, &noise, 4096).status.locked);
    rx.set_param("squelch_db", "-60").unwrap();
    assert!(run(&mut rx, &noise, 4096).status.locked);
    // auto at each width: noise alone stays closed
    for w in ["6.25 kHz", "12.5 kHz", "25 kHz"] {
        let mut rx = NfmReceiver::new();
        rx.set_param("width", w).unwrap();
        assert!(
            !run(&mut rx, &noise, 4096).status.locked,
            "{w}: noise {}",
            rx.noise()
        );
    }
}

#[test]
fn nfm_25_khz_still_opens_on_the_test_signal() {
    let clean = generate(&mut NfmGenerator::new(), 3.0);
    let p = power(&clean[..48_000]);
    let mut x = clean;
    add_noise(&mut x, p, 15.0, 10);
    let mut rx = NfmReceiver::new();
    rx.set_param("width", "25 kHz").unwrap();
    rx.set_param("deemphasis", "750 us").unwrap();
    rx.set_param("notch_hz", "1000").unwrap();
    let burst = run(&mut rx, &x[..86_400], 4096);
    assert!(burst.status.locked, "noise {}", rx.noise());
    let a = &burst.audio[24_000..86_400];
    let rms = (a.iter().map(|v| v * v).sum::<f32>() / a.len() as f32).sqrt();
    assert!(rms > 0.02 && a.iter().all(|v| v.is_finite()), "rms {rms}");
}

#[test]
fn am_ssb_and_fm_settings() {
    let mut am = AmReceiver::new();
    assert_eq!(value(&am, "bandwidth_khz"), "10");
    am.set_param("bandwidth_khz", "6").unwrap();
    am.reset();
    assert_eq!(value(&am, "bandwidth_khz"), "6");
    assert!(am.set_param("bandwidth_khz", "100").is_err());
    am.set_param("bandwidth_khz", "0.04").unwrap();
    assert_eq!(value(&am, "bandwidth_khz"), "0.04");
    assert!(am.set_param("bandwidth_khz", "0.01").is_err());

    let mut ssb = SsbReceiver::new(LSB);
    ssb.set_param("high_cut_hz", "2400").unwrap();
    ssb.set_param("low_cut_hz", "100").unwrap();
    ssb.reset();
    assert_eq!(
        (value(&ssb, "low_cut_hz"), value(&ssb, "high_cut_hz")),
        ("100".into(), "2400".into())
    );
    assert_eq!(ssb.mode(), LSB);
    assert!(ssb.set_param("high_cut_hz", "10").is_err());

    let mut fm = WfmReceiver::new();
    assert_eq!(value(&fm, "deemphasis"), "50 us");
    fm.set_param("deemphasis", "75 us").unwrap();
    assert_eq!(value(&fm, "deemphasis"), "75 us");
    fm.set_param("deemphasis", "off").unwrap();
    assert_eq!(value(&fm, "deemphasis"), "off");
    assert!(fm.set_param("deemphasis", "1 s").is_err());
}

/// AM 40 Hz wide: a carrier with a 5 Hz envelope (the sweeps of a radar)
/// comes through, a carrier 300 Hz beside it does not (no 300 Hz beat).
#[test]
fn am_down_to_40_hz() {
    let mut am = AmReceiver::new();
    am.set_param("bandwidth_khz", "0.04").unwrap();
    let fs = 48_000.0f64;
    let x: Vec<Complex32> = (0..4 * 48_000)
        .map(|i| {
            let t = i as f64 / fs;
            let env = 0.1 * (1.0 + 0.5 * (std::f64::consts::TAU * 5.0 * t).sin());
            let other =
                0.1 * Complex32::from_polar(1.0, (std::f64::consts::TAU * 300.0 * t) as f32);
            Complex32::new(env as f32, 0.0) + other
        })
        .collect();
    let r = run(&mut am, &x, 4800);
    let a = &r.audio[r.audio.len() - 2 * 48_000..];
    assert!(a.iter().all(|v| v.is_finite()));
    // level of the audio at `f` Hz (correlation with a sine and a cosine)
    let tone = |f: f64| {
        let (mut c, mut s) = (0.0f64, 0.0f64);
        for (i, &v) in a.iter().enumerate() {
            let ph = std::f64::consts::TAU * f * i as f64 / fs;
            c += f64::from(v) * ph.cos();
            s += f64::from(v) * ph.sin();
        }
        2.0 * (c * c + s * s).sqrt() / a.len() as f64
    };
    let (five, beat) = (tone(5.0), tone(300.0));
    assert!(five > 0.05, "5 Hz envelope {five}");
    assert!(beat < 0.01 * five, "300 Hz beat {beat} against {five}");
    assert!(am.status().locked, "{}", am.status().text);
}
