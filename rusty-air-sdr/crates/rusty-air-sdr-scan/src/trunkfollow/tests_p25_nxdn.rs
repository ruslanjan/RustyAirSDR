// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of following P25 and NXDN calls: an encrypted P25 call stays unfollowed through its grant updates, the phase 2
//! voice channel's own grant does not cut the followed call, and the channels of an NXDN network are learnt from its
//! site information and from the calls heard.

use super::*;
use rusty_air_sdr_core::{Decode, ModeId};
use rusty_air_sdr_engine::{Command, Snapshot};

const CENTRE: f64 = 451.0e6;
const CC: f64 = 451.0125e6;

fn snap(second_active: bool) -> Snapshot {
    let mut s = Snapshot {
        running: true,
        center: CENTRE,
        sample_rate: 2.4e6,
        ..Default::default()
    };
    s.second.active = second_active;
    s
}

fn follower() -> Follower {
    let mut f = Follower::new(PoolConfig::default());
    f.set_control_channel(CC);
    f.step(&snap(false), &[], 0.0);
    f
}

/// A P25 group grant (0x00, with service options) or its update (0x02, without), as the P25 receiver writes them.
fn p25(tg: i64, encrypted: Option<bool>) -> Decode {
    let d = Decode::new(ModeId("p25"), "GRP_V_CH_GRANT")
        .field("type", "grant")
        .field("group", true)
        .field("tg", tg)
        .field("channel_id", "1-18")
        .field("freq_hz", "451112500");
    match encrypted {
        Some(e) => d
            .field("emergency", "no")
            .field("encrypted", if e { "yes" } else { "no" }),
        None => d,
    }
}

#[test]
fn encrypted_p25_call_is_not_followed_on_its_updates() {
    let mut f = follower();
    assert!(
        f.step(&snap(false), &[p25(404, Some(true))], 1.0)
            .is_empty()
    );
    for t in [2.0, 3.0, 4.0, 5.5] {
        assert!(
            f.step(&snap(false), &[p25(404, None)], t).is_empty(),
            "update at {t} s followed the call"
        );
    }
    // a clear call is still followed
    let cmds = f.step(&snap(false), &[p25(405, Some(false))], 6.0);
    assert!(
        matches!(cmds.as_slice(), [Command::SetSecondMode(Some(_))]),
        "{cmds:?}"
    );
}

#[test]
fn phase_2_channel_grant_does_not_cut_the_followed_call() {
    let mut f = follower();
    let g = p25(77, Some(false))
        .field("tdma", "yes")
        .field("slot", "1")
        .field("wacn", "BEE00")
        .field("system", "3D1");
    let cmds = f.step(&snap(false), &[g], 1.0);
    assert!(
        matches!(cmds.as_slice(), [Command::SetSecondMode(Some(m)), Command::SetSecondParams(k)]
            if m.mode.0 == "p25_phase_2" && k.contains(&("timeslot".to_string(), "2".to_string()))),
        "{cmds:?}"
    );
    // the phase 2 receiver on the voice channel decodes a MAC grant of the same talkgroup (no slot)
    let mac = Decode::new(ModeId("p25_phase_2"), "P25 Phase 2 GRP_V_CH_GRANT")
        .field("type", "grant")
        .field("tg", 77)
        .field("channel", "1-18")
        .field("freq_hz", "451112500");
    let cmds = f.step(&snap(true), &[mac], 1.5);
    assert!(cmds.is_empty(), "{cmds:?}");
    assert!(
        f.pool
            .now_talking()
            .iter()
            .any(|r| r.tg == 77 && r.followed)
    );
}

/// An NXDN grant (VCALL_ASSGN, channel number only), the start of a call and the site information as the NXDN
/// receiver writes them.
fn nxdn_grant(ch: i64, tg: i64, src: i64) -> Decode {
    Decode::new(ModeId("nxdn"), "NXDN VCALL_ASSGN")
        .field("type", "grant")
        .field("src", src)
        .field("dst", tg)
        .field("group", true)
        .field("channel", ch)
}

fn nxdn_call(tg: i64, src: i64, wide_hz: f64) -> Decode {
    Decode::new(ModeId("nxdn"), "NXDN96 call starts")
        .field("type", "call")
        .field("src", src)
        .field("dst", tg)
        .field("wide_freq_hz", format!("{wide_hz:.0}"))
}

#[test]
fn nxdn_uses_confirmed_control_carriers_not_idle_traffic_beacons() {
    let mut f = follower();
    let beacon = |cac| Decode::new(ModeId("nxdn"), "site")
        .field("type", "site").field("control_channel", 17)
        .field("control_carrier", cac).field("wide_freq_hz", 451_250_000);
    f.step(&snap(false), &[beacon(false)], 1.0);
    assert!(f.control_carrier(1.0, CC).is_none());
    assert!(f.learner.known().is_empty());
    f.step(&snap(false), &[beacon(true)], 2.0);
    assert_eq!(f.control_carrier(2.0, CC), Some(451.25e6));
    f.stop(3.0);
    assert!(f.control_carrier(3.0, CC).is_none());
    f.step(&snap(false), &[nxdn_grant(7, 200, 1001).field("wide_freq_hz", 451_500_000)], 5.0);
    assert_eq!(f.control_carrier(5.0, CC), Some(451.5e6));
    f.set_follow_mode(Some(ModeId("dmr")));
    f.step(&snap(false), &[beacon(true)], 6.0);
    assert!(f.control_carrier(6.0, CC).is_none());
    assert!(f.learner.known().is_empty());
}

#[test]
fn nxdn_channels_are_learnt_and_followed() {
    let mut f = follower();
    // the site names its one control channel: number 1 is the carrier the main receiver is on
    let site = Decode::new(ModeId("nxdn"), "NXDN site")
        .field("type", "site")
        .field("control_channel", 1);
    f.step(&snap(false), &[site], 0.5);
    assert_eq!(f.learner.freq(1), Some((CC, Learnt::Announced)));
    // a grant on channel 9 waits; the call's start heard by a whole-span receiver at 451.1125 MHz learns it
    assert!(
        f.step(&snap(false), &[nxdn_grant(9, 200, 1001)], 1.0)
            .is_empty()
    );
    f.step(&snap(false), &[nxdn_call(200, 1001, 451.1125e6)], 1.6);
    assert_eq!(f.learner.freq(9).map(|k| k.0), Some(451.1125e6));
    // two channels known: the line (12.5 kHz) gives channel 5 too, and its call is followed in NXDN
    let cmds = f.step(&snap(false), &[nxdn_grant(5, 300, 1002)], 20.0);
    match cmds.as_slice() {
        [Command::SetSecondMode(Some(s))] => assert_eq!((s.mode.0, s.freq), ("nxdn", 451.0625e6)),
        c => panic!("{c:?}"),
    }
}

#[test]
fn nxdn_call_end_and_two_control_channels_teach_nothing() {
    let mut f = follower();
    let site = Decode::new(ModeId("nxdn"), "NXDN site")
        .field("type", "site")
        .field("control_channel", 1)
        .field("control_channel2", 2);
    f.step(&snap(false), &[site], 0.5);
    f.step(&snap(false), &[nxdn_grant(9, 200, 1001)], 1.0);
    // the decode at the end of a call (it has its length) comes too late to be matched with a grant
    f.step(
        &snap(false),
        &[nxdn_call(200, 1001, 451.1125e6).field("duration_s", "4.0")],
        1.5,
    );
    assert!(f.learner.known().is_empty());
}
