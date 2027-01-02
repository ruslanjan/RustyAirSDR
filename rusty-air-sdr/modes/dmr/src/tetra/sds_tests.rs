// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Short data through the whole signalling path: a MAC-RESOURCE (or MAC-RESOURCE + MAC-END) block with a D-SDS-DATA
//! or D-STATUS becomes a decode; a LIP report gets a position that the map takes. The addresses are made up.

use super::lip::build::{self, put};
use super::rx::TetraReceiver;
use super::sds::{Sds, SdsSeen, parse};
use rusty_air_sdr_core::{Decode, Receiver, RxOutput};

const DEST: u64 = 0x00_2710; // the dispatcher (MAC address)
const RADIO: u64 = 1_234_567;

/// D-SDS-DATA from `issi` with a type 4 user data of protocol `pid`.
fn sds_data(issi: u64, pid: u64, ud: &[u8]) -> Vec<u8> {
    let mut b = vec![];
    put(&mut b, 15, 5);
    put(&mut b, 1, 2);
    put(&mut b, issi, 24);
    put(&mut b, 3, 2);
    put(&mut b, 8 + ud.len() as u64, 11);
    put(&mut b, pid, 8);
    b.extend_from_slice(ud);
    b
}

/// One SCH/F block (268 bits): MAC-RESOURCE to `DEST` with `enc` (air interface encryption mode), BL-UDATA, CMCE, `pdu`.
/// `frag`: the PDU goes on in a MAC-END; the block then holds only its first bits.
fn block(pdu: &[u8], enc: u64, frag: bool) -> Vec<u8> {
    let mut w = vec![];
    put(&mut w, 0, 2);
    put(&mut w, u64::from(!frag), 1); // fill bits
    put(&mut w, 0, 1);
    put(&mut w, enc, 2);
    put(&mut w, 0, 1);
    let octets = (43 + 7 + pdu.len() + 8) / 8;
    put(&mut w, if frag { 0x3F } else { octets as u64 }, 6);
    put(&mut w, 1, 3);
    put(&mut w, DEST, 24);
    put(&mut w, 0, 3); // no power control, slot granting, channel allocation
    put(&mut w, 2, 4); // BL-UDATA
    put(&mut w, 2, 3); // CMCE
    let room = 268 - w.len();
    w.extend_from_slice(&pdu[..pdu.len().min(room)]);
    if !frag {
        w.push(1);
    }
    w.resize(268, 0);
    w
}

/// The MAC-END (SCH/F) with the rest of a fragmented PDU.
fn mac_end(rest: &[u8]) -> Vec<u8> {
    let mut w = vec![];
    put(&mut w, 1, 2);
    put(&mut w, 1, 1); // MAC-END
    put(&mut w, 1, 1); // fill bits
    put(&mut w, 0, 1);
    put(&mut w, ((13 + rest.len() + 8) / 8) as u64, 6);
    put(&mut w, 0, 2);
    w.extend_from_slice(rest);
    w.push(1);
    w.resize(268, 0);
    w
}

fn field<'a>(d: &'a Decode, k: &str) -> Option<&'a str> {
    d.fields
        .iter()
        .find(|(a, _)| a == k)
        .map(|(_, v)| v.as_str())
}

fn run(rx: &mut TetraReceiver, b: &[u8], now: f64) -> Vec<Decode> {
    rx.out.clear();
    rx.mac_block(b, 1, now);
    std::mem::take(&mut rx.out)
}

#[test]
fn signalling_counts_refresh_without_fabricating_a_data_decode() {
    let mut rx = TetraReceiver::new();
    let mut out = RxOutput::default();
    let mut blk = rusty_air_sdr_tetra::abi::MacBlock::default();
    blk.by_pd = [0, 1, 0, 0, 2, 3, 0, 1];
    rx.apply_block(&blk, &[], &[], 1.0);
    rx.process(&[], &mut out);
    assert!(out.decodes.is_empty());
    let table = &out.tables[0];
    for (name, value) in [
        ("Mobility (MM) PDUs", "1"),
        ("Packet data (SNDCP) PDUs", "2"),
        ("Network (MLE) PDUs", "3"),
        ("PD 7 PDUs", "1"),
        ("Short data decodes", "0 total"),
    ] {
        assert!(
            table
                .rows
                .iter()
                .any(|row| row[0] == name && row[1] == value)
        );
    }
    out.clear();
    rx.process(&[], &mut out);
    assert!(out.tables.is_empty());
    rx.reset();
    assert_eq!(rx.cell.by_pd, [0; 8]);
}

