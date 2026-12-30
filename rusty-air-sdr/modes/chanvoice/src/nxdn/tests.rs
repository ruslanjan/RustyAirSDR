// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::signal::{NxdnGen, schedule};
use super::*;
use rusty_air_sdr_core::{Complex32, Decode, RxOutput};

pub fn run(g: &mut dyn Generator, r: &mut dyn Receiver, secs: f64, block: usize) -> Vec<Decode> {
    let total = (secs * 48_000.0) as usize;
    let mut buf = vec![Complex32::new(0.0, 0.0); block];
    let mut out = RxOutput::default();
    let mut v = Vec::new();
    let mut done = 0;
    while done < total {
        let n = block.min(total - done);
        g.generate(&mut buf[..n]);
        out.clear();
        r.process(&buf[..n], &mut out);
        v.append(&mut out.decodes);
        done += n;
    }
    v
}

fn f<'a>(d: &'a Decode, k: &str) -> &'a str {
    d.fields
        .iter()
        .find(|x| x.0 == k)
        .map(|x| x.1.as_str())
        .unwrap_or("")
}

fn check(d: &[Decode]) {
    let s: Vec<&str> = d.iter().map(|d| d.summary.as_str()).collect();
    let has = |p: &dyn Fn(&Decode) -> bool| d.iter().any(p);
    assert!(
        has(&|d| f(d, "type") == "site" && f(d, "location") == "0A4C2B" && f(d, "ran") == "5"),
        "{s:#?}"
    );
    assert!(
        has(&|d| f(d, "type") == "call"
            && f(d, "src") == "1001"
            && f(d, "dst") == "200"
            && f(d, "released") == "true"
            && f(d, "voice_frames").parse::<u32>().unwrap_or(0) >= 90),
        "{s:#?}"
    );
    assert!(
        has(&|d| f(d, "type") == "status" && f(d, "status") == "17" && f(d, "src") == "1002"),
        "{s:#?}"
    );
    assert!(
        has(&|d| f(d, "type") == "short_data" && f(d, "text") == "HELLO FROM NXDN96"),
        "{s:#?}"
    );
    assert!(
        has(&|d| f(d, "type") == "call" && f(d, "src") == "2001" && f(d, "baud") == "4800"),
        "{s:#?}"
    );
}

#[test]
fn whole_span_sees_clear_voice_but_not_a_site_or_a_released_call() {
    let mut g = NxdnGen::new(ID, schedule(), 30.0, 0.0, 0.0);
    let mut r = receiver();
    let mut heard = Vec::new();
    let mut current = None;
    for _ in 0..120 {
        for d in run(&mut g, r.as_mut(), 0.1, 4096) {
            if f(&d, "type") == "call" {
                current = (f(&d, "voice") == "on").then(|| f(&d, "baud").to_owned());
            }
        }
        if r.voice_active() {
            let baud = current.clone().expect("voice needs a call");
            if !heard.contains(&baud) {
                heard.push(baud);
            }
        }
    }
    assert_eq!(heard, ["2400", "4800"]);
    r.flush();
    assert!(!r.voice_active());
}

#[test]
fn clean_and_noisy() {
    for (snr, cfo, ppm) in [(30.0, 0.0, 0.0), (14.0, 600.0, 0.0), (16.0, -400.0, 80.0)] {
        let mut g = NxdnGen::new(ID, schedule(), snr, cfo, ppm);
        let mut r = rx::NxdnRx::new();
        let d = run(&mut g, &mut r, 12.0, 4096);
        check(&d);
    }
}

#[test]
fn block_sizes() {
    let s = |b: usize| {
        let mut g = NxdnGen::new(ID, schedule(), 20.0, 0.0, 0.0);
        let mut r = rx::NxdnRx::new();
        run(&mut g, &mut r, 12.0, b)
            .into_iter()
            .map(|d| d.summary)
            .collect::<Vec<_>>()
    };
    let a = s(4096);
    assert!(a.len() >= 5);
    assert_eq!(a, s(1));
    assert_eq!(a, s(37));
}

#[test]
fn junk() {
    let mut r = receiver();
    let mut out = RxOutput::default();
    r.process(&[], &mut out);
    let mut rng = crate::common::Rng::new(3);
    let x: Vec<Complex32> = (0..200_000)
        .map(|i| {
            if i % 1000 == 0 {
                Complex32::new(f32::NAN, f32::INFINITY)
            } else {
                Complex32::new(rng.gauss(), rng.gauss())
            }
        })
        .collect();
    r.process(&x, &mut out);
    assert!(out.decodes.is_empty());
    let _ = r.status();
}

