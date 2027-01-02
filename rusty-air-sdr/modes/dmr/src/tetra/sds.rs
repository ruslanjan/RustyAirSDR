// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Clear short data of TETRA (EN 300 392-2 clauses 14.7.1.8, 14.7.1.11 and 29): D-STATUS and D-SDS-DATA become decodes.
//! A location report (LIP, protocol identifier 0x0A, `lip`) gets its position for the map, keyed by the sending
//! radio's ISSI (`source`). Text messages (protocol identifiers 0x02, 0x09 and with the SDS-TL header 0x82, 0x89) are
//! decoded by their text coding scheme; other data is shown as hex. Only PDUs of signalling that is not encrypted on
//! the air interface reach here (`rusty_air_sdr_tetra` hands over none of an encrypted MAC-RESOURCE).
//! After core/src/tetra/tetra_sds.cpp and tetra_sdstext.h.

use super::lip::{self, Rd};
use super::rx::TetraReceiver;
use rusty_air_sdr_core::Decode;
use rusty_air_sdr_tetra::abi::MacBlock;
use std::collections::HashMap;

/// The same short data again within this many seconds is a repeat of the network (sent on several slots), not news.
const REPEAT_S: f64 = 20.0;

/// The short data shown lately: a hash of its bits, and when.
#[derive(Default)]
pub struct SdsSeen(HashMap<u64, f64>);

impl SdsSeen {
    pub(super) fn fresh(&mut self, bits: &[u8], addr: i32, now: f64) -> bool {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        bits.hash(&mut h);
        addr.hash(&mut h);
        let k = h.finish();
        if self.0.len() > 512 {
            self.0.retain(|_, t| now - *t < REPEAT_S && now >= *t);
        }
        // (the time stays that of the one shown: a radio that repeats its report every 10 s is shown every 20 s)
        if self
            .0
            .get(&k)
            .is_some_and(|t| now >= *t && now - *t < REPEAT_S)
        {
            return false;
        }
        self.0.insert(k, now);
        true
    }
}

/// What one PDU said.
#[derive(Clone, Debug, PartialEq)]
pub enum Sds {
    Status(u16),
    Location(lip::Lip),
    Text {
        pid: u8,
        text: String,
    },
    /// Data of another protocol identifier (or one that did not decode): its bits as hex.
    Data {
        pid: Option<u8>,
        bits: usize,
        hex: String,
    },
}

/// A D-STATUS or D-SDS-DATA PDU (from its PDU type): the calling party's SSI (when stated) and the content.
pub fn parse(b: &[u8]) -> Option<(Option<u32>, Sds)> {
    let mut r = Rd::new(b, 0, b.len());
    let ty = r.get(5);
    if ty != 8 && ty != 15 {
        return None;
    }
    // calling party type identifier: 1 SSI, 2 SSI and extension (country and network codes)
    let cpti = r.get(2);
    let calling = (cpti == 1 || cpti == 2).then(|| r.get(24) as u32);
    if cpti == 2 {
        r.get(24);
    }
    if ty == 8 {
        let st = r.get(16) as u16;
        return (!r.bad).then_some((calling, Sds::Status(st)));
    }
    // data type 0-2: 16, 32 or 64 bits of user defined data; 3: a length, then the protocol identifier and its data
    let dt = r.get(2);
    let len = match dt {
        0 => 16,
        1 => 32,
        2 => 64,
        _ => r.get(11) as usize,
    };
    if r.bad || r.left() < len {
        return None;
    }
    let (from, end) = (r.p, r.p + len);
    if dt != 3 || len < 8 {
        return Some((
            calling,
            Sds::Data {
                pid: None,
                bits: len,
                hex: hex(b, from, len),
            },
        ));
    }
    let mut u = Rd::new(b, from, end);
    let pid = u.get(8) as u8;
    let content = match pid {
        0x0A => lip::parse(b, u.p, end)
            .filter(|l| l.has_pos || l.long)
            .map(Sds::Location),
        0x02 | 0x09 => text(&mut u, false).map(|text| Sds::Text { pid, text }),
        0x82 | 0x89 => sds_tl_transfer(&mut u)
            .then(|| text(&mut u, true))
            .flatten()
            .map(|text| Sds::Text { pid, text }),
        _ => None,
    };
    Some((
        calling,
        content.unwrap_or_else(|| Sds::Data {
            pid: Some(pid),
            bits: len - 8,
            hex: hex(b, from + 8, len - 8),
        }),
    ))
}

