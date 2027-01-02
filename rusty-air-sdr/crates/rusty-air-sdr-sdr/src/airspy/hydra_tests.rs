// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The HydraSDR RFOne on the Airspy driver, against a fake radio that
//! answers as `hydrasdr_shared.c` expects of the firmware.

use super::fake::{Bench, Ev, get, put, requests};
use super::*;
use crate::guard;

const RATES: [u32; 2] = [10_000_000, 2_500_000];

fn off() -> Ev {
    put(req::RECEIVER_MODE, 0, 0)
}

fn bias(on: bool) -> Ev {
    put(hydra::SET_RF_BIAS, 0, u16::from(on))
}

fn freq(hz: u64) -> Ev {
    Ev::Out(req::SET_FREQ, 0, 0, hz.to_le_bytes().to_vec())
}

/// Firmware that lists its formats and bandwidths. 20 Msps sends 8-bit
/// samples: not used here.
fn new_firmware() -> Bench {
    let b = Bench::new(Board::HydraSdr, &[20_000_000, 10_000_000, 2_500_000]);
    let mut s = b.now();
    s.caps = Some(hydra::CAP_EXTENDED_SAMPLERATES | hydra::CAP_BANDWIDTH);
    s.formats = vec![(8, 0), (12, 0), (12, 0)];
    s.bandwidths = vec![1_700_000, 6_000_000, 10_000_000, 12_000_000];
    drop(s);
    b
}

#[test]
fn old_firmware_like_an_airspy_with_its_own_requests() {
    let b = Bench::new(Board::HydraSdr, &RATES);
    let (mut s, _tx) = b.start("gain=21,bias=on,freq=1090M", 2.4e6);
    assert_eq!((s.model(), s.sample_rate()), ("RFOne", 2.5e6));
    let d = s.describe();
    assert!(
        d.starts_with("HydraSDR RFOne 1234 (2.5 Msps, gain 21"),
        "{d}"
    );
    assert!(d.contains("ANT"));
    let log = b.take_log();
    // the frequency is 64 bits
    assert!(log.contains(&freq(1_090_000_000)));
    assert!(b.now().bias && b.now().port == 0);
    // no bandwidth request to firmware that has none
    assert!(!requests(&log).contains(&(hydra::GET_BANDWIDTHS, guard::Dir::In)));
    s.set_center_frequency(1.7e9).unwrap();
    assert_eq!(b.take_log(), [freq(1_700_000_000)]);
    // its own stage keys, so that its sliders are kept apart from an Airspy's
    let keys: Vec<_> = s.gain_stages().iter().map(|g| g.key.clone()).collect();
    assert_eq!(keys, ["hydrasdr.lna", "hydrasdr.mixer", "hydrasdr.vga"]);
    s.set_gain_stage("hydrasdr.mixer", 3.0).unwrap();
    assert_eq!(b.take_log(), [get(req::SET_MIXER_GAIN, 3)]);
    assert!(s.set_gain_stage("airspy.lna", 3.0).is_err());
    drop(s);
    assert_eq!(b.take_log(), [off(), Ev::StreamClosed, bias(false)]);
}

