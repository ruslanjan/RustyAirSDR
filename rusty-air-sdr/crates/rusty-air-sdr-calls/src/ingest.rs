// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Merge the events of one receiver or a wide bank into the Calls list.

use super::*;

impl CallHistory {
    pub(super) fn push_one(&mut self, d: &Decode) {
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
        let slot = field(d, &SLOT_KEYS).map_or("", |f| f.1);
        let wide = get(d, "wide_freq_hz").and_then(|s| s.parse::<f64>().ok()).filter(|hz| hz.is_finite() && *hz > 0.0);
        // A verified recording stream may precede both caller IDs.
        let route = if voice_on && wide.is_some() && d.mode == ModeId("tetra") {
            super::tetra::route(d, slot)
        } else {
            None
        };
        if from.is_none() && to.is_none() && call_id.is_empty() && route.is_none() && (ended.is_none() || get(d, "voice_frames").is_none()) {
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
        let network = get(d, "network").unwrap_or("");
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
                    voice_seen: false,
                    channel: String::new(),
                    channel_hz: None,
                    wide_freq_hz: wide,
                    wide_stream: None,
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
        self.view = None;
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
            c.wide_stream = None;
            c.voice = false;
            c.playing = false;
            c.channel.clear();
            c.channel_hz = None;
            c.slot.clear();
        }
        if c.wide_freq_hz == wide && (c.slot.is_empty() || (prefer && known(slot))) {
            slot.clone_into(&mut c.slot);
        }
        if c.wide_freq_hz == wide && c.slot == slot && route.is_some() {
            c.wide_stream = route;
        }
        if c.call_id.is_empty() {
            c.call_id = call_id.to_owned();
        }
        if c.network.is_empty() {
            c.network = network.to_owned();
        }
        c.setup |= setup;
        c.voice |= voice_on;
        c.voice_seen |= voice_on || get(d, "voice_frames").is_some_and(|n| n.parse::<u64>().is_ok_and(|n| n > 0));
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
        c.details = d.fields.iter().filter(|f| f.0 != "wide_stream" && !FROM_KEYS.contains(&f.0.as_str()) && !TO_KEYS.contains(&f.0.as_str())).cloned().collect();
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
}
