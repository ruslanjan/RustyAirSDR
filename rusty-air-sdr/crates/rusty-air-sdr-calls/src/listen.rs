// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What the receiver plays: the call it says it plays (`audio`), and the user's Listen / Hold picks, which become the
//! receiver's `timeslot` and `talkgroup` settings (see the module above).

use super::{Call, CallHistory, LISTEN_LINGER, SLOT_KEYS, field, get, known};
use rusty_air_sdr_core::{Decode, ModeId};
use std::time::SystemTime;

/// What the user asked the receiver to play.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Listen {
    /// The receiver picks (the first call heard).
    #[default]
    Auto,
    /// One call, picked with Listen: its slot is held until the slot goes quiet (`quiet_since`).
    Call { mode: ModeId, slot: String, quiet_since: Option<SystemTime> },
    /// The user holds this slot of the current mode.
    Slot(String),
    /// The user holds this talkgroup of the current mode.
    Group(String),
}

/// A setting the tab asks the app to send to the receiver; `save` when it is the user's lasting choice (a Listen to
/// one call is not kept for the next start).
#[derive(Debug, Clone, PartialEq)]
pub struct SetParam {
    pub key: String,
    pub value: String,
    pub save: bool,
}

/// The `timeslot` / `talkgroup` settings of the running receiver, when it has them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ListenCaps {
    pub mode: Option<ModeId>,
    pub slot: Option<String>,
    pub group: Option<String>,
}

impl ListenCaps {
    pub fn from_params(mode: Option<ModeId>, params: &[rusty_air_sdr_core::Param]) -> ListenCaps {
        let get = |k: &str| params.iter().find(|p| p.key == k).map(|p| p.value.clone());
        ListenCaps { mode, slot: get("timeslot"), group: get("talkgroup") }
    }

    /// True when the receiver lets the user pick what it plays.
    pub fn any(&self) -> bool {
        self.mode.is_some() && (self.slot.is_some() || self.group.is_some())
    }
}

impl CallHistory {
    /// A receiver said which call it plays (`audio` "start") or that it stopped (`audio` "end"): the call of the
    /// decode's call identifier, else the newest active call on its slot.
    pub(super) fn mark_playing(&mut self, d: &Decode, start: bool) {
        let call_id = get(d, "call_id").filter(|v| known(v));
        let slot = field(d, &SLOT_KEYS).map(|f| f.1);
        let session = self.session;
        let network = get(d, "network").filter(|v| known(v));
        let ours = |c: &Call| c.mode == d.mode && c.session == session && c.wide_freq_hz.is_none()
            && network.is_none_or(|n| !known(&c.network) || c.network == n);
        let found = call_id
            .and_then(|id| self.calls.iter().rposition(|c| ours(c) && c.call_id == id))
            .or_else(|| slot.and_then(|s| self.calls.iter().rposition(|c| ours(c) && (c.active || !start) && c.slot == s)));
        if start {
            for c in self.calls.iter_mut().filter(|c| c.mode == d.mode) {
                c.playing = false;
            }
        }
        if let Some(i) = found {
            self.calls[i].playing = start;
        }
    }

    /// The call that is played now, if the receiver said so.
    pub fn playing(&self) -> Option<&Call> {
        self.calls.iter().rev().find(|c| c.playing && c.active)
    }

    /// The settings to send to the receiver for the user's picks since the last call.
    pub fn take_params(&mut self) -> Vec<SetParam> {
        std::mem::take(&mut self.pending)
    }

    fn send(&mut self, key: &str, value: &str, save: bool) {
        self.pending.push(SetParam { key: key.to_owned(), value: value.to_owned(), save });
    }