#[test]
fn voice_to_codec() {
    let n = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let _g = crate::common::test_codec::install("ambe2", 12, n.clone());
    let mut g = super::generator();
    let mut r = super::rx::NxdnRx::new();
    let d = run(g.as_mut(), &mut r, 10.0, 4096);
    let counted: u64 = d
        .iter()
        .filter_map(|x| {
            x.fields
                .iter()
                .find(|f| f.0 == "voice_frames")
                .and_then(|f| f.1.parse::<u64>().ok())
        })
        .sum();
    let got = n.load(std::sync::atomic::Ordering::Relaxed);
    assert!(counted > 0 && got > 0, "counted {counted}, decoded {got}");
    assert_eq!(r.voice_frames_decoded(), got);
}

/// A Type-C control channel: SITE_INFO names the control channel by number, then VCALL_ASSGN (and its duplicate) grant a group call
/// on channel 0x2A5. The grant is one decode (its repeats within 3 s are not shown) with the fields the trunking follower reads.
#[test]
fn control_channel_grants() {
    use signal::{Kind, Tx};
    let mut site = Tx::new(Kind::Site, 4800);
    (site.ran, site.location, site.channel, site.dur_s) = (5, 0x0A4C2B, 0x101, 0.3);
    let mut g = Tx::new(Kind::Grant, 4800);
    (g.src, g.dst, g.call_type, g.ran, g.channel, g.dur_s) = (1001, 200, 1, 5, 0x2A5, 1.0);
    let mut u = Tx::new(Kind::Grant, 4800);
    (u.src, u.dst, u.call_type, u.ran, u.channel, u.dur_s) = (1001, 1002, 4, 5, 0x2A6, 0.2);
    let mut sig = NxdnGen::new(ID, vec![site, g, u], 25.0, 0.0, 0.0);
    let mut r = rx::NxdnRx::new();
    let d = run(&mut sig, &mut r, 2.5, 4096);
    let s: Vec<&str> = d.iter().map(|d| d.summary.as_str()).collect();
    assert!(
        d.iter()
            .any(|d| f(d, "type") == "site" && f(d, "control_channel") == "257"),
        "{s:#?}"
    );
    let grants: Vec<&Decode> = d
        .iter()
        .filter(|d| f(d, "type") == "grant" && f(d, "dst") == "200")
        .collect();
    assert_eq!(grants.len(), 1, "{s:#?}");
    let g = grants[0];
    assert_eq!(
        (f(g, "src"), f(g, "channel"), f(g, "group"), f(g, "freq_hz")),
        ("1001", "677", "true", ""),
        "{s:#?}"
    );
    assert!(
        d.iter().any(|d| f(d, "type") == "grant"
            && f(d, "dst") == "1002"
            && f(d, "group") == "false"
            && f(d, "channel") == "678"),
        "{s:#?}"
    );
}

/// Direct frequency assignment: the site's channel access information gives base 400 MHz and step 3.125 kHz, so the grant's frequency
/// number is a frequency (`freq_hz`).
#[test]
fn dfa_grant_has_its_frequency() {
    use signal::{Kind, Tx};
    let ca = (1 << 23) | (3 << 21) | (3 << 18);
    let mut site = Tx::new(Kind::Site, 4800);
    (site.ran, site.location, site.ca_info, site.dur_s) = (5, 0x0A4C2B, ca, 0.3);
    let mut g = Tx::new(Kind::Grant, 4800);
    (g.src, g.dst, g.ran, g.channel, g.ca_info, g.dur_s) = (7, 300, 5, 16_000, ca, 0.5);
    let mut sig = NxdnGen::new(ID, vec![site, g], 25.0, 0.0, 0.0);
    let mut r = rx::NxdnRx::new();
    let d = run(&mut sig, &mut r, 1.5, 4096);
    let s: Vec<&str> = d.iter().map(|d| d.summary.as_str()).collect();
    assert!(
        d.iter()
            .any(|d| f(d, "type") == "site" && f(d, "dfa") == "yes"),
        "{s:#?}"
    );
    assert!(
        d.iter().any(|d| f(d, "type") == "grant"
            && f(d, "channel") == "16000"
            && f(d, "freq_hz") == "450000000"),
        "{s:#?}"
    );
}

