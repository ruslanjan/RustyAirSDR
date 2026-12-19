// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Unit tests for the NXDN layer: LICH round trip, CRC sensitivity, channel encode / decode with bit errors, message round trips.
use crate::chan::{self, Ch};
use crate::lich::{self, Lich};
use crate::{crc, msg};

#[test]
fn lich_round_trip() {
    for v in 0..128 {
        let l = Lich { rfct: (v >> 5) & 3, fct: (v >> 3) & 3, opt: (v >> 1) & 3, dir: v & 1 };
        let e = lich::encode(&l);
        assert_eq!(lich::decode(e), Some(l));
        assert_eq!(lich::decode(e ^ 0x80), None);
    }
}

#[test]
fn pn9_starts_with_seed() {
    let mut p = [0u8; 8];
    lich::pn9(&mut p);
    assert_eq!(p, [0, 0, 1, 0, 0, 1, 1, 1]);
}

#[test]
fn crc_catches_bit_error() {
    let mut b = [0u8; 40];
    for (i, x) in b.iter_mut().enumerate() {
        *x = ((i * 7 + 3) % 5 < 2) as u8;
    }
    let (a, c, d) = (crc::crc6(&b), crc::crc12(&b), crc::crc16(&b));
    b[13] ^= 1;
    assert!(crc::crc6(&b) != a && crc::crc12(&b) != c && crc::crc16(&b) != d);
}

#[test]
fn channels_round_trip_and_fix_errors() {
    for (c, fix) in [(Ch::Sacch, 3usize), (Ch::Facch1, 3), (Ch::Cac, 10), (Ch::Scch, 3)] {
        let ni = chan::info_bits(c);
        let na = chan::air_bits(c);
        let mut info = [0u8; 155];
        for (i, x) in info.iter_mut().enumerate() {
            *x = ((i * 13 + 5) % 7 < 3) as u8;
        }
        let mut air = [0u8; 300];
        chan::encode(c, &info[..ni], &mut air[..na]).unwrap();
        let mut soft = [0f32; 300];
        for k in 0..na {
            soft[k] = if air[k] != 0 { 1.0 } else { -1.0 };
        }
        for e in 0..fix {
            let k = (e * 977 + 11) % na;
            soft[k] = -soft[k];
        }
        let mut out = [0u8; 155];
        let d = chan::decode(c, &soft[..na], &mut out[..ni]).unwrap();
        assert!(d.ok);
        assert_eq!(&out[..ni], &info[..ni]);
        assert_eq!(d.errs as usize, fix);
    }
}

#[test]
fn message_round_trips() {
    let mut m = msg::Msg { typ: msg::VCALL, call_type: 4, option: 9, src: 1234, dst: 4321, cipher: 2, key_id: 17, ..Default::default() };
    let mut bits = [0u8; 72];
    assert_eq!(msg::build(&m, &mut bits), 64);
    let mut p = msg::Msg::default();
    assert!(msg::parse(&bits[..64], &mut p));
    assert_eq!(p, m);
    assert!(!msg::parse(&bits[..63], &mut p));
    m = msg::Msg { typ: msg::SD_DATA, block: 3, text: *b"HELLO\0\0\0", text_len: 5, ..Default::default() };
    assert_eq!(msg::build(&m, &mut bits), 80);
    assert!(!msg::parse(&bits[..70], &mut p));
    assert_eq!(p.typ, msg::SD_DATA);
}

#[test]
fn vcall_octets_match_nxdn_layout() {
    // Octets from a clear group call (issue #716): type 01, CC option 00, call type 001 in the top bits of octet 2, source 1001, talkgroup 200, cipher 0, key 0.
    let bytes = [0x01u8, 0x00, 0x20, 0x03, 0xE9, 0x00, 0xC8, 0x00];
    let bits: Vec<u8> = bytes.iter().flat_map(|&b| (0..8).rev().map(move |i| (b >> i) & 1)).collect();
    let mut p = msg::Msg::default();
    assert!(msg::parse(&bits, &mut p));
    assert_eq!(p.typ, msg::VCALL);
    assert_eq!((p.option, p.call_type), (0, 1));
    assert_eq!((p.src, p.dst), (1001, 200));
    assert_eq!((p.cipher, p.key_id), (0, 0));
}