#[test]
fn a_short_location_report_goes_on_the_map() {
    let mut rx = TetraReceiver::new();
    let pdu = sds_data(RADIO, 0x0A, &build::short(54.68916, 25.2798, 1, 20, 8, 3));
    let d = run(&mut rx, &block(&pdu, 0, false), 1.0);
    assert_eq!(d.len(), 1, "{d:?}");
    let d = &d[0];
    let (la, lo) = d.position.expect("a position");
    assert!((la - 54.68916).abs() < 1e-5 && (lo - 25.2798).abs() < 2e-5);
    assert_eq!(field(d, "source"), Some("1234567"));
    assert_eq!(field(d, "to"), Some("10000"));
    assert_eq!(field(d, "event"), Some("location"));
    assert_eq!(field(d, "speed_kmh"), Some("20"));
    assert_eq!(field(d, "heading_deg"), Some("180"));
    assert_eq!(field(d, "reason"), Some("push-to-talk"));
    assert_eq!(field(d, "position_error_m"), Some("20"));
    assert!(d.summary.contains("54.68916, 25.27980"), "{}", d.summary);
    // the map (rusty-air-sdr-geo track::object_key) names a track by the first of its ID_FIELDS that a decode has:
    // `source`, the radio's ISSI, must be the only one here
    for k in [
        "icao",
        "hex",
        "mmsi",
        "address",
        "serial",
        "callsign",
        "registration",
        "reg",
        "flight",
        "name",
        "id",
        "src",
        "from",
    ] {
        assert_eq!(field(d, k), None, "{k}");
    }
    // the network sends it again on another slot: not shown twice; the same report a minute later is news
    assert!(run(&mut rx, &block(&pdu, 0, false), 3.0).is_empty());
    assert_eq!(run(&mut rx, &block(&pdu, 0, false), 63.0).len(), 1);
    assert_eq!(rx.cell.by_pd[2], 3);
    assert_eq!(rx.cell.short_data, [0, 0, 2, 0]);
    let table = rx.cell_table();
    assert!(
        table
            .rows
            .iter()
            .any(|r| r[0] == "Location reports" && r[1] == "2")
    );
    rx.reset();
    assert_eq!(rx.cell.short_data, [0; 4]);
}

#[test]
fn encrypted_signalling_gives_nothing() {
    let mut rx = TetraReceiver::new();
    let pdu = sds_data(RADIO, 0x0A, &build::short(54.0, 25.0, 1, 20, 8, 3));
    for enc in 1..4 {
        assert!(run(&mut rx, &block(&pdu, enc, false), 1.0).is_empty());
    }
    assert_eq!(rx.cell.by_pd, [0; 8]);
    assert_eq!(rx.cell.short_data, [0; 4]);
}

#[test]
fn a_long_report_in_two_fragments() {
    let mut rx = TetraReceiver::new();
    let lip = build::long(-33.8688, 151.2093, 8, 1201 + 25, 25, 192, 0, Some(RADIO));
    // the calling party unknown (type identifier 0) and a text tail that makes it longer than one block
    let mut pdu = vec![];
    put(&mut pdu, 15, 5);
    put(&mut pdu, 0, 2);
    put(&mut pdu, 3, 2);
    let mut ud = lip.clone();
    // a type 5 element the receiver does not read (identifier 3), 128 bits, before the end
    put(&mut ud, 3, 5);
    put(&mut ud, 0, 6);
    put(&mut ud, 16 - 7, 7);
    ud.extend(std::iter::repeat_n(0u8, 128));
    put(&mut pdu, 8 + ud.len() as u64, 11);
    put(&mut pdu, 0x0A, 8);
    pdu.extend_from_slice(&ud);
    assert!(pdu.len() > 218);
    let first = block(&pdu, 0, true);
    assert!(run(&mut rx, &first, 1.0).is_empty());
    let d = run(&mut rx, &mac_end(&pdu[218..]), 1.1);
    assert_eq!(d.len(), 1, "{d:?}");
    let d = &d[0];
    let (la, lo) = d.position.unwrap();
    assert!((la + 33.8688).abs() < 1e-5 && (lo - 151.2093).abs() < 2e-5);
    // the radio is named by the report's terminal identification
    assert_eq!(field(d, "source"), Some("1234567"));
    assert_eq!(field(d, "alt_m"), Some("1050"));
    assert_eq!(field(d, "heading_deg"), Some("270"));
    assert_eq!(field(d, "speed_kmh"), Some("25"));
    assert_eq!(field(d, "reason"), Some("powered on"));
    assert_eq!(field(d, "report"), Some("long, circle with altitude"));
}

