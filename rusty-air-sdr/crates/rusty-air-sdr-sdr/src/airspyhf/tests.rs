// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::fake::{Ev, FakeHf, stall};
use super::*;
use crate::guard::Dir;
use std::sync::mpsc;
use std::time::Instant;

fn flash(magic: u32, ppb: i32, vctcxo: u32, frontend: u32) -> Vec<u8> {
    let mut v = [magic, ppb as u32, vctcxo, frontend]
        .map(u32::to_le_bytes)
        .concat();
    v.resize(256, 0xff);
    v
}

/// A fake with a blank flash and an exact LO, and the sender of its samples.
pub(super) fn fake() -> (FakeHf, mpsc::Sender<Vec<u8>>) {
    let (tx, rx) = mpsc::channel();
    let f = FakeHf {
        log: Arc::default(),
        delta: Arc::new(Mutex::new(Ok(vec![0; 4]))),
        lists_rates: true,
        starts: true,
        filter_gain: Ok(vec![0]),
        att_steps: DEFAULT_ATT_STEPS.to_vec(),
        flash: vec![0xff; 256],
        rx: Some(rx),
        alt: 0,
        khz: 0,
        rate: None,
        ends: None,
        refuse: vec![],
    };
    (f, tx)
}

pub(super) fn start(f: FakeHf, args: &str) -> AirspyHfSource {
    let cfg = HfConfig::from_args(&Args::parse(args), 768e3).unwrap();
    AirspyHfSource::start(Box::new(f), "Airspy HF+ 1".into(), cfg).unwrap()
}

/// The values of the OUT request `r`, in order.
fn sent(log: &Mutex<Vec<Ev>>, r: u8) -> Vec<u16> {
    let values = |e: &Ev| match e {
        Ev::Out(q, v, ..) if *q == r => Some(*v),
        _ => None,
    };
    lock(log).iter().filter_map(values).collect()
}

/// The LOs set (kHz), in order.
fn tuned(log: &Mutex<Vec<Ev>>) -> Vec<u32> {
    let khz = |e: &Ev| match e {
        Ev::Out(req::SET_FREQ, _, _, d) => Some(u32::from_be_bytes(d[..].try_into().unwrap())),
        _ => None,
    };
    lock(log).iter().filter_map(khz).collect()
}

fn offset(s: &AirspyHfSource) -> f64 {
    s.mix.offset()
}

/// `n` samples of a tone at `hz` as the radio sends them: Q, then I.
fn wire_tone(hz: f64, rate: f64, n: usize) -> Vec<u8> {
    (0..n)
        .flat_map(|k| {
            let p = 2.0 * std::f64::consts::PI * hz * k as f64 / rate;
            let i = (16000.0 * p.cos()) as i16;
            let q = (16000.0 * p.sin()) as i16;
            [q.to_le_bytes(), i.to_le_bytes()].concat()
        })
        .collect()
}

fn read_n(s: &mut AirspyHfSource, n: usize) -> Vec<Complex32> {
    let mut got = Vec::new();
    let mut buf = vec![Complex32::default(); 4096];
    let until = Instant::now() + Duration::from_secs(5);
    while got.len() < n && Instant::now() < until {
        let k = s.read(&mut buf).unwrap();
        got.extend_from_slice(&buf[..k]);
    }
    assert_eq!(got.len(), n);
    got
}

/// The frequency of a clean tone, from the mean phase step.
fn tone_hz(v: &[Complex32], rate: f64) -> f64 {
    let step: Complex32 = v.windows(2).map(|w| w[1] * w[0].conj()).sum();
    f64::from(step.arg()) * rate / (2.0 * std::f64::consts::PI)
}