/// The SDS-TL header of an SDS-TRANSFER (29.4.2.4): message type 0, delivery report request, service selection,
/// storage, message reference; with storage, the validity period and the forward address.
fn sds_tl_transfer(r: &mut Rd) -> bool {
    if r.get(4) != 0 {
        return false; // a report or an acknowledgement: no text
    }
    r.get(2);
    r.get(1);
    let storage = r.get(1);
    r.get(8);
    if storage == 1 {
        r.get(5);
        match r.get(3) {
            0 => {
                r.get(8); // short number address
            }
            1 => {
                r.get(24); // SSI
            }
            2 => {
                r.get(24); // TSI: SSI and network
                r.get(24);
            }
            3 => {
                // an external number: its count of digits, then the digits, filled up to an even count
                let n = r.get(8);
                for _ in 0..n.div_ceil(2) {
                    r.get(8);
                }
            }
            7 => {} // none
            _ => return false,
        }
    }
    !r.bad
}

/// A text message's text: the time stamp flag (SDS-TL text) or a reserved bit, the text coding scheme, then the text.
fn text(r: &mut Rd, tl: bool) -> Option<String> {
    let stamped = r.get(1) == 1 && tl;
    let tcs = r.get(7);
    if stamped {
        r.get(24);
    }
    if r.bad {
        return None;
    }
    let n = r.left();
    let at = r.p;
    let b = &r.b[at..at + n];
    let octets: Vec<u8> = b
        .chunks(8)
        .map(|c| {
            c.iter()
                .enumerate()
                .fold(0u8, |v, (i, &x)| v | (x & 1) << (7 - i))
        })
        .collect();
    let mut s = String::new();
    match tcs {
        0 => {
            // the 7-bit (GSM default) alphabet, septet n at bit 7n of the octets, least significant bit first
            let mut sept: Vec<u8> = (0..n / 7)
                .map(|i| {
                    let (byte, sh) = (i * 7 / 8, i * 7 % 8);
                    let mut v = u16::from(octets[byte]) >> sh;
                    if sh > 1 && byte + 1 < octets.len() {
                        v |= u16::from(octets[byte + 1]) << (8 - sh);
                    }
                    (v & 0x7F) as u8
                })
                .collect();
            while sept.last() == Some(&0) {
                sept.pop();
            }
            let mut it = sept.into_iter();
            while let Some(c) = it.next() {
                let ch = if c == 0x1B {
                    it.next().map_or(' ', gsm7_ext)
                } else {
                    char::from_u32(GSM7[c as usize]).unwrap_or('.')
                };
                printable(&mut s, ch);
            }
        }
        1 => {
            for &c in &octets[..n / 8] {
                printable(&mut s, char::from(c));
            }
        }
        26 => {
            let units: Vec<u16> = octets[..n / 16 * 2]
                .chunks(2)
                .map(|c| u16::from(c[0]) << 8 | u16::from(c[1]))
                .filter(|&u| u != 0)
                .collect();
            for ch in char::decode_utf16(units) {
                printable(&mut s, ch.unwrap_or('.'));
            }
        }
        _ => return None,
    }
    Some(s)
}

fn printable(s: &mut String, c: char) {
    if c == '\n' || (c >= ' ' && !('\u{7F}'..'\u{A0}').contains(&c)) {
        s.push(c);
    } else {
        s.push('.');
    }
}

const GSM7: [u32; 128] = [
    0x40, 0xA3, 0x24, 0xA5, 0xE8, 0xE9, 0xF9, 0xEC, 0xF2, 0xC7, 0x0A, 0xD8, 0xF8, 0x0D, 0xC5, 0xE5,
    0x394, 0x5F, 0x3A6, 0x393, 0x39B, 0x3A9, 0x3A0, 0x3A8, 0x3A3, 0x398, 0x39E, 0x20, 0xC6, 0xE6,
    0xDF, 0xC9, 0x20, 0x21, 0x22, 0x23, 0xA4, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x2B, 0x2C, 0x2D,
    0x2E, 0x2F, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D,
    0x3E, 0x3F, 0xA1, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D,
    0x4E, 0x4F, 0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0xC4, 0xD6, 0xD1,
    0xDC, 0xA7, 0xBF, 0x61, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x6B, 0x6C, 0x6D,
    0x6E, 0x6F, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0xE4, 0xF6, 0xF1,
    0xFC, 0xE0,
];

fn gsm7_ext(c: u8) -> char {
    match c {
        0x0A => '\u{0C}',
        0x14 => '^',
        0x28 => '{',
        0x29 => '}',
        0x2F => '\\',
        0x3C => '[',
        0x3D => '~',
        0x3E => ']',
        0x40 => '|',
        0x65 => '€',
        _ => ' ',
    }
}

