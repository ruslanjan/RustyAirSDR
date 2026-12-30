// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The Calls tab of the digital voice modes (as the C++ "Calls" list): the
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
mod listen;
mod phone;
mod replay;
mod take;
mod tetra;
mod ui;
mod view;

use take::goes_on;

#[cfg(test)]
mod take_tests;
#[cfg(test)]
mod tests;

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
    /// ([`CallsPanel::tick`]).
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
    /// The run of the receiver the call was heard in: see [`CallsPanel::scope`].
    pub session: u64,
    pub end: End,
    /// True when a set-up event of the call came. TETRA can repeat it on several carriers.
    pub setup: bool,
    /// The receiver said it hears the voice of the call (`voice` "on") and will tell its end: no event in between
    /// is no end (see [`Call::idle_after`]).
    pub voice: bool,
    /// The channel a grant gave the call (the network's channel number), when one came.
    pub channel: String,
    /// The frequency of that channel, when the grant said it (Hz).
    pub channel_hz: Option<f64>,
    /// Receiver supplying the call's slot. Whole-span receivers report decodes only.
    /// None for the main receiver, whose slot can be played and recorded.
    pub wide_freq_hz: Option<f64>,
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

fn known(v: &str) -> bool {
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

/// The calls and the state of the tab.
#[derive(Default)]
pub struct CallsPanel {
    calls: VecDeque<Call>,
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
    pub selected: Option<u64>,
    /// On a phone: the details of the picked call are open; the search and the other tools are.
    pub phone_details: bool,
    pub phone_tools: bool,
    pub message: Option<(String, bool)>,
    /// Shared with the call recorder: the Record / Save buttons of the rows (None: no buttons).
    pub desk: Option<desk::CallDesk>,
    pub(crate) replay: replay::Replay,
    /// What the user picked to listen to, and the settings to send for it.
    pub listen: Listen,
    pending: Vec<SetParam>,
}

impl CallsPanel {
    /// A list whose calls the call recorder of `desk` can save.
    pub fn with_desk(desk: desk::CallDesk) -> CallsPanel {
        CallsPanel { desk: Some(desk), ..Default::default() }
    }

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

    pub fn clear(&mut self) {
        let (mode, all) = (self.mode, self.all_modes);
        self.calls.retain(|c| c.keep || !(all || mode.is_none_or(|m| c.heard_in == m)));
        self.selected = None;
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
                if !mode_kept || !c.elsewhere() {
                    c.active = false;
                }
            }
        }
    }

    fn push_one(&mut self, d: &Decode) {
        let from = field(d, &FROM_KEYS);
        let to = field(d, &TO_KEYS);
        let call_id = get(d, "call_id").filter(|v| known(v)).unwrap_or("");
        let yes = |k: &str| get(d, k).and_then(flag) == Some(true);
        let ended = get(d, "duration_s");
        let dur = ended.and_then(|s| s.parse::<f64>().ok()).filter(|v| v.is_finite() && *v >= 0.0);
        // the network released the call: an end without a length
        let released = ended.is_none() && yes("released");
        // the receiver hears the call's voice and will tell its end
        let voice_on = get(d, "voice") == Some("on") || get(d, "audio") == Some("start");
        // the end of a call whose IDs never came still belongs to the list
        if from.is_none() && to.is_none() && call_id.is_empty() && (ended.is_none() || get(d, "voice_frames").is_none()) {
            return;
        }
        if get(d, "kind").is_some_and(|k| NOT_CALL_KINDS.contains(&k)) {
            return;
        }
        let grant = get(d, "type") == Some("grant");
        // a data mode names two ends too (a VDL2 aircraft and its ground station): a message is no call
        // of a mode that is not in the table (a plugin) the end of a call and a talkgroup count too (docs/PLUGINS.md)
        let calls = rusty_air_sdr_modes::outputs::measured(d.mode).map_or_else(|| dur.is_some() || get(d, "talkgroup").is_some_and(known), |o| o.calls);
        if !(calls || voice_on || grant || get(d, "voice_frames").is_some()) {
            return;
        }
        let from_v = from.map_or("", |f| f.1);
        let to_v = to.map_or("", |f| f.1);
        let slot = field(d, &SLOT_KEYS).map_or("", |f| f.1).to_owned();
        let network = get(d, "network").unwrap_or("");
        let wide = get(d, "wide_freq_hz").and_then(|s| s.parse::<f64>().ok()).filter(|hz| hz.is_finite() && *hz > 0.0);
        let setup = get(d, "event") == Some("set-up");
        let same = |a: &str, b: &str| !known(a) || !known(b) || a == b;
        let gap = |c: &Call| d.time.duration_since(c.last).unwrap_or_default();
        // the receiver's end event covers the time since the last event (the list may have ended the call after
        // IDLE meanwhile): it is the same call
        let covers = |c: &Call| c.end == End::Open && dur.is_some_and(|s| gap(c).as_secs_f64() <= s + IDLE.as_secs_f64());
        let session = self.session;
        let matches = |c: &Call| {
            if c.mode != d.mode || !same(&c.network, network) || c.wide_freq_hz != wide {
                false
            } else if c.session != session && (grant || !c.active || !c.elsewhere()) {
                // Recheck the grant even if we retuned before idle. An active grant's
                // first voice decode still matches by call ID or endpoints below.
                grant && !(setup && c.setup) && goes_on(c, d, from_v, to_v, call_id, gap(c))
            } else if !call_id.is_empty() && known(&c.call_id) {
                // the call identifier ties the events, on whatever slot
                c.call_id == call_id
                    && match c.end {
                        End::Done => false,
                        // the end of the voice of a released call completes its row; nothing else belongs to it
                        End::Released(t) => dur.is_some() && d.time.duration_since(t).is_ok_and(|g| g <= RELEASE_TAIL),
                        // a second set-up is another call that got the same identifier
                        End::Open if setup && c.setup => false,
                        // a call that only went silent goes on
                        End::Open => covers(c) || gap(c) <= REJOIN,
                    }
            } else {
                (c.active || covers(c))
                    && c.slot == slot
                    && same(&c.to, to_v)
                    && same(&c.from, from_v)
                    && (covers(c) || gap(c) <= c.idle_after().max(IDLE * 2))
            }
        };
        let found = if d.mode == ModeId("tetra") && !call_id.is_empty() {
            match self.tetra_call(d, call_id, network, to_v, wide) {
                tetra::Join::Ignore => return,
                tetra::Join::Row(i) => Some(i),
                tetra::Join::New => None,
            }
        } else {
            self.calls.iter().rposition(matches)
        };
        // the release of a call that is not in the list (its voice ended it already) is no call
        if found.is_none() && released {
            return;
        }
        let i = match found {
            Some(i) => i,
            None => {
                self.next_id += 1;
                self.calls.push_back(Call {
                    id: self.next_id,
                    mode: d.mode,
                    heard_in: self.tuned.and_then(|t| t.0).unwrap_or(d.mode),
                    start: d.time,
                    last: d.time,
                    duration_s: None,
                    live_s: 0.0,
                    sound_s: 0.0,
                    from: String::new(),
                    to: String::new(),
                    group: false,
                    slot: String::new(),
                    call_id: String::new(),
                    network: String::new(),
                    session,
                    end: End::Open,
                    setup: false,
                    voice: false,
                    channel: String::new(),
                    channel_hz: None,
                    wide_freq_hz: wide,
                    heard: false,
                    events: 0,
                    active: true,
                    playing: false,
                    encrypted: false,
                    emergency: false,
                    errors_pct: None,
                    details: Vec::new(),
                    keep: false,
                    note: String::new(),
                    tags: String::new(),
                });
                self.trim();
                self.calls.len() - 1
            }
        };
        let c = &mut self.calls[i];
        c.events += 1;
        c.active = true;
        let switched = c.session != session;
        c.session = session;
        let local_grant = grant && yes("this_carrier");
        // A whole-span copy may arrive before the main receiver, on another slot.
        // Keep the slot and carrier together and prefer the voice we can record.
        let main_voice = wide.is_none() && (voice_on || dur.is_some());
        let main_grant = wide.is_none() && local_grant && (!c.voice || c.wide_freq_hz.is_some());
        let prefer = switched || main_voice || main_grant || (!c.voice && voice_on);
        if prefer && c.wide_freq_hz != wide {
            c.wide_freq_hz = wide;
            c.voice = false;
            c.playing = false;
            c.channel.clear();
            c.channel_hz = None;
            c.slot.clear();
        }
        if c.wide_freq_hz == wide && (c.slot.is_empty() || (prefer && known(&slot))) {
            c.slot = slot;
        }
        if c.call_id.is_empty() {
            c.call_id = call_id.to_owned();
        }
        if c.network.is_empty() {
            c.network = network.to_owned();
        }
        c.setup |= setup;
        c.voice |= voice_on;
        // a grant on the carrier the receiver hears (TETRA `this_carrier`) is a call heard here
        c.heard |= !grant || local_grant;
        if grant && c.wide_freq_hz == wide && let Some(ch) = CHANNEL_KEYS.iter().find_map(|k| get(d, k)).filter(|v| known(v)) {
            c.channel = ch.to_owned();
            c.channel_hz = get(d, "freq_hz").and_then(|v| v.parse::<f64>().ok()).filter(|f| f.is_finite() && *f > 0.0);
        }
        if d.time > c.last {
            c.last = d.time;
        }
        if known(from_v) {
            c.from = from_v.to_owned();
        }
        if known(to_v) {
            c.to = to_v.to_owned();
            let kind = get(d, "kind").or(get(d, "call_type")).unwrap_or("");
            c.group = get(d, "group")
                .and_then(flag)
                .unwrap_or_else(|| to.is_some_and(|t| GROUP_KEYS.contains(&t.0)) || kind.starts_with("group") || kind == "all call");
        }
        c.encrypted |= yes("encrypted");
        c.emergency |= yes("emergency");
        if let Some(e) = get(d, "errors_pct").and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite()) {
            c.errors_pct = Some(e);
        }
        c.details = d.fields.iter().filter(|f| !FROM_KEYS.contains(&f.0.as_str()) && !TO_KEYS.contains(&f.0.as_str())).cloned().collect();
        if released {
            c.active = false;
            c.voice = false;
            c.end = End::Released(d.time);
            c.duration_s = c.last.duration_since(c.start).ok().map(|t| t.as_secs_f64());
        }
        if ended.is_some() {
            c.active = false;
            c.voice = false;
            c.playing = false;
            c.end = End::Done;
            c.duration_s = dur;
            // the receiver's length counts back from the end event
            if let Some(dur) = c.duration_s.filter(|_| c.events == 1)
                && let Some(t) = d.time.checked_sub(Duration::from_secs_f64(dur.min(86_400.0)))
            {
                c.start = t;
            }
        }
    }

    fn trim(&mut self) {
        while self.calls.len() > MAX_CALLS {
            match self.calls.iter().position(|c| !c.keep && !c.active) {
                Some(i) => {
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

    pub fn find(&self, id: u64) -> Option<&Call> {
        self.calls.iter().find(|c| c.id == id)
    }

    fn find_mut(&mut self, id: u64) -> Option<&mut Call> {
        self.calls.iter_mut().find(|c| c.id == id)
    }
}