/// A busy Type-C control channel answers call requests with VCALL_RESP (the number of VCALL on the CAC) beside its grants. That
/// answer is no call: before, each one opened a call with no voice that the next one ended, a 0 s call in the Calls tab.
#[test]
fn control_channel_answers_are_no_calls() {
    use signal::{Kind, Tx};
    let mut a = Tx::new(Kind::CallResponse, 4800);
    (a.src, a.dst, a.ran, a.dur_s) = (1001, 200, 5, 0.4);
    let mut b = Tx::new(Kind::CallResponse, 4800);
    (b.src, b.dst, b.ran, b.dur_s) = (1003, 201, 5, 0.4);
    let mut g = Tx::new(Kind::Grant, 4800);
    (g.src, g.dst, g.ran, g.channel, g.dur_s) = (1001, 200, 5, 0x2A5, 0.4);
    let mut sig = NxdnGen::new(ID, vec![a, g, b], 25.0, 0.0, 0.0);
    let mut r = rx::NxdnRx::new();
    let d = run(&mut sig, &mut r, 3.0, 4096);
    let s: Vec<&str> = d.iter().map(|d| d.summary.as_str()).collect();
    assert!(d.iter().any(|d| f(d, "type") == "grant"), "{s:#?}");
    assert!(!d.iter().any(|d| f(d, "type") == "call"), "{s:#?}");
    assert!(!r.status().text.contains("call"), "{}", r.status().text);
}

/// A Type-D (Icom IDAS) repeater sends its SCCH where the others send the SACCH. Before, no frame of its voice passed a check, so
/// the receiver lost the call three frames after its VCALL: a call of 0 s with no sound. Now the voice goes to the codec, the
/// SCCH's busy repeater message names a late-entry call's talkgroup and its repeater 31 ends the call.
#[test]
fn idas_voice_plays() {
    use signal::{Kind, Tx};
    let n = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let _g = crate::common::test_codec::install("ambe2", 12, n.clone());
    let mut t = Tx::new(Kind::IdasVoice, 2400);
    (t.src, t.dst, t.call_type, t.channel, t.dur_s) = (305, 77, 1, 3, 2.0);
    let mut sig = NxdnGen::new(ID, vec![t], 20.0, 0.0, 0.0);
    let mut r = rx::NxdnRx::new();
    let d = run(&mut sig, &mut r, 3.0, 4096);
    let s: Vec<&str> = d.iter().map(|d| d.summary.as_str()).collect();
    let end = d
        .iter()
        .find(|d| f(d, "type") == "call" && !f(d, "duration_s").is_empty())
        .unwrap_or_else(|| panic!("{s:#?}"));
    assert_eq!(
        (f(end, "src"), f(end, "dst"), f(end, "released")),
        ("305", "77", "true"),
        "{s:#?}"
    );
    assert!(
        f(end, "duration_s").parse::<f64>().unwrap_or(0.0) > 1.5,
        "{s:#?}"
    );
    assert!(
        f(end, "voice_frames").parse::<u32>().unwrap_or(0) >= 90,
        "{s:#?}"
    );
    assert!(
        d.iter()
            .any(|d| f(d, "type") == "call" && f(d, "voice") == "on" && f(d, "src") == "305"),
        "{s:#?}"
    );
    assert!(n.load(std::sync::atomic::Ordering::Relaxed) >= 90);
}

/// Joining an IDAS call late (no VCALL heard): the busy repeater message gives the talkgroup, and the call is told at once.
#[test]
fn idas_late_entry_gets_its_talkgroup() {
    use signal::{Kind, Tx};
    let mut t = Tx::new(Kind::IdasVoice, 2400);
    (t.src, t.dst, t.call_type, t.channel, t.dur_s) = (-1, 77, 1, 3, 2.0);
    let mut sig = NxdnGen::new(ID, vec![t], 20.0, 0.0, 0.0);
    let mut r = rx::NxdnRx::new();
    let d = run(&mut sig, &mut r, 3.0, 4096);
    let s: Vec<&str> = d.iter().map(|d| d.summary.as_str()).collect();
    assert!(
        d.iter().any(|d| f(d, "type") == "call"
            && f(d, "voice") == "on"
            && f(d, "dst") == "77"
            && f(d, "src") == "-1"),
        "{s:#?}"
    );
}