#[test]
fn gain_and_tuning_words() {
    let att = |db| att_for(&DEFAULT_ATT_STEPS, db);
    assert_eq!(att(48.0), (0, 48.0));
    assert_eq!(att(50.0), (0, 48.0));
    assert_eq!(att(42.0), (1, 42.0));
    // halfway: the step that attenuates more
    assert_eq!(att(45.0), (1, 42.0));
    assert_eq!(att(45.5), (0, 48.0));
    assert_eq!(att(0.0), (8, 0.0));
    assert_eq!(att(f32::NAN), (8, 0.0));
    // each whole step as before: (48 - gain) / 6
    assert!((0..=8).all(|i| att(48.0 - 6.0 * f32::from(i)).0 == i));
    // zero IF: 5 kHz above; low IF: on the centre
    assert_eq!(tuning(7_100_000.0, 0, false), (7105, -5000.0));
    assert_eq!(tuning(7_100_300.0, 0, false), (7105, -4700.0));
    assert_eq!(tuning(7_100_300.0, 0, true), (7100, 300.0));
    assert_eq!(tuning(7_100_700.0, 0, true), (7101, -300.0));
    // the lowest LO
    assert_eq!(tuning(100_000.0, 0, false), (180, -80_000.0));
    assert_eq!(tuning(60_000.0, 0, true), (84, -24_000.0));
    assert_eq!(tuning(f64::NAN, 0, true), (84, -84_000.0));
    // 10 MHz + 50 ppm
    let (k, off) = tuning(10e6, 50_000, true);
    assert_eq!(k, 10_001);
    assert!((off + 500.0).abs() < 1e-6);
    // the sizes of libairspyhf
    assert_eq!(transfer_bytes(768_000), 39 * 512);
    assert_eq!(transfer_bytes(192_000), 10 * 512);
    assert_eq!(transfer_bytes(1), 512);
    assert!(HfConfig::from_args(&Args::parse("agc=sometimes"), 1e6).is_err());
}

#[test]
fn start_sequence() {
    let (mut f, _tx) = fake();
    f.flash = flash(CALIBRATION_MAGIC, 0, 0x8123, 0x0002_0005);
    let log = f.log.clone();
    let s = start(f, "freq=7.1M,gain=30");
    let out = |r, v| Ev::Out(r, v, 0, vec![]);
    let freq = |khz: u32| Ev::Out(req::SET_FREQ, 0, 0, khz.to_be_bytes().to_vec());
    let want = vec![
        Ev::Alt(1),
        out(req::RECEIVER_MODE, 0),
        Ev::In(req::GET_SAMPLERATES, 0),
        Ev::In(req::GET_SAMPLERATES, 4),
        Ev::In(req::GET_SAMPLERATE_ARCHITECTURES, 4),
        Ev::In(req::GET_ATT_STEPS, 0),
        Ev::In(req::GET_ATT_STEPS, 9),
        Ev::In(req::CONFIG_READ, 0),
        out(req::SET_VCTCXO_CALIBRATION, 0x8123),
        Ev::Out(req::SET_FRONTEND_OPTIONS, 5, 2, vec![]),
        Ev::ClearHalt,
        freq(180),
        Ev::Out(req::SET_SAMPLERATE, 0, 1, vec![]),
        Ev::In(req::GET_FILTER_GAIN, 0),
        freq(7105),
        Ev::In(req::GET_FREQ_DELTA, 0),
        out(req::SET_AGC, 0),
        out(req::SET_ATT, 3),
        // after the front end options
        out(req::SET_LNA, 0),
        Ev::In(req::GET_BIAS_TEE_COUNT, 0),
        out(req::SET_BIAS_TEE, 0),
        out(req::RECEIVER_MODE, 0),
        Ev::ClearHalt,
        Ev::Stream(16, 39 * 512),
        out(req::RECEIVER_MODE, 1),
    ];
    assert_eq!(*lock(&log), want);
    drop(s);
    assert_eq!(lock(&log)[want.len()..], [out(req::RECEIVER_MODE, 0)]);
}

#[test]
fn a_tone_above_the_centre_stays_above_it() {
    // zero IF and low IF, with an LO that is 250 Hz off
    for (rate, lo) in [(768e3, 7_105_000.0), (192e3, 7_100_000.0)] {
        let (f, tx) = fake();
        *lock(&f.delta) = Ok(vec![2, 1, 0, 0]);
        let mut s = start(f, &format!("freq=7.1003M,rate={rate}"));
        assert_eq!(s.sample_rate(), rate);
        assert_eq!(s.low_if(), rate < 700e3);
        for tone in [0.0, 12_000.0, -12_000.0] {
            let raw = 7_100_300.0 + tone - lo + 250.0;
            tx.send(wire_tone(raw, rate, 4000)).unwrap();
            let v = read_n(&mut s, 4000);
            let hz = tone_hz(&v, rate);
            assert!((hz - tone).abs() < 5.0, "{rate} {tone}: {hz}");
            assert!((v[100].norm() - 16000.0 / 32768.0).abs() < 5e-3);
        }
    }
}

