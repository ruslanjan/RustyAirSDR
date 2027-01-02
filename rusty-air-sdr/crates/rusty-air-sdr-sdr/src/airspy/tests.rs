// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::fake::State;
use super::fake::{Bench, Ev, get, put, requests};
use super::*;
use crate::guard;
use std::time::Instant;

const R2: [u32; 2] = [10_000_000, 2_500_000];
const MINI: [u32; 2] = [6_000_000, 3_000_000];

fn airspy(rates: &[u32]) -> Bench {
    Bench::new(Board::Airspy, rates)
}

fn off() -> Ev {
    put(req::RECEIVER_MODE, 0, 0)
}

fn bias(on: bool) -> Ev {
    put(req::GPIO_WRITE, u16::from(on), 0x2d)
}

fn values(s: &AirspySource) -> Vec<Option<f32>> {
    let v = s.gain_stages();
    v.iter().map(|g| (!g.auto).then_some(g.value)).collect()
}

#[test]
fn tables_and_rates() {
    assert_eq!(stages_for(21, false), (14, 12, 13));
    assert_eq!(stages_for(0, false), (0, 0, 4));
    assert_eq!(stages_for(99, true), (14, 12, 13));
    assert_eq!(stages_for(10, true), (12, 4, 5));
    assert_eq!(pick_rate(&R2, 2.4e6), Some((1, 2_500_000)));
    assert_eq!(pick_rate(&R2, 3e6), Some((0, 10_000_000)));
    assert_eq!(pick_rate(&MINI, 20e6), Some((0, 6_000_000)));
    assert_eq!(pick_rate(&[], 1e6), None);
}

#[test]
fn gain_arguments() {
    let gain = |a: &str| AirspyConfig::from_args(&Args::parse(a), 1e6).unwrap().gain;
    let (step, sensitivity) = (12, true);
    assert_eq!(
        gain("gain=12,gainmode=sensitivity"),
        AirspyGain::Step { step, sensitivity }
    );
    assert_eq!(gain(""), AirspyGain::Auto);
    // a stage that is not named keeps the radio's AGC, not a made-up value
    let (lna, mixer) = (Some(14), None);
    assert_eq!(
        gain("lna=20,vga=3"),
        AirspyGain::Stages { lna, mixer, vga: 3 }
    );
    let (lna, mixer) = (None, Some(2));
    assert_eq!(gain("mixer=2"), AirspyGain::Stages { lna, mixer, vga: 5 });
    // or the value of the gain step
    let (lna, mixer) = (Some(3), Some(12));
    assert_eq!(
        gain("gain=21,lna=3"),
        AirspyGain::Stages {
            lna,
            mixer,
            vga: 13
        }
    );
}

/// The order of libairspy: open, set rate, frequency, gain, start.
#[test]
fn start_and_stop_sequence() {
    let b = airspy(&R2);
    let (s, _tx) = b.start("freq=100M", 2.4e6);
    let want = [
        off(),
        get(req::VERSION_STRING_READ, 0),
        get(req::GET_SAMPLERATES, 0),
        get(req::GET_SAMPLERATES, 2),
        get(req::SET_PACKING, 0),
        Ev::ClearHalt,
        get(req::SET_SAMPLERATE, 1),
        Ev::Out(req::SET_FREQ, 0, 0, 100_000_000u32.to_le_bytes().to_vec()),
        // the default: the radio's AGC on the LNA and the mixer
        get(req::SET_MIXER_AGC, 1),
        get(req::SET_LNA_AGC, 1),
        get(req::SET_VGA_GAIN, 5),
        bias(false),
        off(),
        Ev::ClearHalt,
        put(req::RECEIVER_MODE, 1, 0),
        Ev::Stream(16, 262_144),
    ];
    assert_eq!(b.take_log(), want);
    assert_eq!((s.model(), s.sample_rate()), ("R2", 2.5e6));
    assert_eq!(values(&s), [None, None, Some(5.0)]);
    drop(s);
    // the receiver first, then the stream
    assert_eq!(b.take_log(), [off(), Ev::StreamClosed]);
}

