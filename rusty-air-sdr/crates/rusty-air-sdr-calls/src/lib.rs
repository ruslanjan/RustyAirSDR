// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Call history for digital voice modes. The
//! decodes of a mode that name who talks to whom are folded into calls, with
//! start, length, event count and state, and a details pane with Keep, note
//! and tags.
//!
//! A decode belongs to a call when it has a source or a destination field
//! (the keys the voice modes use: `source`, `destination`, `talkgroup` ...)
//! or the call identifier of the network (`call_id`: TETRA shows no
//! addresses). The decode with `duration_s`, or with `released`, ends the
//! call. A call with no event for [`IDLE`] is ended by the list itself, unless
//! the receiver said that it hears the call's voice (`voice` "on", or `audio`
//! "start"): such a receiver (DMR, TETRA) tells a call only at its start and
//! its end, so the call stays on the air until its end comes (at most
//! [`VOICE_MAX`] without an event).
//!
//! A decode of `kind` "control" or "data" names two ends but is no call (a DMR aloha, acknowledgement or text
//! message). A decode of `type` "grant" is the set-up of a call on the `channel` it names, which a trunked network
//! may put on another frequency: the call is listed with its channel, and as "other channel" until its voice is heard.
//!
//! What is played (as the C++ app's "Listen to"): a voice mode that plays one call at a time takes the first one it
//! hears. When its receiver has the settings `timeslot` (0: automatic) and `talkgroup` (0: any), the tab lets the user
//! pick: Listen to one call now (its slot is held until nothing is heard on it for [`LISTEN_LINGER`], then the receiver
//! is automatic again), Hold a slot, or Hold a talkgroup (until Automatic). A decode with `audio` "start" says which
//! call the receiver plays: it is marked in the list.

pub mod desk;
pub mod routes;
mod ingest;
mod listen;
mod take;
mod tetra;
mod view;
pub mod activity;

use take::goes_on;

#[cfg(test)]
mod lookup_tests;

pub use listen::{Listen, ListenCaps, SetParam};
use rusty_air_sdr_core::{Decode, ModeId};
use rusty_air_sdr_modes::registry;
use std::collections::VecDeque;
use std::time::{Duration, SystemTime};

/// Most calls kept; the oldest call without Keep goes first.
pub const MAX_CALLS: usize = 2000;
/// A call with no event for this long has ended.
pub const IDLE: Duration = Duration::from_secs(5);
/// A call whose voice the receiver said it hears, and whose end it will tell, ends after this long without an event
/// only when that end never came (a lost decode).
pub const VOICE_MAX: Duration = Duration::from_secs(5 * 60);

/// A call that has a call identifier and went silent goes on when an event of it comes within this time.
pub const REJOIN: Duration = Duration::from_secs(60);
/// The same for a call without one: later, the same two ends are another call.
pub const REJOIN_NO_ID: Duration = Duration::from_secs(10);
/// The receiver says the end of the voice this long after the release of the call, at most (it waits for the last bursts).
pub const RELEASE_TAIL: Duration = Duration::from_secs(4);
/// A call picked with Listen keeps its slot held this long after the last event on that slot.
pub const LISTEN_LINGER: Duration = Duration::from_secs(10);
/// Fallback distance in Hz for calls without a known voice mode.
const RETUNE_HZ: f64 = 1000.0;

// the names the voice modes give the two ends (EDACS `lid` / `gid`, D-STAR `my` / `ur`, MPT 1327 `caller` / `called` ...)
const FROM_KEYS: [&str; 8] = ["source", "src", "from", "unit", "talker", "caller", "lid", "my"];
const TO_KEYS: [&str; 10] = ["destination", "talkgroup", "tg", "dst", "dest", "to", "called", "gid", "ur", "group"];
/// The destination keys that name a talkgroup.
const GROUP_KEYS: [&str; 4] = ["talkgroup", "tg", "gid", "group"];
/// The slot of the call: a grant says the slot of the channel it gives (`channel_slot`) beside the slot it came on.
const SLOT_KEYS: [&str; 3] = ["channel_slot", "slot", "timeslot"];
/// The channel a grant gives: P25 phase 1 says `channel_id`, TETRA `carrier`, EDACS and LTR `lcn`.
const CHANNEL_KEYS: [&str; 4] = ["channel", "channel_id", "carrier", "lcn"];
/// The kinds of decode that name two ends and are no call.
const NOT_CALL_KINDS: [&str; 2] = ["control", "data"];

/// How a call ended. A call that only went silent (the list ended it after [`IDLE`]) is still `Open`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum End {
    #[default]
    Open,
    /// The network released it, at this time; the end of its voice may still come.
    Released(SystemTime),
    /// The receiver gave its end and its length.
    Done,
}