#[test]
fn the_filter_gain_scales_the_samples() {
    for (answer, k) in [(Ok(vec![20]), 0.1), (stall(), 1.0), (Ok(vec![]), 1.0)] {
        let (mut f, tx) = fake();
        f.filter_gain = answer;
        let mut s = start(f, "freq=7M");
        tx.send(wire_tone(0.0, 768e3, 10)).unwrap();
        let v = read_n(&mut s, 10);
        // the balancer starts with an amplitude correction of 0.45 %
        assert!(
            (v[5].norm() - k * 16000.0 / 32768.0).abs() < 3e-3 * k,
            "{k}"
        );
    }
}

#[test]
fn retune_uses_the_reported_delta() {
    let (f, _tx) = fake();
    let (log, delta) = (f.log.clone(), f.delta.clone());
    // -1.5 kHz: -3 with one bit of fraction
    *lock(&delta) = Ok(vec![1, 0xfd, 0xff, 0xff]);
    let mut s = start(f, "freq=14M,rate=192k");
    assert_eq!(tuned(&log), [14_000]);
    assert_eq!(offset(&s), -1500.0);
    // the same kHz: only the mixer moves
    s.set_center_frequency(14_000_200.0).unwrap();
    assert_eq!(tuned(&log), [14_000]);
    assert_eq!(offset(&s), -1300.0);
    // the balancer measures again only after the LO moved
    assert!(s.mix.take_lo_moved());
    s.set_center_frequency(14_000_300.0).unwrap();
    assert!(!s.mix.take_lo_moved());
    // no answer or a short one: the last delta stays
    for (answer, khz) in [(stall(), 14_074), (Ok(vec![0; 3]), 14_080)] {
        *lock(&delta) = answer;
        s.set_center_frequency(f64::from(khz) * 1e3).unwrap();
        assert_eq!(tuned(&log).last(), Some(&khz));
        assert_eq!(offset(&s), -1500.0);
    }
    *lock(&delta) = Ok(vec![8, 0x00, 0x01, 0x00]);
    s.set_center_frequency(50_000.0).unwrap();
    assert_eq!(tuned(&log).last(), Some(&84));
    assert_eq!(offset(&s), -33_000.0);
}

#[test]
fn each_rate_tells_its_usable_part() {
    for (i, rate) in super::fake::RATES.into_iter().enumerate() {
        let (f, _tx) = fake();
        let mut s = start(f, &format!("freq=7100000,rate={rate}"));
        let part = s.controls().usable_hz.unwrap_or_else(|| panic!("{rate}"));
        assert_eq!(s.sample_rate(), f64::from(rate));
        let half = rate as i32 / 2;
        assert!(part.0 > -half && part.0 < -half / 2 && part.1 < half && part.1 > half / 2, "{rate}: {part:?}");
        // not moved by a retune, but for an LO that stays at its lowest
        s.set_center_frequency(100.0003e6).unwrap();
        assert_eq!(s.controls().usable_hz, Some(part));
        s.set_center_frequency(97e3).unwrap();
        let moved = if super::fake::LOW_IF[i] == 0 { 78_000 } else { 0 };
        assert_eq!(s.controls().usable_hz, Some((part.0 + moved, (part.1 + moved).min(half))), "{rate}");
    }
}

#[test]
fn stored_calibration_is_used() {
    // 10 MHz * (1 + 50 ppm - 10 ppm) = 10.0004 MHz
    let (mut f, _tx) = fake();
    f.flash = flash(CALIBRATION_MAGIC, 50_000, 7, 0);
    let log = f.log.clone();
    let s = start(f, "freq=10M,rate=192k,ppm=10");
    assert_eq!(tuned(&log), [10_000]);
    assert!((offset(&s) - 400.0).abs() < 1e-6);
    assert_eq!(sent(&log, req::SET_VCTCXO_CALIBRATION), [7]);
    assert_eq!(sent(&log, req::SET_FRONTEND_OPTIONS), [0]);
    // another magic, or a short answer: nothing of it is used
    let short = flash(CALIBRATION_MAGIC, 50_000, 7, 1)[..16].to_vec();
    for flash in [flash(1, 50_000, 7, 1), short] {
        let (mut f, _tx) = fake();
        f.flash = flash;
        let log = f.log.clone();
        let s = start(f, "freq=10M,rate=192k");
        assert_eq!(offset(&s), 0.0);
        assert!(sent(&log, req::SET_VCTCXO_CALIBRATION).is_empty());
        assert!(sent(&log, req::SET_FRONTEND_OPTIONS).is_empty());
    }
}