/// The order of libhydrasdr: the receiver on, the bandwidth, the halt, the
/// transfers.
#[test]
fn start_sequence_of_new_firmware() {
    let b = new_firmware();
    // bias on a CABLE input: left off, the bias tee is on ANT only
    let (mut s, _tx) = b.start("port=cable1,bias=on,freq=100M", 15e6);
    let want = [
        off(),
        get(req::VERSION_STRING_READ, 0),
        get(hydra::GET_CAPABILITIES, 0),
        get(req::GET_SAMPLERATES, 0),
        get(req::GET_SAMPLERATES, 3),
        Ev::In(req::GET_SAMPLERATES, 1, 3),
        get(hydra::GET_BANDWIDTHS, 0),
        get(hydra::GET_BANDWIDTHS, 4),
        get(req::SET_PACKING, 0),
        get(req::SET_SAMPLERATE, 1),
        get(hydra::SET_RF_PORT, 1),
        freq(100_000_000),
        get(req::SET_MIXER_AGC, 1),
        get(req::SET_LNA_AGC, 1),
        get(req::SET_VGA_GAIN, 5),
        bias(false),
        off(),
        put(req::RECEIVER_MODE, 1, 0),
        // the narrowest filter that passes 10 Msps
        get(hydra::SET_BANDWIDTH, 2),
        Ev::ClearHalt,
        Ev::Stream(16, 262_144),
    ];
    assert_eq!(b.take_log(), want);
    assert_eq!(s.sample_rate(), 10e6);
    assert!(s.describe().contains("CABLE1"), "{}", s.describe());
    // the switch is grey, and on is refused without a request
    assert!(!s.controls().bias_tee);
    assert!(s.set_bias_tee(true).is_err());
    assert!(b.take_log().is_empty());
    s.set_bias_tee(false).unwrap();
    assert_eq!(b.take_log(), [bias(false)]);
}

#[test]
fn refused_settings() {
    // an input that the radio does not take: only ANT may fail (old firmware)
    for (args, answer, starts) in [
        ("port=cable1", 1, true),
        ("port=cable1", 0, false),
        ("port=ant", 0, true),
    ] {
        let b = new_firmware();
        b.now().port_answer = answer;
        assert_eq!(
            b.try_start(args, 2.4e6).0.is_ok(),
            starts,
            "{args} {answer}"
        );
        assert!(starts || (!b.now().rx && !b.now().bias));
    }
    // packed samples would be noise here
    let b = new_firmware();
    b.now().refuse = vec![get(req::SET_PACKING, 0)];
    let e = b.try_start("bias=on", 2.4e6).0.err().unwrap().to_string();
    assert!(e.contains("HydraSDR: sample packing"), "{e}");
    assert!(b.take_log().ends_with(&[off(), bias(false)]));
    // without its bandwidth it runs
    let b = new_firmware();
    b.now().refuse = vec![get(hydra::SET_BANDWIDTH, 2)];
    assert!(b.try_start("", 8e6).0.is_ok());
    // rates are not made up for this radio
    let b = Bench::new(Board::HydraSdr, &[]);
    assert!(b.try_start("", 2.4e6).0.is_err());
}

#[test]
fn firmware_with_no_raw_rate_is_an_error() {
    let b = new_firmware();
    b.now().formats = vec![(16, 1); 3];
    let e = b.try_start("", 2e6).0.err().unwrap().to_string();
    assert!(e.contains("HydraSDR library"), "{e}");
    assert!(!e.contains("Airspy"), "{e}");
}

/// The list of the guard is what the driver sends, and no more.
#[test]
fn the_guard_lists_what_the_driver_sends() {
    let b = new_firmware();
    drop(b.start("gain=10,bias=on", 2.4e6));
    assert_eq!(
        requests(&b.take_log()),
        guard::tests::listed(&guard::HYDRASDR)
    );
}

#[test]
fn ids_and_arguments() {
    let is = |vid, pid, sn| hydra::is_hydra_id(vid, pid, sn);
    assert!(is(0x38af, 0x0001, ""));
    assert!(is(0x1d50, 0x60a1, "HYDRASDR SN:00000000DEADBEEF"));
    assert!(!is(0x1d50, 0x60a1, "AIRSPY SN:0000000000001234"));
    assert!(AirspyConfig::from_args(&Args::parse("port=4"), 1e6).is_err());
    let c = AirspyConfig::from_args(&Args::parse("port=CABLE2"), 1e6).unwrap();
    assert_eq!(c.port, 2);
}

#[test]
fn retune_drops_pending_hydra_samples() {
    let b = Bench::new(Board::HydraSdr, &RATES);
    let (mut s, _stream) = b.start("freq=98M", 2.4e6);
    s.reader.feed.push(&[Complex32::new(0.1, 0.2); 64]);
    s.set_center_frequency(99e6).unwrap();
    assert!(s.reader.feed.queue.is_empty());
}