/// `n` bits from `at` as hex octets (a short last octet padded with zero bits).
fn hex(b: &[u8], at: usize, n: usize) -> String {
    let bits = &b[at..(at + n).min(b.len())];
    bits.chunks(8)
        .map(|c| {
            let v = c
                .iter()
                .enumerate()
                .fold(0u8, |v, (i, &x)| v | (x & 1) << (7 - i));
            format!("{v:02X}")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The decode of one short data PDU sent to `to` (the MAC address, -1 unknown).
pub fn decode(calling: Option<u32>, to: i32, s: &Sds) -> Decode {
    let from = calling.map_or_else(|| "unknown".to_string(), |c| c.to_string());
    let mut d = match s {
        Sds::Location(l) => {
            let mut text = if l.has_pos {
                format!("TETRA location of {from}: {:.5}, {:.5}", l.lat, l.lon)
            } else {
                format!("TETRA location report of {from}: no position")
            };
            if let Some(v) = l.speed_kmh {
                text += &format!(", {v:.0} km/h");
            }
            if let Some(h) = l.heading_deg {
                text += &format!(", heading {h}°");
            }
            let why = l.reason.map(lip::reason_text).unwrap_or("");
            if !why.is_empty() {
                text += &format!(" ({why})");
            }
            let mut d = Decode::new(super::ID, text).field("event", "location");
            if l.has_pos {
                d = d
                    .at(l.lat, l.lon)
                    .field("lat", format!("{:.5}", l.lat))
                    .field("lon", format!("{:.5}", l.lon));
            }
            let report = if l.long {
                format!("long, {}", lip::shape_text(l.shape))
            } else {
                "short".to_string()
            };
            d = d.field("report", report);
            if let Some(v) = l.speed_kmh {
                d = d.field("speed_kmh", format!("{v:.0}"));
            }
            if let Some(h) = l.heading_deg {
                d = d.field("heading_deg", h);
            }
            if let Some(a) = l.alt_m {
                d = d.field("alt_m", format!("{a:.0}"));
            }
            if let Some(v) = l.vert_kmh {
                d = d.field("vertical_speed_kmh", format!("{v:.0}"));
            }
            if let Some(e) = l.error_m {
                d = d.field("position_error_m", format!("{e:.0}"));
            }
            if !why.is_empty() {
                d = d.field("reason", why);
            } else if let Some(r) = l.reason {
                d = d.field("reason", r);
            }
            if let Some((dd, hh, mm, ss)) = l.time_of_pos {
                d = d.field(
                    "time_of_position",
                    format!("day {dd} {hh:02}:{mm:02}:{ss:02} UTC"),
                );
            }
            if let Some(t) = l.time_elapsed {
                let t = ["under 5 s", "under 5 min", "under 30 min", "not known"][t as usize & 3];
                d = d.field("fix_age", t);
            }
            if let Some(st) = l.status {
                d = d.field("status", st);
            }
            d
        }
        Sds::Status(st) => Decode::new(super::ID, format!("TETRA status {st} from {from}"))
            .field("event", "status")
            .field("status", st),
        Sds::Text { pid, text } => {
            Decode::new(super::ID, format!("TETRA SDS text from {from}: {text}"))
                .field("event", "text")
                .field("pid", format!("0x{pid:02X}"))
                .field("text", text)
        }
        Sds::Data { pid, bits, hex } => {
            let mut d = Decode::new(
                super::ID,
                match pid {
                    Some(p) => format!("TETRA SDS from {from}: protocol 0x{p:02X}, {bits} bits"),
                    None => format!("TETRA SDS from {from}: {bits} bits"),
                },
            )
            .field("event", "data");
            if let Some(p) = pid {
                d = d.field("pid", format!("0x{p:02X}"));
            }
            d.field("data", hex)
        }
    };
    // a message names two ends and is no call
    d = d.field("kind", "data");
    // `source` is the reporting radio: the map's track of each radio is keyed by it
    let src = calling.or(match s {
        Sds::Location(l) => l.terminal_issi,
        _ => None,
    });
    if let Some(c) = src {
        d = d.field("source", c);
    }
    if to >= 0 {
        d = d.field("to", to);
    }
    d
}

impl TetraReceiver {
    /// The clear D-STATUS and D-SDS-DATA PDUs of a block whose bit ranges index `bits`.
    pub(super) fn on_sds(&mut self, bits: &[u8], blk: &MacBlock, now: f64) {
        for k in 0..(blk.n_cmce.clamp(0, 2) as usize) {
            let (a, b) = (blk.cmce_from[k] as usize, blk.cmce_to[k] as usize);
            let Some(pdu) = bits.get(a..b) else { continue };
            let to = blk.cmce_addr[k];
            let Some((calling, s)) = parse(pdu) else {
                continue;
            };
            if !self.sds_seen.fresh(pdu, to, now) {
                continue;
            }
            self.cell.short_data[match &s {
                Sds::Status(_) => 0,
                Sds::Text { .. } => 1,
                Sds::Location(_) => 2,
                Sds::Data { .. } => 3,
            }] += 1;
            let d = self
                .with_network(decode(calling, to, &s))
                .with_raw(rusty_air_sdr_core::rawhex::pack_bits(pdu));
            self.dirty = true;
            self.decodes += 1;
            self.out.push(d);
        }
    }
}
