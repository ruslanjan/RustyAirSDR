// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! A network can carry the same TETRA call on several frequencies, each with its
//! own timeslot. Whole-span receivers see those copies a little out of order.

use super::{CallHistory, Decode, End, IDLE, REJOIN, RELEASE_TAIL, VOICE_MAX, get, known};
use std::time::Duration;

/// A wide event must never claim a tuned slot or another slot's sound.
pub(super) fn route(d: &Decode, slot: &str) -> Option<String> {
    use rusty_air_sdr_wide::bank::{ChannelId, tetra_stream};
    let key = get(d, "wide_stream")?;
    let mut parts = key.strip_prefix("wide:tetra:")?.split(':');
    let id = ChannelId(parts.next()?.parse().ok()?);
    if parts.next()? != slot {
        return None;
    }
    let canonical = tetra_stream(id, slot, parts.next()?.parse().ok()?)?;
    (key == canonical).then_some(canonical)
}

pub(super) enum Join {
    New,
    Row(usize),
    Ignore,
}

impl CallHistory {
    /// Check only the most recent use of this identifier. Looking through an
    /// ended call for an older open one can attach the next speaker to a stale row.
    pub(super) fn tetra_call(&self, d: &Decode, id: &str, network: &str, to: &str, wide: Option<f64>) -> Join {
        let Some(i) = self.calls.iter().rposition(|c| {
            c.mode == d.mode && c.call_id == id && (!known(network) || !known(&c.network) || c.network == network)
        }) else {
            return Join::New;
        };
        let c = &self.calls[i];
        let gap = d.time.duration_since(c.last).unwrap_or_default();
        let other = wide != c.wide_freq_hz;
        let setup = get(d, "event") == Some("set-up");
        let end = get(d, "duration_s").and_then(|s| s.parse::<f64>().ok()).filter(|s| s.is_finite() && *s >= 0.0);
        let same_group = !known(to) || !known(&c.to) || c.to == to;
        if !same_group {
            return Join::New;
        }
        if c.session != self.session {
            // Follow may retune to a grant or a copy on another carrier. A stop
            // or mode change is a hard boundary even on the same network.
            let following = c.session >= self.run_start && known(network) && network == c.network && gap <= IDLE;
            if !(c.active && c.elsewhere() || (following && (other || get(d, "type") == Some("grant")))) {
                return Join::New;
            }
        }
        match c.end {
            End::Done => {
                // Several carriers reported the same end. Older receivers also
                // sent a second summary from the recorder in the very same block.
                if end.is_some() && (gap <= Duration::from_millis(50) || (other && gap <= RELEASE_TAIL)) {
                    if wide.is_none() && (other || end > c.duration_s) {
                        return Join::Row(i);
                    }
                    return Join::Ignore;
                }
                if setup && other && wide.is_some() && gap <= RELEASE_TAIL {
                    return Join::Ignore;
                }
                return Join::New;
            }
            End::Released(t) => {
                if end.is_none() || d.time.duration_since(t).unwrap_or_default() > RELEASE_TAIL {
                    return Join::New;
                }
            }
            End::Open => {
                if setup && c.setup && !c.voice && gap > IDLE {
                    return Join::New;
                }
                let covered = end.is_some_and(|s| gap.as_secs_f64() <= s + IDLE.as_secs_f64());
                if !covered && gap > if c.voice { VOICE_MAX } else { REJOIN } {
                    return Join::New;
                }
            }
        }
        // The selected receiver owns its own voice start and end. A shorter
        // copy on another carrier must never stop a recording in progress.
        if other && wide.is_some() && c.session == self.session && (c.voice || c.end != End::Open)
            && (end.is_some() || get(d, "voice") == Some("on") || get(d, "audio") == Some("start"))
        {
            return Join::Ignore;
        }
        Join::Row(i)
    }
}