    /// Play this call now: hold its slot until the slot goes quiet, then let the receiver pick again.
    pub fn listen_to(&mut self, id: u64, caps: &ListenCaps) {
        let Some(c) = self.find(id).filter(|c| c.wide_freq_hz.is_none()) else { return };
        let (mode, slot) = (c.mode, c.slot.clone());
        if caps.mode != Some(mode) || caps.slot.is_none() || slot.parse::<u32>().is_err() {
            return;
        }
        if caps.group.as_deref().is_some_and(|g| g != "0") {
            self.send("talkgroup", "0", true);
        }
        self.send("timeslot", &slot, false);
        self.listen = Listen::Call { mode, slot, quiet_since: None };
    }

    /// Hold the slot of this call until the user picks Automatic.
    pub fn hold_slot(&mut self, id: u64, caps: &ListenCaps) {
        let Some(slot) = self.find(id).filter(|c| caps.mode == Some(c.mode) && c.wide_freq_hz.is_none()).map(|c| c.slot.clone()) else { return };
        if caps.slot.is_none() || slot.parse::<u32>().is_err() {
            return;
        }
        if caps.group.as_deref().is_some_and(|g| g != "0") {
            self.send("talkgroup", "0", true);
        }
        self.send("timeslot", &slot, true);
        self.listen = Listen::Slot(slot);
    }

    /// Hold the talkgroup of this call (on whatever slot it comes) until the user picks Automatic.
    pub fn hold_group(&mut self, id: u64, caps: &ListenCaps) {
        let Some(tg) = self.find(id).filter(|c| caps.mode == Some(c.mode) && c.group).map(|c| c.to.clone()) else { return };
        if caps.group.is_none() || tg.parse::<u32>().is_err() {
            return;
        }
        if caps.slot.as_deref().is_some_and(|s| s != "0") || matches!(self.listen, Listen::Call { .. } | Listen::Slot(_)) {
            self.send("timeslot", "0", true);
        }
        self.send("talkgroup", &tg, true);
        self.listen = Listen::Group(tg);
    }

    /// Let the receiver pick again (the first call it hears).
    pub fn listen_auto(&mut self, caps: &ListenCaps) {
        if caps.slot.is_some() {
            self.send("timeslot", "0", true);
        }
        if caps.group.is_some() {
            self.send("talkgroup", "0", true);
        }
        self.listen = Listen::Auto;
    }

    /// What is held now, as the receiver's settings say (a hold kept from an earlier run shows too).
    pub fn held(&self, caps: &ListenCaps) -> Listen {
        if !caps.any() {
            return Listen::Auto;
        }
        let set = |v: &Option<String>| v.as_deref().filter(|v| *v != "0").map(str::to_owned);
        match (&self.listen, set(&caps.group), set(&caps.slot)) {
            (_, Some(g), _) => Listen::Group(g),
            (Listen::Call { mode, slot, quiet_since }, None, Some(s)) if *slot == s && caps.mode == Some(*mode) => {
                Listen::Call { mode: *mode, slot: s, quiet_since: *quiet_since }
            }
            (_, None, Some(s)) => Listen::Slot(s),
            _ => Listen::Auto,
        }
    }

    /// A call picked with Listen ends when nothing was heard on its slot for [`LISTEN_LINGER`]: the receiver is
    /// automatic again. Another mode ends it at once.
    pub(super) fn tick_listen(&mut self, now: SystemTime) {
        let Listen::Call { mode, slot, quiet_since } = &self.listen else { return };
        let (mode, slot, quiet_since) = (*mode, slot.clone(), *quiet_since);
        if self.tuned.and_then(|t| t.0) != Some(mode) {
            self.listen = Listen::Auto;
            return;
        }
        let busy = self.calls.iter().any(|c| c.mode == mode && c.session == self.session && c.wide_freq_hz.is_none() && c.active && c.slot == slot);
        if busy {
            self.listen = Listen::Call { mode, slot, quiet_since: None };
            return;
        }
        let since = quiet_since.unwrap_or(now);
        if now.duration_since(since).is_ok_and(|d| d >= LISTEN_LINGER) {
            self.send("timeslot", "0", false);
            self.listen = Listen::Auto;
        } else {
            self.listen = Listen::Call { mode, slot, quiet_since: Some(since) };
        }
    }
}