#[test]
fn a_tone_on_a_mini() {
    let b = airspy(&MINI);
    b.now().version = "AirSpy MINI v1.0.0-rc10";
    let (mut s, tx) = b.start("gain=21,freq=1090M", 2.4e6);
    assert_eq!((s.model(), s.sample_rate()), ("Mini", 3e6));
    let d = s.describe();
    assert!(d.starts_with("Airspy Mini 1234 (3 Msps, gain 21"), "{d}");
    // a real tone at fs/4 - d of the 6 MHz ADC rate comes out at +2d of the IQ rate
    let n = 8000;
    let bytes: Vec<u8> = (0..n)
        .flat_map(|k| {
            let v = 2048.0 + 1000.0 * (2.0 * std::f64::consts::PI * 0.2 * k as f64).cos();
            (v.round() as u16).to_le_bytes()
        })
        .collect();
    for ch in bytes.chunks(1001) {
        tx.send(ch.to_vec()).unwrap();
    }
    let mut got = Vec::new();
    let mut buf = vec![Complex32::default(); 1024];
    let until = Instant::now() + Duration::from_secs(5);
    while got.len() < n / 2 && Instant::now() < until {
        let k = s.read(&mut buf).unwrap();
        got.extend_from_slice(&buf[..k]);
    }
    assert_eq!(got.len(), n / 2);
    let mut acc = Complex32::default();
    for w in got[500..].windows(2) {
        acc += w[1] * w[0].conj();
    }
    let f = acc.im.atan2(acc.re) / (2.0 * std::f32::consts::PI);
    assert!((f - 0.1).abs() < 1e-3, "{f}");
}

#[test]
fn a_stage_does_not_change_the_others() {
    let b = airspy(&R2);
    let (mut s, _tx) = b.start("", 2.4e6);
    b.take_log();
    // from the AGC: only the AGC of the stage itself ends
    s.set_gain_stage("airspy.vga", 99.0).unwrap();
    assert_eq!(b.take_log(), [get(req::SET_VGA_GAIN, 15)]);
    assert_eq!(values(&s), [None, None, Some(15.0)]);
    s.set_gain_stage("airspy.lna", 3.0).unwrap();
    let lna = [get(req::SET_LNA_AGC, 0), get(req::SET_LNA_GAIN, 3)];
    assert_eq!(b.take_log(), lna);
    assert_eq!(values(&s), [Some(3.0), None, Some(15.0)]);
    assert!(s.describe().contains("LNA 3 mixer AGC VGA 15"));
    assert!(b.now().mixer_agc && !b.now().lna_agc);
    s.set_gain_stage("airspy.lna", 4.0).unwrap();
    assert_eq!(b.take_log(), [get(req::SET_LNA_GAIN, 4)]);
    s.set_gain_stage("airspy.mixer", 7.0).unwrap();
    let mixer = [get(req::SET_MIXER_AGC, 0), get(req::SET_MIXER_GAIN, 7)];
    assert_eq!(b.take_log(), mixer);
    // from a step of a table: the others keep the values of the table
    s.set_gain(Some(10.0)).unwrap();
    let step = [
        get(req::SET_MIXER_AGC, 0),
        get(req::SET_LNA_AGC, 0),
        get(req::SET_VGA_GAIN, 10),
        get(req::SET_MIXER_GAIN, 1),
        get(req::SET_LNA_GAIN, 6),
    ];
    assert_eq!(b.take_log(), step);
    s.set_gain_stage("airspy.mixer", 2.0).unwrap();
    assert_eq!(b.take_log(), [get(req::SET_MIXER_GAIN, 2)]);
    assert_eq!(values(&s), [Some(6.0), Some(2.0), Some(10.0)]);
    // a refused value is not shown as set
    b.now().refuse = vec![get(req::SET_LNA_GAIN, 9)];
    assert!(s.set_gain_stage("airspy.lna", 9.0).is_err());
    assert_eq!(values(&s), [Some(6.0), Some(2.0), Some(10.0)]);
    assert!(s.set_gain_stage("hackrf.lna", 3.0).is_err());
    s.set_gain(None).unwrap();
    assert!(s.describe().contains("AGC"));
    assert!(b.now().lna_agc && b.now().mixer_agc);
}