/// One call.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub id: u64,
    pub mode: ModeId,
    /// The mode the receiver was in when the call came.
    pub heard_in: ModeId,
    pub start: SystemTime,
    pub last: SystemTime,
    /// The length the receiver gave at the end of the call, seconds.
    pub duration_s: Option<f64>,
    /// How long the call is on the air here until now, and the sound of it that the recorder got, seconds
    /// ([`CallHistory::tick`]).
    pub live_s: f64,
    pub sound_s: f64,
    pub from: String,
    pub to: String,
    /// True when the destination is a talkgroup.
    pub group: bool,
    /// The time slot or channel, when the mode has one.
    pub slot: String,
    /// The call identifier of the network, when the mode has one (TETRA).
    pub call_id: String,
    /// The network of the call, when the mode says it (TETRA: MCC-MNC).
    pub network: String,
    /// The run of the receiver the call was heard in: see [`CallHistory::scope`].
    pub session: u64,
    pub end: End,
    /// True when a set-up event of the call came. TETRA can repeat it on several carriers.
    pub setup: bool,
    /// The receiver said it hears the voice of the call (`voice` "on") and will tell its end: no event in between
    /// is no end (see [`Call::idle_after`]).
    pub voice: bool,
    /// Keep evidence of voice even after release clears the current voice flag.
    pub voice_seen: bool,
    /// The channel a grant gave the call (the network's channel number), when one came.
    pub channel: String,
    /// The frequency of that channel, when the grant said it (Hz).
    pub channel_hz: Option<f64>,
    /// Frequency of the selected wide receiver. None for the main receiver.
    pub wide_freq_hz: Option<f64>,
    /// One transmission on one whole-span TETRA slot. Keep it past the end event for replay.
    pub wide_stream: Option<String>,
    /// True when an event other than a grant came: the voice of the call is heard here.
    pub heard: bool,
    pub events: u32,
    pub active: bool,
    /// The receiver plays this call now (its last `audio` decode said so).
    pub playing: bool,
    pub encrypted: bool,
    pub emergency: bool,
    pub errors_pct: Option<f64>,
    /// The fields of the latest event (algorithm, NAC, colour code ...).
    pub details: Vec<(String, String)>,
    pub keep: bool,
    pub note: String,
    pub tags: String,
}

pub fn known(v: &str) -> bool {
    !matches!(v.trim(), "" | "?" | "-1" | "-")
}

fn flag(v: &str) -> Option<bool> {
    match v.trim() {
        "yes" | "true" => Some(true),
        "no" | "false" => Some(false),
        _ => None,
    }
}

/// The first of the keys the decode has. Some modes use `group` for the flag "a group call", not for the group: that is no address.
fn field<'a>(d: &'a Decode, keys: &[&str]) -> Option<(&'a str, &'a str)> {
    keys.iter().find_map(|k| d.fields.iter().find(|f| f.0 == *k && !(*k == "group" && flag(&f.1).is_some())).map(|f| (f.0.as_str(), f.1.as_str())))
}

fn get<'a>(d: &'a Decode, key: &str) -> Option<&'a str> {
    d.fields.iter().find(|f| f.0 == key).map(|f| f.1.as_str())
}

impl Call {
    /// Only wide receivers that supplied a distinct audio stream can offer replay.
    pub fn has_audio_route(&self) -> bool {
        self.wide_freq_hz.is_none() || self.wide_stream.is_some()
    }

    /// "P25 TG 141" or "DMR 2145 -> 4601".
    pub fn name(&self) -> String {
        let mode = registry::name(self.mode);
        let from = if known(&self.from) { self.from.as_str() } else { "?" };
        match (self.group, known(&self.to)) {
            (true, true) => format!("{mode} TG {}", self.to),
            (false, true) => format!("{mode} {from} -> {}", self.to),
            (_, false) if known(&self.from) => format!("{mode} from {from}"),
            _ if known(&self.call_id) => format!("{mode} call {}", self.call_id),
            _ => format!("{mode} voice"),
        }
    }

    /// How long the call stays on the air without an event: [`IDLE`], or [`VOICE_MAX`] while the receiver hears
    /// its voice and will tell its end.
    pub fn idle_after(&self) -> Duration {
        if self.voice { VOICE_MAX } else { IDLE }
    }

    /// True when only grants of the call came: its voice is on a channel the receiver does not hear.
    pub fn elsewhere(&self) -> bool {
        !self.heard && !self.channel.is_empty()
    }

    pub fn state(&self) -> &'static str {
        match (self.encrypted, self.emergency, self.active) {
            (true, _, _) => "encrypted",
            (false, true, _) => "emergency",
            _ if self.elsewhere() => "other channel",
            (false, false, true) => "active",
            _ => "ended",
        }
    }

    /// The text the search box looks in (lower case).
    fn search_text(&self) -> String {
        format!("{} {} {} {} {} {} {}", self.name(), self.from, self.state(), self.note, self.tags, self.slot, self.call_id).to_lowercase()
    }
}

/// The order of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    ActiveNewest,
    Newest,
    Longest,
}