#[test]
fn a_radio_without_a_rate_list_runs_at_768k() {
    let (mut f, _tx) = fake();
    f.lists_rates = false;
    let log = f.log.clone();
    let s = start(f, "freq=7M,rate=192k");
    assert_eq!(s.sample_rate(), 768e3);
    assert!(!s.low_if());
    assert!(lock(&log).contains(&Ev::Out(req::SET_SAMPLERATE, 0, 0, vec![])));
    assert_eq!(tuned(&log), [180, 7005]);
}

#[test]
fn only_the_user_enables_the_preamp_and_closing_disables_it() {
    let (mut f, _tx) = fake();
    f.flash = flash(CALIBRATION_MAGIC, 0, 0, u32::MAX);
    let log = f.log.clone();
    let mut s = start(f, "freq=7M,gain=48,bias=on");
    s.set_gain(None).unwrap();
    assert!(s.describe().contains("AGC low"));
    s.set_gain(Some(48.0)).unwrap();
    s.set_center_frequency(14e6).unwrap();
    assert_eq!(sent(&log, req::SET_LNA), [0]);
    assert_eq!(sent(&log, req::SET_AGC), [0, 1, 0]);
    assert_eq!(sent(&log, req::SET_AGC_THRESHOLD), [0]);
    s.set_amp(true).unwrap();
    assert_eq!(sent(&log, req::SET_LNA), [0, 1]);
    drop(s);
    assert_eq!(sent(&log, req::SET_LNA), [0, 1, 0]);
    assert_eq!(sent(&log, req::SET_BIAS_TEE), [1, 0]);
    assert_eq!(sent(&log, req::RECEIVER_MODE), [0, 0, 1, 0]);
    // the flash is never written
    assert!(!lock(&log).iter().any(|e| matches!(e, Ev::Out(6, ..))));
}

/// The list of the guard is what the driver sends, and no more.
#[test]
fn the_guard_lists_what_the_driver_sends() {
    let (mut f, _tx) = fake();
    f.flash = flash(CALIBRATION_MAGIC, 0, 7, 1);
    let log = f.log.clone();
    drop(start(f, "freq=7M,agc=low,bias=on"));
    let (f, _tx) = fake();
    f.log.lock().unwrap().append(&mut lock(&log));
    let log = f.log.clone();
    drop(start(f, "freq=7M,gain=48"));
    let sent = lock(&log)
        .iter()
        .filter_map(|e| match e {
            Ev::In(r, ..) => Some((*r, Dir::In)),
            Ev::Out(r, ..) => Some((*r, Dir::Out)),
            _ => None,
        })
        .collect();
    assert_eq!(guard::tests::listed(&guard::AIRSPYHF), sent);
}

#[test]
fn dc_is_removed_only_at_zero_if() {
    for (rate, left) in [(768e3, 0.0), (192e3, 16000.0 / 32768.0)] {
        let (f, tx) = fake();
        let mut s = start(f, &format!("freq=7M,rate={rate}"));
        let n = 100_000;
        tx.send(wire_tone(0.0, rate, n)).unwrap();
        let v = read_n(&mut s, n);
        assert!(
            (v[n - 1].norm() - left).abs() < 1e-3,
            "{rate}: {}",
            v[n - 1]
        );
    }
}

/// A tone with its I/Q gain 5 % off: only at zero IF is its image removed.
#[test]
fn the_image_is_removed_only_at_zero_if() {
    for (rate, clean) in [(768e3, true), (192e3, false)] {
        let (f, tx) = fake();
        let mut s = start(f, &format!("freq=7M,rate={rate}"));
        let n = 900_000;
        let mut b = wire_tone(rate / 8.0, rate, n);
        for p in b.chunks_exact_mut(4) {
            let i = f32::from(i16::from_le_bytes([p[2], p[3]])) * 1.05;
            p[2..].copy_from_slice(&(i as i16).to_le_bytes());
        }
        tx.send(b).unwrap();
        let v = read_n(&mut s, n);
        // without an image the level is the same in every sample
        let (lo, hi) = v[n - 64..]
            .iter()
            .fold((9f32, 0f32), |(a, b), s| (a.min(s.norm()), b.max(s.norm())));
        assert_eq!(hi / lo < 1.002, clean, "{rate}: {lo}..{hi}");
    }
}

