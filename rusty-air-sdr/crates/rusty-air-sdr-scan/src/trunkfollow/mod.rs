// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The trunking follower: it connects the [`crate::trunkpool`] controller
//! to the decodes and to the radios of the program (port of the follow part
//! of `app/trunkpool/trunkpool_ui.cpp`).
//!
//! - [`grant_from_decode`] reads a voice grant from a control channel
//!   decode (P25, DMR, NXDN, TETRA, MPT 1327, EDACS, LTR...).
//! - [`SliceRadio`] is the radio of this program as a pool radio: the
//!   control channel on the main receiver, and one voice call as the
//!   second mode on the same capture. With
//!   [`PoolConfig::leave_control`] a call outside the capture is followed
//!   by a retune to it and back.
//! - [`Follower`] holds the pool, feeds it and gives the engine commands.
//!
//! Receive only. Encrypted calls go into the log; they are never followed.

mod grant;
mod learn;
mod radio;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_end;
#[cfg(test)]
mod tests_learn;
#[cfg(test)]
mod tests_p25_nxdn;
#[cfg(test)]
mod tests_retune;

pub use grant::{grant_from_decode, grants_from_decode, is_trunk_mode, proto_of_mode, voice_mode};
pub use learn::{ChannelLearner, Learnt};
pub use radio::{Away, SliceRadio, SliceView};

use crate::trunkpool::{PoolConfig, Proto, TrunkPool};
use rusty_air_sdr_core::{Decode, ModeId};
use rusty_air_sdr_engine::{Command, FIELD_SECOND, Snapshot};
use std::sync::{Arc, Mutex};

/// The learnt channels belong to the control channel within this distance; farther away is another network, Hz.
const LEARNT_FOR_HZ: f64 = 2e6;

/// The pool with the radio of this program in it.
pub struct Follower {
    pub pool: TrunkPool,
    view: Arc<Mutex<SliceView>>,
    /// Grants read from the decodes since the start.
    pub grants_seen: u64,
    /// Those of them for a call on the main receiver's own carrier (TETRA): it plays there, not through the follower.
    pub own_carrier: u64,
    /// The channels of a DMR Tier III or NXDN network learnt while listening (learn.rs).
    pub learner: ChannelLearner,
    /// The last channel learnt, for the panel.
    pub last_learnt: Option<(i64, f64)>,
    /// Grants whose channel has no frequency yet, by channel: how many came.
    pub waiting: std::collections::BTreeMap<i64, u64>,
    /// Where a DMR Tier III or NXDN control channel was last heard, and when; `None` for the main
    /// receiver's own carrier.
    control_seen: Option<(Option<f64>, f64)>,
    /// Spectrum Follow calls is scoped to the selected mode. The standalone
    /// Trunking follower can also be used with no mode restriction.
    follow_mode: Option<ModeId>,
}

/// A DMR Tier III aloha or grant, or a confirmed NXDN control channel.
/// NXDN traffic channels also send site beacons. Only trust a site message
/// decoded on the CAC, or a grant (only emitted for CAC assignments).
pub fn is_control_decode(d: &Decode) -> bool {
    let f = |k: &str| {
        d.fields
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    };
    if d.mode.0 == "nxdn" {
        return f("type") == Some("grant") || (f("type") == Some("site") && f("control_carrier") == Some("true"));
    }
    d.mode.0 == "dmr"
        && f("fid") == Some("0")
        && (f("opcode") == Some("0x19") || f("type") == Some("grant"))
}

/// The control channel in use keeps its place against another one in the capture for this long, s.
const CONTROL_HOLD_S: f64 = 10.0;
/// Two carriers closer than this are the same one, Hz.
const SAME_CARRIER_HZ: f64 = 2000.0;

/// A control channel heard this long ago still counts, s.
const CONTROL_SEEN_S: f64 = 30.0;

impl Follower {
    pub fn new(cfg: PoolConfig) -> Self {
        let mut pool = TrunkPool::new(cfg);
        let view = Arc::new(Mutex::new(SliceView::default()));
        pool.add_device(Box::new(SliceRadio::new("This radio", view.clone())));
        Follower {
            pool,
            view,
            grants_seen: 0,
            own_carrier: 0,
            learner: ChannelLearner::default(),
            last_learnt: None,
            waiting: Default::default(),
            control_seen: None,
            follow_mode: None,
        }
    }

    /// Changing protocols invalidates both the control frequency and the
    /// mapping from DMR or NXDN channel numbers to frequencies.
    pub fn set_follow_mode(&mut self, mode: Option<ModeId>) {
        if self.follow_mode != mode {
            self.follow_mode = mode;
            self.control_seen = None;
            self.learner.clear();
            self.last_learnt = None;
            self.waiting.clear();
        }
    }

    /// The control channel the main receiver is tuned to (the host's tuned
    /// frequency). Kept while the radio is away on a call: the host then
    /// shows the call's frequency.
    pub fn set_control_channel(&mut self, hz: f64) {
        let mut v = self.view.lock().unwrap_or_else(|e| e.into_inner());
        if v.away.is_none() {
            // far away: another network, whose channel numbers mean other frequencies
            if v.control_hz > 0.0 && (v.control_hz - hz).abs() > LEARNT_FOR_HZ {
                self.learner.clear();
                self.last_learnt = None;
            }
            v.control_hz = hz;
            drop(v);
            self.pool.set_control_channel(hz);
        }
    }

