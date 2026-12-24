// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of how a followed call ends: TETRA (a carrier that is always on the air), a radio that stops during a call,
//! a grant right after the way back, and two control channels in one capture.

use super::*;
use crate::trunkpool::PoolConfig;
use rusty_air_sdr_core::{Decode, ModeId};
use rusty_air_sdr_engine::{Command, Snapshot};

const CC: f64 = 392.775e6;

fn snap(centre: f64, second: bool) -> Snapshot {
    let mut s = Snapshot {
        running: true,
        center: centre,
        sample_rate: 2.4e6,
        ..Default::default()
    };
    s.second.active = second;
    s.second.status.locked = second;
    s
}

fn follower() -> Follower {
    let mut f = Follower::new(PoolConfig {
        leave_control: true,
        ..PoolConfig::default()
    });
    f.set_can_retune(true);
    f.set_control_channel(CC);
    f.step(&snap(CC, false), &[], 0.0);
    f
}

fn tetra(call: i64, hz: f64) -> Decode {
    Decode::new(ModeId("tetra"), "TETRA call: set-up")
        .field("type", "grant")
        .field("call_id", call)
        .field("carrier", 3712)
        .field("channel_slot", 3)
        .field("encrypted", "no")
        .field("freq_hz", hz)
}

fn voice(on: bool) -> Decode {
    Decode::new(ModeId("tetra"), "voice")
        .field("timeslot", 3)
        .field("audio", if on { "start" } else { "end" })
        .field("second_freq_hz", "393000000")
}

fn closes(c: &[Command]) -> bool {
    matches!(c, [Command::SetSecondMode(None)])
}

#[test]
fn a_tetra_call_ends_with_its_voice_though_the_carrier_stays() {
    let mut f = follower();
    let on = snap(CC, true);
    let cmds = f.step(&snap(CC, false), &[tetra(77, 393.0e6)], 1.0);
    assert!(
        matches!(
            cmds.first(),
            Some(Command::SetSecondMode(Some(s))) if s.freq == 393.0e6
        ),
        "{cmds:?}"
    );
    f.step(&on, &[], 1.5);
    f.step(&on, &[voice(true)], 4.0);
    for k in 5..40 {
        assert!(f.step(&on, &[], f64::from(k)).is_empty(), "at {k} s");
    }
    // a pause, then the next talker: the call stays
    f.step(&on, &[voice(false)], 40.0);
    for k in 41..47 {
        assert!(f.step(&on, &[], f64::from(k)).is_empty(), "the pause at {k} s");
    }
    f.step(&on, &[voice(true)], 47.0);
    for k in 48..60 {
        assert!(f.step(&on, &[], f64::from(k)).is_empty(), "the second talker at {k} s");
    }
    // nobody talks any more
    f.step(&on, &[voice(false)], 60.0);
    let mut c = Vec::new();
    for k in 61..73 {
        c.extend(f.step(&on, &[], f64::from(k)));
    }
    assert!(closes(&c), "{c:?}");
    // the next call is followed
    assert!(!f.step(&snap(CC, false), &[tetra(78, 393.0e6)], 75.0).is_empty());
    // no voice comes at all: it does not stay
    f.step(&on, &[], 75.5);
    let mut c = Vec::new();
    for k in 0..12 {
        c.extend(f.step(&on, &[], 76.0 + f64::from(k)));
    }
    assert!(closes(&c), "{c:?}");
}

#[test]
fn a_tetra_release_ends_the_call_and_the_own_carrier_is_left_to_the_main_receiver() {
    let mut f = follower();
    let on = snap(CC, true);
    f.step(&snap(CC, false), &[tetra(77, 393.0e6)], 1.0);
    f.step(&on, &[voice(true)], 2.0);
    let rel = Decode::new(ModeId("tetra"), "release")
        .field("call_id", 77)
        .field("released", "yes");
    assert!(closes(&f.step(&on, &[rel], 5.0)));
    let own = tetra(79, CC).field("this_carrier", "yes");
    assert!(f.step(&snap(CC, false), &[own], 10.0).is_empty());
    assert_eq!((f.grants_seen, f.own_carrier), (2, 1));
}

#[test]
fn a_radio_stop_during_a_call_does_not_leave_the_follower_dead() {
    // inside the capture, and by a retune
    for hz in [393.0e6, 410.0e6] {
        let mut f = follower();
        let first = f.step(&snap(CC, false), &[tetra(77, hz)], 1.0);
        assert!(!first.is_empty());
        let mut stopped = snap(CC, false);
        stopped.running = false;
        let c = f.step(&stopped, &[], 2.0);
        assert!(
            matches!(c.first(), Some(Command::SetSecondMode(None))),
            "{c:?}"
        );
        assert!(f.away().is_none());
        f.step(&snap(CC, false), &[], 3.0);
        let again = f.step(&snap(CC, false), &[tetra(78, hz)], 4.0);
        assert!(!again.is_empty(), "{hz}: {}", f.pool.status_line(4.0));
    }
}

#[test]
fn a_grant_before_the_capture_is_back_does_not_move_home() {
    let mut f = follower();
    f.step(&snap(CC, false), &[tetra(77, 410.0e6)], 1.0);
    let at_call = snap(410.0e6, true);
    f.step(&at_call, &[voice(true)], 2.0);
    let rel = Decode::new(ModeId("tetra"), "release")
        .field("call_id", 77)
        .field("released", "yes");
    let back = f.step(&at_call, &[rel], 3.0);
    assert!(matches!(back.last(), Some(Command::SetCenter(c)) if *c == CC));
    // the snapshot still shows the call
    f.step(&at_call, &[tetra(80, 420.0e6)], 3.02);
    assert!(f.away().is_none());
    f.step(&snap(CC, false), &[], 3.1);
    f.step(&snap(CC, false), &[tetra(81, 420.0e6)], 8.0);
    assert_eq!(f.away().map(|a| a.home_hz), Some(CC));
}

#[test]
fn the_control_channel_in_use_keeps_its_place() {
    let mut f = follower();
    let aloha = |hz: Option<f64>| {
        let d = Decode::new(ModeId("dmr"), "aloha")
            .field("fid", 0)
            .field("opcode", "0x19");
        match hz {
            Some(h) => d.field("wide_freq_hz", h),
            None => d,
        }
    };
    let s = snap(CC, false);
    f.step(&s, &[aloha(None)], 1.0);
    f.step(&s, &[aloha(Some(393.3e6))], 3.5);
    assert_eq!(f.control_carrier(3.5, CC), Some(CC));
    f.step(&s, &[aloha(Some(393.3e6))], 12.0);
    assert_eq!(f.control_carrier(12.0, CC), Some(393.3e6));
    // a second whole-span one does not take over either
    f.step(&s, &[aloha(Some(392.1e6))], 14.0);
    assert_eq!(f.control_carrier(14.0, CC), Some(393.3e6));
}