#[test]
fn the_attenuator_steps_of_the_radio() {
    for (steps, gain, index, shown) in [
        (vec![0.0, 10.0, 20.0], "30", 2, "gain 28 dB"),
        (vec![0.0, 0.5, 1.0, 40.0], "47.4", 1, "gain 47.5 dB"),
        // none listed, or no numbers: 9 steps of 6 dB
        (vec![], "30", 3, "gain 30 dB"),
        (vec![0.0, f32::NAN, 1.0, 2.0], "30", 3, "gain 30 dB"),
    ] {
        let (mut f, _tx) = fake();
        f.att_steps = steps;
        let log = f.log.clone();
        let mut s = start(f, &format!("freq=7M,gain={gain}"));
        assert_eq!(sent(&log, req::SET_ATT), [index]);
        assert!(s.describe().contains(shown), "{}", s.describe());
        s.set_gain(Some(48.0)).unwrap();
        assert_eq!(sent(&log, req::SET_ATT), [index, 0]);
    }
}

#[test]
fn a_failed_start_leaves_receiver_and_antenna_power_off() {
    // no stream; then a receiver that may be on although the request failed
    for (stream, args, power) in [
        (false, "freq=7M,bias=on,preamp=on", [1, 0]),
        (true, "freq=7M,bias=on,preamp=on", [1, 0]),
        // not asked for: off too, whatever the radio has
        (true, "freq=7M", [0, 0]),
    ] {
        let (mut f, tx) = fake();
        if stream {
            f.starts = false;
        } else {
            f.rx = None;
        }
        let log = f.log.clone();
        let cfg = HfConfig::from_args(&Args::parse(args), 768e3).unwrap();
        assert!(AirspyHfSource::start(Box::new(f), "x".into(), cfg).is_err());
        assert_eq!(sent(&log, req::SET_BIAS_TEE), power);
        assert_eq!(sent(&log, req::SET_LNA), power);
        let receiver: &[u16] = if stream { &[0, 0, 1, 0] } else { &[0, 0, 0] };
        assert_eq!(sent(&log, req::RECEIVER_MODE), receiver);
        // the reader has let go of the stream
        assert!(tx.send(vec![0; 4]).is_err());
    }
}

/// As every other radio: automatic gain, unless the arguments give a gain.
#[test]
fn the_agc_is_on_unless_a_gain_is_given() {
    for (args, agc, threshold, att) in [
        ("", 1, &[0][..], &[][..]),
        ("agc=low,gain=30", 1, &[0], &[]),
        ("agc=high", 1, &[1], &[]),
        ("gain=30", 0, &[], &[3]),
        ("agc=off", 0, &[], &[0]),
    ] {
        let (f, _tx) = fake();
        let log = f.log.clone();
        let s = start(f, args);
        assert_eq!(sent(&log, req::SET_AGC), [agc], "{args}");
        assert_eq!(sent(&log, req::SET_AGC_THRESHOLD), threshold, "{args}");
        assert_eq!(sent(&log, req::SET_ATT), att, "{args}");
        assert_eq!(s.describe().contains("AGC"), agc == 1, "{args}");
    }
}

#[test]
fn an_agc_that_went_off_is_not_shown_when_the_attenuator_fails() {
    let (mut f, _tx) = fake();
    f.refuse = vec![(req::SET_ATT, 3)];
    let mut s = start(f, "freq=7M");
    assert!(s.describe().contains("AGC low"));
    assert!(s.set_gain(Some(30.0)).is_err());
    assert!(!s.describe().contains("AGC"), "{}", s.describe());
}

/// The driver switches the receiver off before the stream, which may then
/// fail: that is no fault. A radio that is lost is one.
#[test]
fn our_own_stop_is_no_fault() {
    let (mut f, tx) = fake();
    f.ends = Some(tx);
    let s = start(f, "freq=7M");
    let feed = Arc::clone(&s.reader.feed);
    drop(s);
    assert_eq!(feed.down(), None);
    let (f, tx) = fake();
    let s = start(f, "freq=7M");
    let feed = Arc::clone(&s.reader.feed);
    drop(tx);
    let until = Instant::now() + Duration::from_secs(5);
    while feed.down().is_none() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(s);
    assert!(feed.down().is_some());
}