    /// The carrier of the DMR Tier III or NXDN control channel heard lately: the main receiver's own (its tuned frequency
    /// `here_hz`) when it hears one, else the one a whole-span receiver hears. None when none was heard for 30 s.
    pub fn control_carrier(&self, now: f64, here_hz: f64) -> Option<f64> {
        let (hz, t) = self.control_seen?;
        (now - t <= CONTROL_SEEN_S).then_some(hz.unwrap_or(here_hz))
    }

    /// The source can retune (a radio; not a recording).
    pub fn set_can_retune(&mut self, on: bool) {
        self.view
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .can_retune = on;
    }

    /// The radio left the control channel for a call (where it is).
    pub fn away(&self) -> Option<Away> {
        self.view.lock().unwrap_or_else(|e| e.into_inner()).away
    }

    /// One frame: the radio state from the snapshot, the decodes to the pool,
    /// the time step. Returns the engine commands of the radio.
    pub fn step(&mut self, snap: &Snapshot, decodes: &[Decode], now: f64) -> Vec<Command> {
        radio::update_view(&self.view, snap, now);
        let second_active = snap.second.active;
        if self.pool.control_device().is_none() {
            // The radio just started: it takes the control channel before the
            // first grant (else the pool would take it for a voice radio).
            self.pool.tick(now);
        }
        for d in decodes {
            if !is_trunk_mode(d.mode.0) || self.follow_mode.is_some_and(|m| {
                (matches!(m.0, "nxdn" | "dmr") || matches!(d.mode.0, "nxdn" | "dmr")) && d.mode != m
            }) {
                continue;
            }
            self.pool.on_control_seen(now);
            // the main receiver's carrier: not while it is away on a call, nor while the second mode decodes
            // another carrier in the same mode (its decodes look the same)
            let here = {
                let v = self.view.lock().unwrap_or_else(|e| e.into_inner());
                (v.away.is_none() && !v.second_active && v.control_hz > 0.0).then_some(v.control_hz)
            };
            if let Some(l) = self.learner.note_decode(now, d, here) {
                self.last_learnt = Some(l);
                self.waiting.remove(&l.0);
            }
            if is_control_decode(d) {
                let wide = d
                    .fields
                    .iter()
                    .find(|(k, _)| k == "wide_freq_hz")
                    .and_then(|(_, v)| v.parse::<f64>().ok());
                // the main receiver's own control channel wins over one a whole-span receiver hears
                // (or over another one of them): an unchanged control block is told every 3 s only
                let other = wide.is_some()
                    && self.control_seen.is_some_and(|(h, t)| {
                        now - t <= CONTROL_HOLD_S
                            && match (h, wide) {
                                (Some(h), Some(w)) => (h - w).abs() > SAME_CARRIER_HZ,
                                _ => true,
                            }
                    });
                if other {
                    // the channel numbers and calls of another control channel are not ours
                    continue;
                }
                self.control_seen = Some((wide, now));
            }
            if d.mode.0 == "tetra" && !self.tetra_decode(d, now) {
                continue;
            }
            // a phase 2 voice channel's own MAC grant (the second receiver on the followed call) is not the control
            // channel's: it has no slot and would end the call as "moved"
            if d.mode.0 == "p25_phase_2" && second_active {
                continue;
            }
            for mut g in grants_from_decode(d, &self.pool.plan) {
                self.grants_seen += 1;
                // a channel the plan does not have: learnt from the network, or waiting for its voice to be heard
                if g.freq_hz <= 0.0 && learn::learns(g.proto) && g.channel >= 0 {
                    match self.learner.freq(g.channel) {
                        Some((hz, how)) => {
                            g.freq_hz = hz;
                            // an estimate can be wrong and a match by chance happens: keep listening
                            if how != Learnt::Announced {
                                self.learner.note_grant(now, &g);
                            }
                        }
                        None => {
                            self.learner.note_grant(now, &g);
                            *self.waiting.entry(g.channel).or_default() += 1;
                        }
                    }
                }
                self.pool.on_grant(&g, now);
            }
        }
        self.pool.tick(now);
        radio::take_commands(&self.view)
    }

    /// A TETRA decode: the voice and the release of the call that is followed. False when its grant is not for the
    /// follower: the main receiver plays a call on its own carrier already.
    fn tetra_decode(&mut self, d: &Decode, now: f64) -> bool {
        let f = |k: &str| {
            d.fields
                .iter()
                .find(|(n, _)| n == k)
                .map(|(_, v)| v.as_str())
        };
        let second = f(FIELD_SECOND).is_some();
        if f("released") == Some("yes")
            && let Some(id) = f("call_id").and_then(|v| v.parse().ok())
        {
            self.pool.call_released(Proto::Tetra, id, now);
        }
        if second && let Some(a) = f("audio") {
            radio::note_voice(&self.view, a == "start", now);
        }
        let own = f("this_carrier") == Some("yes") && f("wide_freq_hz").is_none();
        if own {
            self.grants_seen += 1;
            self.own_carrier += 1;
        }
        !own
    }

    /// Stop following: the call ends and the second mode goes off (and the
    /// capture goes back to the control channel). The call log stays.
    pub fn stop(&mut self, now: f64) -> Vec<Command> {
        self.control_seen = None;
        self.pool.end_all("follower off", now);
        self.pool.tick(now);
        radio::take_commands(&self.view)
    }
}