#[test]
fn only_the_user_switches_antenna_power() {
    let b = airspy(&R2);
    // another program left it on
    b.now().bias = true;
    let (mut s, _tx) = b.start("", 2.4e6);
    assert!(!b.now().bias && s.controls().bias_tee);
    b.take_log();
    s.set_gain(Some(21.0)).unwrap();
    s.set_center_frequency(137.5e6).unwrap();
    assert!(!requests(&b.take_log()).contains(&(req::GPIO_WRITE, guard::Dir::Out)));
    Source::set_bias_tee(&mut s, true).unwrap();
    assert!(b.now().bias);
    drop(s);
    let log = b.take_log();
    assert_eq!(log, [bias(true), off(), Ev::StreamClosed, bias(false)]);
    // the next open: off again, and on only when asked
    drop(b.start("", 2.4e6));
    assert!(!b.take_log().contains(&bias(true)));
    let (s, _tx) = b.start("bias=on", 2.4e6);
    assert!(b.now().bias);
    drop(s);
    assert!(!b.now().bias);
    // a request that failed may still have switched it on
    let (mut s, _tx) = b.start("", 2.4e6);
    b.now().refuse = vec![bias(true)];
    assert!(s.set_bias_tee(true).is_err());
    assert!(b.now().bias);
    drop(s);
    assert!(!b.now().bias);
}

#[test]
fn a_failed_start_leaves_all_off() {
    let on = put(req::RECEIVER_MODE, 1, 0);
    for (refuse, no_stream) in [
        (vec![], true),
        (vec![on], false),
        (vec![get(req::SET_SAMPLERATE, 1)], false),
        (vec![get(req::SET_VGA_GAIN, 5)], false),
        (vec![bias(true)], false),
        (vec![off()], false),
    ] {
        let b = airspy(&R2);
        (b.now().refuse, b.now().no_stream) = (refuse.clone(), no_stream);
        assert!(b.try_start("bias=on", 2.4e6).0.is_err(), "{refuse:?}");
        assert!(!b.now().rx && !b.now().bias, "{refuse:?}");
        assert!(b.take_log().ends_with(&[off(), bias(false)]));
    }
    // antenna power that cannot go off, or firmware that cannot pack: no reason to stop
    let b = airspy(&R2);
    b.now().refuse = vec![bias(false), get(req::SET_PACKING, 0)];
    assert!(b.try_start("", 2.4e6).0.is_ok());
}

#[test]
fn an_empty_answer_is_an_error() {
    for r in [
        req::SET_SAMPLERATE,
        req::SET_LNA_AGC,
        req::SET_MIXER_AGC,
        req::SET_VGA_GAIN,
        req::SET_MIXER_GAIN,
        req::SET_LNA_GAIN,
    ] {
        let b = airspy(&R2);
        b.now().short = vec![(r, 0)];
        let e = b.try_start("gain=10", 2.4e6).0.err().unwrap().to_string();
        assert!(e.contains("empty answer"), "{r}: {e}");
    }
}