#[test]
fn text_status_and_other_data() {
    let mut rx = TetraReceiver::new();
    // simple text, ISO 8859-1
    let mut ud = vec![];
    put(&mut ud, 1, 8);
    for c in "KEEP CLEAR".bytes() {
        put(&mut ud, c.into(), 8);
    }
    let d = run(&mut rx, &block(&sds_data(RADIO, 0x02, &ud), 0, false), 1.0);
    assert_eq!(field(&d[0], "text"), Some("KEEP CLEAR"));
    assert_eq!(d[0].position, None);
    // text messaging with the SDS-TL header (SDS-TRANSFER, message reference 7, no storage), the 7-bit alphabet
    let mut ud = vec![];
    put(&mut ud, 0, 4);
    put(&mut ud, 0, 2);
    put(&mut ud, 0, 1);
    put(&mut ud, 0, 1);
    put(&mut ud, 7, 8);
    put(&mut ud, 0, 1);
    put(&mut ud, 0, 7);
    // "Hi!" packed: septets 0x48 0x69 0x21, least significant bit first
    let s = [0x48u32, 0x69, 0x21];
    let mut acc = 0u64;
    for (i, &c) in s.iter().enumerate() {
        acc |= u64::from(c) << (7 * i);
    }
    for i in 0..3 {
        put(&mut ud, (acc >> (8 * i)) & 0xFF, 8);
    }
    let (from, s) = parse(&sds_data(RADIO, 0x82, &ud)).unwrap();
    assert_eq!(from, Some(RADIO as u32));
    assert_eq!(
        s,
        Sds::Text {
            pid: 0x82,
            text: "Hi!".into()
        }
    );
    // a status
    let mut st = vec![];
    put(&mut st, 8, 5);
    put(&mut st, 1, 2);
    put(&mut st, RADIO, 24);
    put(&mut st, 32769, 16);
    let d = run(&mut rx, &block(&st, 0, false), 2.0);
    assert_eq!(
        (field(&d[0], "status"), field(&d[0], "event")),
        (Some("32769"), Some("status"))
    );
    // another protocol: hex
    let (_, s) = parse(&sds_data(
        RADIO,
        0x05,
        &[1, 0, 1, 0, 1, 1, 0, 0, 1, 1, 1, 1],
    ))
    .unwrap();
    assert_eq!(
        s,
        Sds::Data {
            pid: Some(5),
            bits: 12,
            hex: "AC F0".into()
        }
    );
    // a LIP PDU that is not a report, or a cut one: data, no position
    let (_, s) = parse(&sds_data(RADIO, 0x0A, &[1, 0, 0, 0, 0, 0])).unwrap();
    assert!(matches!(s, Sds::Data { pid: Some(10), .. }));
    let other = sds_data(RADIO, 0x0A, &[1, 0, 0, 0, 0, 0]);
    assert_eq!(run(&mut rx, &block(&other, 0, false), 3.0).len(), 1);
    assert_eq!(rx.cell.short_data, [1, 1, 0, 1]);
    assert!(parse(&sds_data(RADIO, 0x0A, &build::short(1.0, 1.0, 0, 0, 0, 0))[..100]).is_none());
}

#[test]
fn a_stored_text_with_a_forward_address_reads() {
    for (kind, bits) in [(0u64, 8), (1, 24), (2, 48), (7, 0)] {
        let mut ud = vec![];
        put(&mut ud, 0, 4 + 2 + 1);
        put(&mut ud, 1, 1); // stored
        put(&mut ud, 7, 8);
        put(&mut ud, 3, 5);
        put(&mut ud, kind, 3);
        put(&mut ud, 0x5A, bits);
        put(&mut ud, 1, 8); // no time stamp, 8-bit alphabet
        for c in "MEET AT GATE".bytes() {
            put(&mut ud, c.into(), 8);
        }
        let (_, s) = parse(&sds_data(RADIO, 0x82, &ud)).unwrap();
        assert!(
            matches!(&s, Sds::Text { text, .. } if text == "MEET AT GATE"),
            "{kind}: {s:?}"
        );
    }
}

#[test]
fn a_repeated_report_is_shown_every_20_s() {
    let mut seen = SdsSeen::default();
    let shown: Vec<bool> = (0..6)
        .map(|k| seen.fresh(&[1, 0, 1], 5, 12.0 * f64::from(k)))
        .collect();
    assert_eq!(shown, [true, false, true, false, true, false]);
}
