// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Traffic channel grants of the main control channel, as decode fields that the trunking follower reads
//! (`rusty_air_sdr_scan::trunkfollow::grants_from_decode`): a D-SETUP or D-CONNECT whose MAC-RESOURCE carries a channel
//! allocation (EN 300 392-2 clause 21.5.2) names the carrier and the timeslot of the call. The decode then gets `type`
//! "grant", `carrier`, `channel_slot` (the first assigned timeslot), `freq_hz` (the carrier in the band and offset of
//! the cell's SYSINFO, clause 21.4.4.1) and `encrypted`.
//!
//! The follower keys a TETRA call on its call identifier. The group and subscriber addresses (GSSI, ISSI) of a clear
//! call are in the decode as `talkgroup` and `source`, for the Calls tab; an encrypted call never shows them.

use super::rx::TetraReceiver;
use rusty_air_sdr_core::Decode;
use rusty_air_sdr_tetra::abi::CallInfo;
use rusty_air_sdr_tetra::sysinfo::dl_carrier_hz;

/// Calls whose encryption state is remembered (from their D-SETUP, for a D-CONNECT that does not state it).
const MAX_CALLS: usize = 256;

/// The first timeslot (1 to 4) of a "timeslot assigned" bit map (MSB = timeslot 1).
pub(super) fn first_slot(slots: i32) -> Option<usize> {
    (1..=4).find(|tn| slots & (1 << (4 - tn)) != 0)
}

impl TetraReceiver {
    /// The encryption state of a call (0 clear, 1 encrypted, -1 not known): the PDU's own, or the one of its set-up.
    pub(super) fn call_enc(&mut self, c: &CallInfo) -> i32 {
        if c.kind == 3 {
            self.call_enc.remove(&c.call_id);
            return -1;
        }
        if c.enc >= 0 {
            if self.call_enc.len() >= MAX_CALLS {
                self.call_enc.clear();
            }
            self.call_enc.insert(c.call_id, c.enc);
            return c.enc;
        }
        self.call_enc.get(&c.call_id).copied().unwrap_or(-1)
    }

    /// The grant fields of a set-up or connect PDU `c`, when it has a channel allocation and the cell's band is known.
    pub(super) fn with_grant(&self, d: Decode, c: &CallInfo) -> Decode {
        if !matches!(c.kind, 1 | 2) || c.carrier < 0 {
            return d;
        }
        let (Some(si), Some(tn)) = (self.cell.si, first_slot(c.slots)) else {
            return d;
        };
        let hz = dl_carrier_hz(si.band, c.carrier, si.offset);
        if !hz.is_finite() || hz <= 0.0 {
            return d;
        }
        // the call is on the carrier that is received (its voice is played here, not only by the follower)
        let d = if c.carrier == si.main_carrier {
            d.field("this_carrier", "yes")
        } else {
            d
        };
        d.field("type", "grant")
            .field("carrier", c.carrier)
            .field("channel_slot", tn)
            .field("freq_hz", format!("{hz:.0}"))
    }
}

#[cfg(test)]
mod tests {
    use super::super::rx::TetraReceiver;
    use rusty_air_sdr_core::Decode;
    use rusty_air_sdr_tetra::abi::{CallInfo, MacBlock, Sysinfo};

    fn block(rx: &mut TetraReceiver, c: CallInfo) -> Vec<Decode> {
        let mut b = MacBlock {
            n_call: 1,
            ..MacBlock::default()
        };
        b.call[0] = c;
        rx.apply_block(&b, &[], &[], 1.0);
        std::mem::take(&mut rx.out)
    }

    fn get<'a>(d: &'a Decode, k: &str) -> Option<&'a str> {
        d.fields.iter().find(|f| f.0 == k).map(|f| f.1.as_str())
    }

    /// A set-up with a channel allocation is a grant with the carrier's frequency and timeslot; the group and
    /// subscriber addresses of the clear call are its talkgroup and source; a connect without the encryption flag has
    /// the state of its set-up.
    #[test]
    fn a_set_up_with_a_channel_allocation_is_a_grant() {
        let mut rx = TetraReceiver::new();
        let c = CallInfo {
            kind: 1,
            call_id: 77,
            enc: 0,
            slots: 0b0010,
            carrier: 3712,
            gssi: 4_242_421,
            issi: 5_353_531,
            cause: -1,
        };
        // the band is not known before the SYSINFO: no grant
        let d = block(&mut rx, c);
        assert_eq!(get(&d[0], "type"), None);
        rx.cell.si = Some(Sysinfo {
            main_carrier: 3711,
            band: 3,
            offset: 1,
            ..Sysinfo::default()
        });
        rx.call_seen.clear();
        let d = block(&mut rx, c);
        let want = 300e6 + 3712.0 * 25e3 + 6250.0;
        assert_eq!(
            (
                get(&d[0], "type"),
                get(&d[0], "carrier"),
                get(&d[0], "channel_slot"),
                get(&d[0], "freq_hz"),
                get(&d[0], "encrypted"),
            ),
            (
                Some("grant"),
                Some("3712"),
                Some("3"),
                Some(format!("{want:.0}").as_str()),
                Some("no")
            )
        );
        let connect = CallInfo {
            kind: 2,
            enc: -1,
            slots: 0b0001,
            ..c
        };
        let d2 = block(&mut rx, connect);
        assert_eq!(
            (get(&d2[0], "channel_slot"), get(&d2[0], "encrypted")),
            (Some("4"), Some("no"))
        );
        assert_eq!(
            (get(&d[0], "talkgroup"), get(&d[0], "source")),
            (Some("4242421"), Some("5353531"))
        );
        // an encrypted call shows no address, even if one came
        let enc = block(
            &mut rx,
            CallInfo {
                call_id: 90,
                enc: 1,
                ..c
            },
        );
        let all = format!("{} {:?}", enc[0].summary, enc[0].fields);
        assert!(
            !all.contains("4242421") && !all.contains("5353531"),
            "{all}"
        );
        // no channel allocation: no grant
        let d = block(
            &mut rx,
            CallInfo {
                kind: 1,
                call_id: 78,
                slots: -1,
                carrier: -1,
                ..c
            },
        );
        assert_eq!(get(&d[0], "type"), None);
    }

    /// The network gives a call identifier to a new call; the release of the old one was not heard.
    #[test]
    fn a_call_identifier_used_again_is_a_new_call() {
        let mut rx = TetraReceiver::new();
        let c = CallInfo {
            kind: 1,
            call_id: 77,
            enc: 0,
            slots: 0b0010,
            carrier: 3712,
            gssi: 100,
            issi: 200,
            cause: -1,
        };
        let mut b = MacBlock {
            n_call: 1,
            ..MacBlock::default()
        };
        b.call[0] = c;
        let mut shown = Vec::new();
        // set-ups repeated every 5 s for two minutes, then a call an hour later
        for t in (0..=120).step_by(5).chain([3600]) {
            rx.apply_block(&b, &[], &[], f64::from(t));
            if !std::mem::take(&mut rx.out).is_empty() {
                shown.push(t);
            }
        }
        assert_eq!(shown, [0, 3600]);
    }
}