#[test]
fn a_radio_without_a_rate_list_has_10_and_2_5_msps() {
    let lists: [fn(&mut State); 4] = [
        |s| s.refuse = vec![get(req::GET_SAMPLERATES, 0)],
        |s| s.refuse = vec![get(req::GET_SAMPLERATES, 2)],
        |s| s.short = vec![(req::GET_SAMPLERATES, 4)],
        |s| s.rates.clear(),
    ];
    for spoil in lists {
        let b = airspy(&MINI);
        spoil(&mut b.now());
        let (s, _tx) = b.start("", 8e6);
        assert_eq!(s.sample_rate(), 10e6);
        drop(s);
        assert!(b.take_log().contains(&get(req::SET_SAMPLERATE, 0)));
        let (s, _tx) = b.start("", 2e6);
        assert_eq!(s.sample_rate(), 2.5e6);
    }
}

/// The list of the guard is what the driver sends, and no more.
#[test]
fn the_guard_lists_what_the_driver_sends() {
    let b = airspy(&R2);
    let (mut s, _tx) = b.start("gain=10", 2.4e6);
    s.set_bias_tee(true).unwrap();
    drop(s);
    assert_eq!(
        requests(&b.take_log()),
        guard::tests::listed(&guard::AIRSPY)
    );
}

/// Of a change that fails half way, what the radio took is shown: a stage
/// whose AGC went off is never "auto".
#[test]
fn a_change_that_fails_half_way_shows_what_the_radio_has() {
    let b = airspy(&R2);
    let (mut s, _tx) = b.start("", 2.4e6);
    let matches = |s: &AirspySource| {
        let auto: Vec<bool> = s.gain_stages().iter().map(|g| g.auto).collect();
        let now = b.now();
        assert_eq!(auto, [now.lna_agc, now.mixer_agc, false]);
    };
    // one stage
    b.now().refuse = vec![get(req::SET_LNA_GAIN, 9)];
    assert!(s.set_gain_stage("airspy.lna", 9.0).is_err());
    assert_eq!(values(&s), [Some(9.0), None, Some(5.0)]);
    matches(&s);
    // step 10 (LNA 6, mixer 1, VGA 10): the value of a stage that was by hand
    // stays until the new one is set
    b.now().refuse = vec![get(req::SET_MIXER_GAIN, 1)];
    assert!(s.set_gain(Some(10.0)).is_err());
    assert_eq!(values(&s), [Some(9.0), Some(1.0), Some(10.0)]);
    matches(&s);
    // back to the AGC: both go on, then the VGA fails
    b.now().refuse = vec![get(req::SET_VGA_GAIN, 5)];
    s.set_gain(None).unwrap_err();
    assert_eq!(values(&s), [None, None, Some(10.0)]);
    matches(&s);
    // nothing taken: nothing changes
    b.now().refuse = vec![];
    s.set_gain(None).unwrap();
    b.now().refuse = vec![get(req::SET_MIXER_AGC, 1)];
    let before = s.describe();
    assert!(s.set_gain(None).is_err());
    assert_eq!(s.describe(), before);
}

#[test]
fn retune_discards_queued_iq_only_after_a_frequency_change() {
    let b = airspy(&MINI);
    let (mut s, _stream) = b.start("freq=98M", 6e6);
    s.reader.feed.push(&[Complex32::new(0.1, 0.2); 64]);
    s.set_center_frequency(98e6).unwrap();
    s.set_center_frequency(98e6 + 0.3).unwrap();
    assert_eq!(s.reader.feed.queue.len(), 64);
    b.now().refuse = vec![Ev::Out(req::SET_FREQ, 0, 0, 97_000_000u32.to_le_bytes().to_vec())];
    assert!(s.set_center_frequency(97e6).is_err());
    assert_eq!(s.reader.feed.queue.len(), 64);
    b.now().refuse.clear();
    s.set_center_frequency(99e6).unwrap();
    assert_eq!(s.reader.feed.queue.len(), 0);
    assert_eq!(s.dropped_samples(), 0);
}