/// Per-receiver history, query and listen state. No display or audio device is needed.
#[derive(Default)]
pub struct CallHistory {
    calls: VecDeque<Call>,
    view: Option<view::Selection>,
    text_matches: view::TextMatches,
    next_id: u64,
    /// Counts the runs of the receiver; the mode and the frequency of this one.
    session: u64,
    /// Earliest tuning session in the current uninterrupted run of this mode.
    run_start: u64,
    tuned: Option<(Option<ModeId>, f64)>,
    pub search: String,
    pub only_active: bool,
    pub only_kept: bool,
    pub sort: Sort,
    /// The mode whose calls are shown (None: every call).
    pub mode: Option<ModeId>,
    /// The user's switch "All modes": also the calls of the modes before.
    pub all_modes: bool,
    /// Shared with the call recorder: the Record / Save buttons of the rows (None: no buttons).
    pub desk: Option<desk::CallDesk>,
    /// What the user picked to listen to, and the settings to send for it.
    pub listen: Listen,
    pending: Vec<SetParam>,
}

impl CallHistory {
    /// A list whose calls the call recorder of `desk` can save.
    pub fn with_desk(desk: desk::CallDesk) -> CallHistory {
        CallHistory { desk: Some(desk), ..Default::default() }
    }

    pub fn is_empty(&self) -> bool { self.calls.is_empty() }

    pub fn len(&self) -> usize {
        self.calls.len()
    }

    pub fn calls(&self) -> impl Iterator<Item = &Call> {
        self.calls.iter()
    }

    /// The call that is on the air now and encrypted, if one is.
    pub fn active_encrypted(&self) -> Option<&Call> {
        self.calls.iter().rev().find(|c| c.active && c.encrypted)
    }

    pub fn clear_matching(&mut self, tetra_only: bool) {
        let (mode, all) = (self.mode, self.all_modes);
        self.view = None;
        self.text_matches = Default::default();
        self.calls.retain(|c| c.keep || (tetra_only && c.mode != ModeId("tetra")) || !(all || mode.is_none_or(|m| c.heard_in == m)));
    }

    /// Take the decodes of a frame.
    pub fn push(&mut self, decodes: &[Decode]) {
        for d in decodes {
            self.push_one(d);
            if let Some(a) = get(d, "audio") && get(d, "wide_freq_hz").is_none() {
                self.mark_playing(d, a == "start");
            }
        }
    }

    /// A stop, another mode or a retune ends local calls. Grants elsewhere can still be followed.
    pub fn scope(&mut self, running: bool, mode: Option<ModeId>, tuned_hz: f64) {
        let now = running.then_some((mode, tuned_hz));
        let same = match (self.tuned, now) {
            (Some(a), Some(b)) => a.0 == b.0 && (a.1 - b.1).abs() <= take::retune_hz(mode),
            _ => false, // also while stopped: a call that comes late is over too
        };
        if !same {
            let mode_kept = matches!((self.tuned, now), (Some(a), Some(b)) if a.0 == b.0);
            self.tuned = now;
            self.session += 1;
            if !mode_kept {
                self.run_start = self.session;
            }
            for c in self.calls.iter_mut() {
                // A retune of the main receiver does not retune the whole-span receivers.
                if mode_kept && c.active && c.session >= self.run_start && c.wide_freq_hz.is_some() {
                    c.session = self.session;
                    continue;
                }
                // Keep the old session until the next grant or the voice confirms the match.
                if c.active && (!mode_kept || !c.elsewhere()) {
                    self.view = None;
                    c.active = false;
                }
            }
        }
    }

    fn trim(&mut self) {
        while self.calls.len() > MAX_CALLS {
            match self.calls.iter().position(|c| !c.keep && !c.active) {
                Some(i) => {
                    self.text_matches.rows.remove(&self.calls[i].id);
                    self.calls.remove(i);
                }
                None => break,
            }
        }
    }

    /// Tells the call recorder the calls of now (each frame).
    pub fn publish(&self, now: SystemTime) {
        if let Some(d) = &self.desk {
            d.publish(self.calls(), now);
        }
    }

    // Ingestion appends increasing row IDs. Clearing and eviction leave gaps
    // but preserve their order, and sorting only changes the view.
    fn row_index(&self, id: u64) -> Option<usize> {
        self.calls.binary_search_by_key(&id, |c| c.id).ok()
    }

    pub fn find(&self, id: u64) -> Option<&Call> {
        self.calls.get(self.row_index(id)?)
    }

    /// The UI can edit Keep, Note and Tags. It cannot reorder IDs or change
    /// the receiver state used for recording and replay.
    pub fn annotations_mut(&mut self, id: u64) -> Option<(&mut bool, &mut String, &mut String)> {
        let c = self.find_mut(id)?;
        Some((&mut c.keep, &mut c.note, &mut c.tags))
    }

    fn find_mut(&mut self, id: u64) -> Option<&mut Call> {
        let i = self.row_index(id)?;
        self.view = None;
        self.text_matches.rows.remove(&id);
        self.calls.get_mut(i)
    }
}