#[test]
fn voice_call_assignment_round_trips() {
    let m =
        msg::Msg { typ: msg::VCALL_ASSGN, call_type: 1, option: 0x80, src: 1001, dst: 2002, timer: 5, channel: 517, ..Default::default() };
    let mut bits = [0u8; 144];
    assert_eq!(msg::build(&m, &mut bits), 72);
    let mut p = msg::Msg::default();
    assert!(msg::parse(&bits[..72], &mut p));
    assert_eq!(p, m);
    assert!(!msg::parse(&bits[..58], &mut p));
    assert_eq!(msg::msg_name(msg::VCALL_ASSGN), "VCALL_ASSGN\0");
    // DFA: bandwidth, outbound and inbound frequency numbers after the timer
    let m = msg::Msg { typ: msg::VCALL_ASSGN_DUP, src: 7, dst: 9, ofn: 0x1234, ifn: 0x2345, ..Default::default() };
    assert_eq!(msg::build(&m, &mut bits), 96);
    assert!(msg::parse(&bits[..96], &mut p));
    assert_eq!((p.typ, p.src, p.dst, p.ofn, p.ifn), (msg::VCALL_ASSGN_DUP, 7, 9, 0x1234, 0x2345));
}

/// Bit positions of VCALL_ASSGN as DSD-FME (nxdn_element.c) reads them from the message: CC option at 8, call type at 16, source at 24,
/// destination at 40, call timer at 56, channel at 62 (10 bits).
#[test]
fn voice_call_assignment_bit_positions() {
    let mut bits = [0u8; 144];
    let mut put = |at: usize, w: usize, v: u32| {
        for i in 0..w {
            bits[at + i] = ((v >> (w - 1 - i)) & 1) as u8;
        }
    };
    put(0, 8, 0x04);
    put(8, 8, 0x80);
    put(16, 3, 4);
    put(24, 16, 0xBEEF);
    put(40, 16, 0x0123);
    put(56, 6, 0x15);
    put(62, 10, 0x2A5);
    let mut p = msg::Msg::default();
    assert!(msg::parse(&bits, &mut p));
    assert_eq!((p.typ, p.option, p.call_type, p.src, p.dst, p.timer, p.channel), (4, 0x80, 4, 0xBEEF, 0x0123, 0x15, 0x2A5));
}

/// SITE_INFO as DSD-FME reads it: location 8, channel structure 32, service 48, restriction 64, channel access 88, version 112,
/// adjacent sites 120, control channels 1 and 2 at 124 and 134.
#[test]
fn site_info_fields_and_dfa() {
    let m = msg::Msg {
        typ: msg::SITE_INFO,
        location: 0x0A4C2B,
        cs_info: 0x1234,
        service: 0xB000,
        rst_info: 0x00ABCD,
        ca_info: (1 << 23) | (3 << 21) | (3 << 18),
        channel: 0x101,
        channel2: 0x0FF,
        ..Default::default()
    };
    let mut bits = [0u8; 147];
    assert_eq!(msg::build(&m, &mut bits), 144);
    assert_eq!(&bits[124..134], &[0, 1, 0, 0, 0, 0, 0, 0, 0, 1]);
    let mut p = msg::Msg::default();
    assert!(msg::parse(&bits, &mut p));
    assert_eq!(p, m);
    assert!(msg::dfa(p.ca_info));
    assert_eq!(msg::dfa_freq_hz(p.ca_info, 100), Some(400e6 + 312_500.0));
    assert_eq!(msg::dfa_freq_hz(0, 100), None);
    assert_eq!(msg::dfa_freq_hz((1 << 23) | (7 << 18) | (2 << 21), 100), None);
}

/// The Type-D SCCH CRC-7 (DSD-FME `crc7_scch`: x^7 + x^3 + 1, start all ones): all-zero bits give the start value shifted
/// through the register, and a SACCH block does not pass as an SCCH.
#[test]
fn scch_crc7() {
    assert_eq!(crate::crc::crc7(&[]), 0x7F);
    assert_eq!(crate::crc::crc7(&[0]), 0x77);
    let info = [1u8, 0, 1, 1, 0, 0, 1, 0, 1, 1, 1, 0, 0, 0, 1, 0, 1, 0, 0, 1, 1, 0, 1, 0, 1, 1];
    let mut air = [0u8; 60];
    chan::encode(Ch::Sacch, &info, &mut air).unwrap();
    let soft: Vec<f32> = air.iter().map(|&b| if b != 0 { 1.0 } else { -1.0 }).collect();
    let mut out = [0u8; 26];
    assert!(!chan::decode(Ch::Scch, &soft, &mut out).unwrap().ok);
}