fn read_signal(s: &mut dyn Source, buf: &mut [Complex32]) {
    let start = Instant::now();
    loop {
        let n = s.read(buf).unwrap();
        if buf[..n].iter().any(|s| s.norm_sqr() > 0.0) {
            return;
        }
        assert!(start.elapsed().as_secs() < 3, "no signal");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

// Opt in separately to powering a compatible external LNA. Never save IQ.
#[test]
#[ignore = "requires an Airspy Mini and explicit antenna power setting"]
fn measure_airspy_retune() {
    let bias = std::env::var("AIRSPY_TEST_BIAS").expect("specify on or off");
    assert!(matches!(bias.as_str(), "on" | "off"));
    let mut s = AirspySource::open(&Args::parse(&format!("freq=98M,bias={bias}")), 6e6).unwrap();
    assert_eq!(s.sample_rate(), 6e6);
    let mut buf = vec![Complex32::default(); 65536];
    for _ in 0..10 {
        read_signal(&mut s, &mut buf);
    }
    let mut before = Vec::new();
    let mut after = Vec::new();
    let mut first = Vec::new();
    for i in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(80));
        before.push(s.reader.feed.queue.len());
        let t = Instant::now();
        s.set_center_frequency(if i % 2 == 0 { 99e6 } else { 98e6 }).unwrap();
        after.push(s.reader.feed.queue.len());
        read_signal(&mut s, &mut buf);
        first.push(t.elapsed().as_micros());
    }
    before.sort_unstable();
    after.sort_unstable();
    first.sort_unstable();
    println!("6 MS/s, bias={bias}, median queued samples {} -> {}, first read {} us, dropped {}",
        before[4], after[4], first[4], s.dropped_samples());
}

#[test]
#[ignore = "requires an Airspy HF+ without antenna power"]
fn measure_airspyhf_retune() {
    let mut s = crate::airspyhf::AirspyHfSource::open(&Args::parse("freq=98M"), 768000.).unwrap();
    let mut buf = vec![Complex32::default(); 8192];
    let mut times = Vec::new();
    for i in 0..6 {
        read_signal(&mut s, &mut buf);
        let t = Instant::now();
        let mut result = s.start_tune(if i % 2 == 0 { 99e6 } else { 98e6 }).unwrap();
        while result.is_none() {
            assert!(t.elapsed().as_secs() < 3);
            std::thread::sleep(std::time::Duration::from_millis(2));
            result = s.poll_tune().transpose().unwrap();
        }
        read_signal(&mut s, &mut buf);
        times.push(t.elapsed().as_micros());
    }
    times.sort_unstable();
    println!("HF+ {} S/s, median tune to first read {} us", s.sample_rate(), times[2]);
}

/// Separate steady reception from losses caused by a deliberately stalled reader.
/// Run serially with the other hardware tests. No samples leave memory.
#[test]
#[ignore = "requires both Airspys and explicit Mini antenna power setting"]
fn measure_airspy_queue_losses() {
    fn probe(s: &mut dyn Source) {
        let mut buf = vec![Complex32::default(); 65536];
        read_signal(s, &mut buf);
        let start = Instant::now();
        let mut count = 0;
        while start.elapsed().as_secs() < 2 {
            let n = s.read(&mut buf).unwrap();
            if n == 0 {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            count += n;
        }
        println!("{} S/s, {count} samples in {:?}, steady {:?}", s.sample_rate(), start.elapsed(), s.notes());
        std::thread::sleep(std::time::Duration::from_millis(300));
        read_signal(s, &mut buf);
        let notes = s.notes();
        println!("after 300 ms pause {notes:?}");
        assert!(notes.iter().any(|n| n.contains("Queue timeout ") && !n.contains("Queue timeout 0,")));
    }
    let bias = std::env::var("AIRSPY_TEST_BIAS").expect("specify on or off");
    assert!(matches!(bias.as_str(), "on" | "off"));
    probe(&mut AirspySource::open(&Args::parse(&format!("freq=98M,bias={bias}")), 6e6).unwrap());
    probe(&mut crate::airspyhf::AirspyHfSource::open(&Args::parse("freq=98M,bias=off"), 912000.).unwrap());
}
