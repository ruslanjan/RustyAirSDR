// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;
use std::time::UNIX_EPOCH;

fn at(secs: u64, mut d: Decode) -> Decode {
    d.time = UNIX_EPOCH + Duration::from_secs(1_800_000_000 + secs);
    d
}

fn p25(summary: &str) -> Decode {
    Decode::new(ModeId("p25"), summary).field("nac", "3D0").field("kind", "group").field("source", 2145).field("destination", 141)
}

#[test]
fn a_p25_call_from_start_to_end() {
    let mut p = CallsPanel::default();
    p.push(&[at(0, p25("group call 2145 -> TG 141, encrypted").field("encrypted", "yes"))]);
    assert_eq!(p.len(), 1);
    let c = p.calls().next().unwrap();
    assert!(c.active && c.encrypted && c.group);
    assert_eq!((c.name().as_str(), c.state()), ("P25 TG 141", "encrypted"));
    assert!(p.active_encrypted().is_some());
    p.push(&[at(
        6,
        p25("end of group call").field("encrypted", "yes").field("voice_frames", 315).field("errors_pct", "2.7").field("duration_s", "6.12"),
    )]);
    assert_eq!(p.len(), 1, "the end joins the call");
    let c = p.calls().next().unwrap();
    assert!(!c.active);
    assert_eq!((c.events, c.errors_pct, c.duration_s), (2, Some(2.7), Some(6.12)));
    assert!(p.active_encrypted().is_none());
    // the next call to the same group is a new row
    p.push(&[at(20, p25("group call 2145 -> TG 141"))]);
    assert_eq!(p.len(), 2);
}

#[test]
fn slots_and_groups_stay_apart_and_silence_ends_a_call() {
    let mut p = CallsPanel::default();
    let dmr = |slot: u8, tg: u32| Decode::new(ModeId("dmr"), "call").field("slot", slot).field("kind", "group").field("source", 7).field("destination", tg);
    p.push(&[at(0, dmr(1, 9)), at(0, dmr(2, 9)), at(1, dmr(1, 10)), at(1, dmr(1, 9))]);
    assert_eq!(p.len(), 3);
    assert_eq!(p.calls().map(|c| c.events).collect::<Vec<_>>(), [2, 1, 1]);
    p.tick(UNIX_EPOCH + Duration::from_secs(1_800_000_000 + 3));
    assert!(p.calls().all(|c| c.active));
    p.tick(UNIX_EPOCH + Duration::from_secs(1_800_000_000 + 30));
    assert!(p.calls().all(|c| !c.active));
    // decodes that name nobody are not calls
    p.push(&[at(40, Decode::new(ModeId("dmr"), "idle").field("cc", 1))]);
    assert_eq!(p.len(), 3);
    // the end of a call whose IDs never came is one
    p.push(&[at(50, Decode::new(ModeId("p25"), "end of voice").field("voice_frames", 18).field("duration_s", "2.00"))]);
    assert_eq!(p.len(), 4);
    let c = p.calls().last().unwrap();
    assert_eq!(c.name(), "P25 voice");
    assert_eq!(c.start, UNIX_EPOCH + Duration::from_secs(1_800_000_000 + 48), "the start is the end less the length");
}

#[test]
fn filter_sort_keep_and_csv() {
    let mut p = CallsPanel::default();
    for i in 0..5u64 {
        p.push(&[at(i * 20, p25("call").field("duration_s", format!("{}", i + 1)))]);
    }
    p.push(&[at(200, Decode::new(ModeId("dmr"), "x").field("source", 1).field("talkgroup", "a,b"))]);
    assert_eq!(p.visible().len(), 6);
    assert_eq!(p.visible()[0], 6, "the active call is first");
    p.sort = Sort::Longest;
    assert_eq!(p.visible()[0], 5);
    p.search = "dmr tg".into();
    assert_eq!(p.visible(), [6]);
    p.search.clear();
    p.only_active = true;
    assert_eq!(p.visible(), [6]);
    p.only_active = false;
    p.find_mut(2).unwrap().keep = true;
    p.find_mut(2).unwrap().note = "say \"hi\"".into();
    p.only_kept = true;
    assert_eq!(p.visible(), [2]);
    let csv = p.csv();
    assert_eq!(csv.lines().count(), 2);
    assert!(csv.lines().nth(1).unwrap().contains("P25 TG 141,2145,141,2.00,1,ended,,true,\"say \"\"hi\"\"\","), "{csv}");
    p.only_kept = false;
    p.clear();
    assert_eq!(p.len(), 1, "Clear leaves the kept call");
}

#[test]
fn the_list_is_capped_but_kept_calls_stay() {
    let mut p = CallsPanel::default();
    p.push(&[at(0, p25("first").field("duration_s", "1"))]);
    p.find_mut(1).unwrap().keep = true;
    for i in 0..(MAX_CALLS as u64 + 50) {
        p.push(&[at(100 + i * 30, p25("call").field("duration_s", "1"))]);
    }
    assert_eq!(p.len(), MAX_CALLS);
    assert!(p.find(1).is_some());
    assert!(p.find(2).is_none());
}

fn tetra(summary: &str) -> Decode {
    Decode::new(ModeId("tetra"), summary)
}

#[test]
fn tetra_whole_span_copies_keep_one_recordable_row_and_the_main_slot() {
    let mut p = CallsPanel::default();
    let call = || tetra("call").field("network", "123-1").field("call_id", 7);
    let setup = |slot: u32, carrier: u32| call().field("event", "set-up").field("talkgroup", 120).field("type", "grant")
        .field("channel_slot", slot).field("carrier", carrier).field("this_carrier", "yes");
    let voice = |slot: u32| call().field("timeslot", slot).field("voice", "on").field("audio", "start");
    let end = |slot: u32, len: &str| call().field("timeslot", slot).field("duration_s", len).field("voice_frames", 120);
    let wide = |d: Decode| d.field("wide_freq_hz", 405_125_000);
    p.push(&[at(0, wide(setup(3, 205))), at(0, wide(voice(3)))]);
    let id = p.calls().next().unwrap().id;
    assert!(p.playing().is_none());
    assert_eq!(p.find(id).unwrap().wide_freq_hz, Some(405_125_000.0));
    p.listen_to(id, &caps("0", "0"));
    assert!(p.take_params().is_empty());
    p.push(&[at(1, setup(2, 201)), at(1, voice(2)), at(1, wide(setup(3, 205)))]);
    p.push(&[at(2, setup(4, 209).field("wide_freq_hz", 405_225_000))]);
    p.push(&[at(3, wide(end(3, "2.50").field("audio", "end")))]);
    assert_eq!(p.len(), 1);
    let c = p.playing().unwrap();
    assert_eq!((c.id, c.slot.as_str(), c.channel.as_str(), c.wide_freq_hz), (id, "2", "201", None));
    assert!(c.active && c.voice);
    // Older logs have two ends per played slot, sometimes with different lengths.
    p.push(&[at(7, end(2, "2.00").field("audio", "end")), at(7, end(2, "6.00"))]);
    p.push(&[at(8, end(4, "5.88").field("wide_freq_hz", 405_225_000)), at(8, wide(setup(3, 205)))]);
    assert_eq!(p.len(), 1);
    let c = p.find(id).unwrap();
    assert_eq!((c.active, c.playing, c.duration_s), (false, false, Some(6.0)));
    p.push(&[at(9, voice(2))]);
    assert_eq!(p.len(), 2, "a new transmission gets its own recording");
}

#[test]
fn tetra_follows_a_wide_call_but_never_joins_distinct_ids_or_receiver_runs() {
    let mut p = CallsPanel::default();
    let mode = Some(ModeId("tetra"));
    let voice = |id: u32| tetra("call").field("network", "123-1").field("call_id", id).field("talkgroup", 120)
        .field("timeslot", 2).field("voice", "on").field("audio", "start");
    p.take(&[at(0, voice(7).field("wide_freq_hz", 405_100_000))], true, mode, 405.2e6);
    p.take(&[at(1, voice(7)), at(1, voice(8).field("wide_freq_hz", 405_200_000))], true, mode, 405.1e6);
    assert_eq!(p.len(), 2);
    assert_eq!(p.playing().unwrap().call_id, "7");
    p.take(&[], false, mode, 405.1e6);
    p.take(&[at(2, voice(7)), at(2, voice(8))], true, mode, 405.1e6);
    assert_eq!(p.len(), 4);
}

#[test]
fn tetra_repeated_setup_keeps_the_same_call_but_reuse_after_release_is_new() {
    let mut p = CallsPanel::default();
    let call = || tetra("call").field("network", "123-1").field("call_id", 7);
    let setup = || call().field("event", "set-up").field("talkgroup", 120);
    p.push(&[at(0, setup()), at(1, setup()), at(2, call().field("timeslot", 2).field("voice", "on"))]);
    p.push(&[at(12, setup()), at(13, call().field("released", "yes"))]);
    assert_eq!(p.len(), 1);
    p.push(&[at(14, setup())]);
    assert_eq!(p.len(), 2);
}

#[test]
fn a_tetra_call_has_no_addresses_but_a_call_identifier() {
    let mut p = CallsPanel::default();
    // the decodes of the TETRA receiver: the set-up PDU, the voice of the timeslot, the release
    p.push(&[at(0, tetra("TETRA call 5323: set-up").field("call_id", 5323).field("event", "set-up").field("encrypted", "no"))]);
    assert_eq!(p.len(), 1);
    assert_eq!(p.calls().next().unwrap().name(), "TETRA call 5323");
    p.push(&[at(1, tetra("TETRA clear voice on timeslot 2").field("timeslot", 2).field("call_id", 5323))]);
    // the list ends a silent call itself; the end of the voice still belongs to it
    p.tick(UNIX_EPOCH + Duration::from_secs(1_800_000_000 + 20));
    assert!(!p.calls().next().unwrap().active);
    p.push(&[at(31, tetra("TETRA end of voice").field("timeslot", 2).field("duration_s", "30.10").field("voice_frames", 501).field("call_id", 5323))]);
    assert_eq!(p.len(), 1, "one call, not one per decode");
    let c = p.calls().next().unwrap();
    assert_eq!((c.slot.as_str(), c.events, c.duration_s, c.active), ("2", 3, Some(30.1), false));
    // the release after the voice is not a call of its own; the next talk spurt is
    let release = || tetra("TETRA call 5323: release").field("call_id", 5323).field("event", "release").field("released", "yes");
    p.push(&[at(32, release())]);
    assert_eq!(p.len(), 1);
    p.push(&[at(40, tetra("TETRA clear voice on timeslot 2").field("timeslot", 2).field("call_id", 5323))]);
    assert_eq!(p.len(), 2);
    p.push(&[at(43, release())]);
    let c = p.calls().last().unwrap();
    assert_eq!((c.active, c.duration_s, c.events), (false, Some(3.0), 2));
    // voice whose set-up PDU was not heard, and an encrypted call on another carrier
    p.push(&[at(50, tetra("TETRA clear voice on timeslot 3").field("timeslot", 3))]);
    p.push(&[at(53, tetra("TETRA end of voice").field("timeslot", 3).field("duration_s", "3.00").field("voice_frames", 50))]);
    p.push(&[at(54, tetra("TETRA call 77: set-up").field("call_id", 77).field("encrypted", "yes"))]);
    assert_eq!(p.len(), 4);
    let names: Vec<_> = p.calls().skip(2).map(|c| (c.name(), c.state())).collect();
    assert_eq!(names, [("TETRA voice".to_owned(), "ended"), ("TETRA call 77".to_owned(), "encrypted")]);
    p.search = "5323".into();
    assert_eq!(p.visible().len(), 2);
}

#[test]
fn the_names_the_other_voice_modes_give_the_two_ends() {
    let one = |d: Decode| {
        let mut p = CallsPanel::default();
        p.push(&[at(0, d)]);
        assert_eq!(p.len(), 1);
        let c = p.calls().next().unwrap();
        (c.from.clone(), c.to.clone(), c.group)
    };
    let d = |mode: &'static str| Decode::new(ModeId(mode), "call").field("duration_s", "2.0");
    let got = |from: &str, to: &str, group: bool| (from.to_owned(), to.to_owned(), group);
    // `group` is a flag here, not the group
    assert_eq!(one(d("motorola_type_ii").field("group", true).field("tg", 1616).field("src", 12)), got("12", "1616", true));
    assert_eq!(one(d("edacs_trunking").field("group", false).field("gid", 301).field("lid", 77)), got("77", "301", false));
    assert_eq!(one(d("edacs_trunking").field("group", true).field("gid", 301).field("lid", -1)), got("", "301", true));
    assert_eq!(one(d("tetra_dmo").field("src", 5).field("dest", 9).field("group", true)), got("5", "9", true));
    assert_eq!(one(d("p25_phase_2").field("src", 5).field("dst", 9).field("group", false)), got("5", "9", false));
    assert_eq!(one(d("nxdn").field("src", 5).field("dst", 9).field("call_type", "group")), got("5", "9", true));
    // and here it is the group
    assert_eq!(one(d("tetrapol").field("group", 4021).field("talker", 88)), got("88", "4021", true));
    assert_eq!(one(d("d_star").field("my", "SP5ABC").field("ur", "CQCQCQ")), got("SP5ABC", "CQCQCQ", false));
    assert_eq!(one(d("mpt1327_trunking").field("caller", "20/301").field("called", "20/400")), got("20/301", "20/400", false));
}

/// The decodes of a TETRA call in the order of the receiver: the signalling of a block comes before its voice, so the
/// release comes before the end of the voice.
fn tetra_call(p: &mut CallsPanel, t: u64, id: u32, network: &str) {
    let d = |text: &str| tetra(text).field("call_id", id).field("network", network);
    p.push(&[at(t, d("set-up").field("event", "set-up").field("encrypted", "no"))]);
    p.push(&[at(t + 1, d("clear voice").field("timeslot", 2))]);
    p.push(&[at(t + 8, d("release").field("event", "release").field("released", "yes"))]);
    p.push(&[at(t + 9, d("end of voice").field("timeslot", 2).field("duration_s", "7.50").field("voice_frames", 125))]);
}

#[test]
fn the_release_before_the_end_of_the_voice_is_one_call() {
    let mut p = CallsPanel::default();
    p.push(&[at(0, tetra("set-up").field("call_id", 9).field("event", "set-up"))]);
    p.push(&[at(1, tetra("clear voice").field("timeslot", 2).field("call_id", 9))]);
    p.push(&[at(8, tetra("release").field("call_id", 9).field("event", "release").field("released", "yes"))]);
    let c = p.calls().next().unwrap();
    assert_eq!((c.active, c.duration_s, c.end), (false, Some(8.0), End::Released(UNIX_EPOCH + Duration::from_secs(1_800_000_008))));
    p.push(&[at(9, tetra("end of voice").field("timeslot", 2).field("duration_s", "7.50").field("voice_frames", 125).field("call_id", 9))]);
    assert_eq!(p.len(), 1, "the end of the voice completes the released call");
    let c = p.calls().next().unwrap();
    assert_eq!((c.active, c.state(), c.duration_s, c.events, c.end), (false, "ended", Some(7.5), 4, End::Done));
    // nothing more joins it: not a second end, not a late one of another call with the identifier
    p.push(&[at(10, tetra("end of voice").field("timeslot", 2).field("duration_s", "1.00").field("voice_frames", 16).field("call_id", 9))]);
    assert_eq!(p.len(), 2);
    let mut p = CallsPanel::default();
    p.push(&[at(0, tetra("set-up").field("call_id", 9).field("event", "set-up"))]);
    p.push(&[at(2, tetra("release").field("call_id", 9).field("released", "yes"))]);
    p.push(&[at(30, tetra("end of voice").field("timeslot", 2).field("duration_s", "3.00").field("voice_frames", 50).field("call_id", 9))]);
    assert_eq!(p.len(), 2, "an end long after the release is not of that call");
    assert_eq!(p.calls().next().unwrap().duration_s, Some(2.0));
}

#[test]
fn a_call_identifier_is_a_call_only_once() {
    // the network gives the identifier to the next call
    let mut p = CallsPanel::default();
    tetra_call(&mut p, 0, 7, "260-1");
    tetra_call(&mut p, 15, 7, "260-1");
    assert_eq!(p.len(), 2);
    assert!(p.calls().all(|c| c.events == 4 && c.end == End::Done && c.duration_s == Some(7.5)));
    // a new set-up while the call of before only went silent (its release was not heard)
    let mut p = CallsPanel::default();
    let setup = || tetra("set-up").field("call_id", 7).field("event", "set-up");
    p.push(&[at(0, setup())]);
    p.push(&[at(20, tetra("transmission").field("call_id", 7).field("event", "transmission"))]);
    assert_eq!(p.len(), 1, "the call goes on");
    p.push(&[at(30, setup())]);
    assert_eq!(p.len(), 2, "a second set-up is a new call");
    p.push(&[at(31, tetra("clear voice").field("timeslot", 1).field("call_id", 7))]);
    assert_eq!(p.calls().map(|c| c.events).collect::<Vec<_>>(), [2, 2], "and its voice belongs to it");
    // the voice came first (late entry), the set-up of the same call after it
    let mut p = CallsPanel::default();
    p.push(&[at(0, tetra("clear voice").field("timeslot", 1).field("call_id", 7))]);
    p.push(&[at(1, setup())]);
    assert_eq!(p.len(), 1);
    // an event long after the last one is not of that call
    p.push(&[at(200, tetra("transmission").field("call_id", 7))]);
    assert_eq!(p.len(), 2);
    // the same identifier in another network
    let mut p = CallsPanel::default();
    p.push(&[at(0, tetra("clear voice").field("timeslot", 1).field("call_id", 7).field("network", "260-1"))]);
    p.push(&[at(1, tetra("transmission").field("call_id", 7).field("network", "260-2"))]);
    assert_eq!(p.len(), 2);
}

#[test]
fn a_retune_a_stop_or_another_mode_parts_the_calls() {
    let voice = |t: u64| at(t, tetra("clear voice").field("timeslot", 1).field("call_id", 7));
    let mode = Some(ModeId("tetra"));
    let mut p = CallsPanel::default();
    p.scope(true, mode, 392.775e6);
    p.push(&[voice(0)]);
    // fine tuning is the same channel
    p.scope(true, mode, 392.775e6 + 200.0);
    p.push(&[voice(1)]);
    assert_eq!((p.len(), p.calls().next().unwrap().active), (1, true));
    // the next carrier
    p.scope(true, mode, 392.800e6);
    assert!(!p.calls().next().unwrap().active, "the call of the old frequency is over");
    p.push(&[voice(2)]);
    assert_eq!(p.len(), 2);
    // stop and start on the same frequency
    p.scope(false, mode, 392.800e6);
    p.scope(true, mode, 392.800e6);
    p.push(&[voice(3)]);
    assert_eq!(p.len(), 3);
    // another mode on the same frequency, and the calls with addresses too
    let dmr = |t: u64| at(t, Decode::new(ModeId("dmr"), "call").field("slot", 1).field("source", 7).field("destination", 9));
    p.scope(true, Some(ModeId("dmr")), 392.800e6);
    p.push(&[dmr(4)]);
    p.scope(true, Some(ModeId("dmr")), 392.900e6);
    p.push(&[dmr(5)]);
    assert_eq!(p.len(), 5);
    assert_eq!(p.calls().filter(|c| c.active).count(), 1);
}

/// What a DMR Tier III control channel sends: an aloha names no call; a data message is no call; a grant whose voice
/// comes on the slot it names is one row with that voice; a grant whose voice is never heard is a row "other channel".
#[test]
fn dmr_grants_join_their_voice_and_signalling_is_no_call() {
    let mut p = CallsPanel::default();
    let aloha = Decode::new(ModeId("dmr"), "aloha").field("slot", 1).field("kind", "control");
    let sms = Decode::new(ModeId("dmr"), "text").field("slot", 1).field("source", 5).field("destination", 6).field("kind", "data");
    p.push(&[at(0, aloha), at(0, sms)]);
    assert!(p.len() == 0, "signalling and messages are no calls");
    let grant = |src: u32, slot: u8, ch: u32| {
        Decode::new(ModeId("dmr"), "grant")
            .field("slot", 1)
            .field("source", src)
            .field("destination", 100)
            .field("type", "grant")
            .field("kind", "group")
            .field("group", true)
            .field("channel", ch)
            .field("channel_slot", slot)
    };
    let voice = |src: u32| Decode::new(ModeId("dmr"), "group call").field("slot", 2).field("kind", "group").field("source", src).field("destination", 100);
    p.push(&[at(1, grant(7, 2, 20)), at(1, voice(7)), at(2, grant(7, 2, 20))]);
    assert_eq!(p.len(), 1, "the grant and the voice are one call");
    let c = p.calls().next().unwrap();
    assert_eq!((c.slot.as_str(), c.channel.as_str(), c.heard, c.state()), ("2", "20", true, "active"));
    // another call is granted a slot whose voice never comes here
    p.push(&[at(3, grant(8, 1, 21)), at(4, grant(8, 1, 21))]);
    assert_eq!(p.len(), 2);
    let c = p.calls().last().unwrap();
    assert!(c.active && c.elsewhere());
    assert_eq!((c.name().as_str(), c.state()), ("DMR TG 100", "other channel"));
}

/// Follow calls moves the receiver to the channel a grant gave: the voice heard there completes the grant's row, and
/// a row whose voice never came says where it was and how to get such calls.
#[test]
fn a_followed_grant_gets_its_voice_after_the_retune() {
    let mut p = CallsPanel::default();
    p.scope(true, Some(ModeId("dmr")), 425.975e6);
    let grant = Decode::new(ModeId("dmr"), "grant")
        .field("slot", 1)
        .field("source", 7)
        .field("destination", 100)
        .field("type", "grant")
        .field("kind", "group")
        .field("group", true)
        .field("channel", 611)
        .field("channel_slot", 1)
        .field("freq_hz", "426387500");
    p.push(&[at(1, grant.clone())]);
    assert!(p.calls().next().unwrap().elsewhere());
    assert_eq!(p.calls().next().unwrap().channel_hz, Some(426.3875e6));
    // the radio retunes to the voice channel: the call goes on there
    p.scope(true, Some(ModeId("dmr")), 426.3875e6);
    let voice = Decode::new(ModeId("dmr"), "group call").field("slot", 1).field("kind", "group").field("source", 7).field("destination", 100);
    p.push(&[at(2, voice)]);
    assert_eq!(p.len(), 1, "{:?}", p.calls().collect::<Vec<_>>());
    let c = p.calls().next().unwrap();
    assert!(c.heard && !c.elsewhere() && c.state() == "active");
    // another mode is another receiver: nothing goes on
    p.push(&[at(3, grant.field("source", 8).field("destination", 200))]);
    p.scope(true, Some(ModeId("p25")), 426.3875e6);
    assert_eq!(p.calls().filter(|c| c.active).count(), 0);
    let t = super::ui::elsewhere_text("611", Some(426.3875e6));
    assert!(t.contains("426.38750 MHz") && t.contains("Follow calls"), "{t}");
    assert!(super::ui::elsewhere_text("611", None).contains("did not say which frequency"));
}

fn caps(slot: &str, group: &str) -> ListenCaps {
    ListenCaps { mode: Some(ModeId("tetra")), slot: Some(slot.into()), group: Some(group.into()) }
}

fn sent(p: &mut CallsPanel) -> Vec<(String, String, bool)> {
    p.take_params().into_iter().map(|s| (s.key, s.value, s.save)).collect()
}

/// Two TETRA group calls overlap: the one played is marked; Listen plays the other one until its slot is quiet;
/// Hold talkgroup keeps to a group; Automatic gives the choice back to the receiver.
#[test]
fn overlapping_tetra_calls_can_be_picked_and_held() {
    let mut p = CallsPanel::default();
    let t0 = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    p.scope(true, Some(ModeId("tetra")), 392.775e6);
    let setup = |id: u32, tg: u32, tn: u8| {
        tetra("TETRA call: set-up").field("call_id", id).field("event", "set-up").field("encrypted", "no").field("talkgroup", tg).field("source", 9000 + id)
            .field("type", "grant").field("this_carrier", "yes").field("channel_slot", tn).field("carrier", 3711)
    };
    p.push(&[at(0, setup(1, 100, 2)), at(0, setup(2, 200, 3))]);
    p.push(&[at(1, tetra("TETRA clear voice on timeslot 2").field("timeslot", 2).field("audio", "start").field("call_id", 1).field("talkgroup", 100))]);
    let rows: Vec<_> = p.calls().map(|c| (c.name(), c.slot.clone(), c.playing, c.state())).collect();
    assert_eq!(
        rows,
        [("TETRA TG 100".to_owned(), "2".to_owned(), true, "active"), ("TETRA TG 200".to_owned(), "3".to_owned(), false, "active")],
        "a grant on the received carrier is a call heard here, not one on another channel"
    );
    let c = caps("0", "0");
    assert_eq!(p.held(&c), Listen::Auto);
    // Listen to the call on timeslot 3: sent now, not kept for the next start
    let other = p.calls().nth(1).unwrap().id;
    p.listen_to(other, &c);
    assert_eq!(sent(&mut p), [("timeslot".into(), "3".into(), false)]);
    assert!(matches!(p.held(&caps("3", "0")), Listen::Call { .. }));
    p.push(&[at(2, tetra("TETRA end of voice").field("timeslot", 2).field("audio", "end").field("duration_s", "1.00").field("voice_frames", 16).field("call_id", 1))]);
    p.push(&[at(2, tetra("TETRA clear voice on timeslot 3").field("timeslot", 3).field("audio", "start").field("call_id", 2))]);
    assert_eq!(p.playing().map(|c| c.id), Some(other));
    // the slot stays held while it is busy, and for LISTEN_LINGER after it went quiet
    p.tick(t0 + Duration::from_secs(4));
    assert!(sent(&mut p).is_empty());
    // the receiver tells the end of the voice on timeslot 3 (a call it hears stays on the air until then)
    p.push(&[at(8, tetra("TETRA end of voice").field("timeslot", 3).field("audio", "end").field("duration_s", "6.00").field("voice_frames", 96).field("call_id", 2))]);
    p.tick(t0 + Duration::from_secs(9));
    p.tick(t0 + Duration::from_secs(9) + LISTEN_LINGER);
    assert_eq!(sent(&mut p), [("timeslot".into(), "0".into(), false)]);
    assert_eq!(p.listen, Listen::Auto);
    // Hold talkgroup 200, then Automatic: both are the user's lasting choice
    p.hold_group(other, &c);
    assert_eq!(sent(&mut p), [("talkgroup".into(), "200".into(), true)]);
    assert_eq!(p.held(&caps("0", "200")), Listen::Group("200".into()));
    p.listen_auto(&caps("0", "200"));
    assert_eq!(sent(&mut p), [("timeslot".into(), "0".into(), true), ("talkgroup".into(), "0".into(), true)]);
    // a hold kept from an earlier run shows from the receiver's settings; a receiver without them has no picks
    assert_eq!(p.held(&caps("2", "0")), Listen::Slot("2".into()));
    assert!(!ListenCaps { mode: Some(ModeId("p25")), slot: None, group: None }.any());
}

/// TETRA tells a transmission only at its voice start and end (a repeated set-up is shown once): both overlapping
/// calls stay on the air in between, the played one keeps its marker, and the other can still be picked with Listen.
#[test]
fn a_long_tetra_transmission_stays_on_the_air_and_listenable() {
    let mut p = CallsPanel::default();
    let t0 = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    p.scope(true, Some(ModeId("tetra")), 392.775e6);
    let setup = |id: u32, tg: u32| tetra("set-up").field("call_id", id).field("event", "set-up").field("encrypted", "no").field("talkgroup", tg);
    p.push(&[at(0, setup(1, 100)), at(0, setup(2, 200))]);
    p.push(&[at(0, tetra("TETRA clear voice on timeslot 2").field("timeslot", 2).field("audio", "start").field("voice", "on").field("call_id", 1))]);
    p.push(&[at(0, tetra("TETRA clear voice on timeslot 3 (not played)").field("timeslot", 3).field("voice", "on").field("call_id", 2))]);
    p.tick(t0 + Duration::from_secs(7));
    let rows: Vec<_> = p.calls().map(|c| (c.name(), c.active, c.playing, c.state())).collect();
    assert_eq!(rows, [("TETRA TG 100".to_owned(), true, true, "active"), ("TETRA TG 200".to_owned(), true, false, "active")]);
    assert_eq!(p.playing().map(|c| c.to.as_str()), Some("100"));
    let other = p.calls().nth(1).unwrap();
    assert!(super::ui::listenable(other, &caps("0", "0")), "the call not played can be picked 7 s in");
    // a minute in, still on the air; the end of the voice ends each call
    p.tick(t0 + Duration::from_secs(60));
    assert!(p.calls().all(|c| c.active) && p.playing().is_some());
    p.push(&[at(61, tetra("TETRA end of voice").field("timeslot", 2).field("audio", "end").field("duration_s", "61.0").field("voice_frames", 999).field("call_id", 1))]);
    p.push(&[at(62, tetra("TETRA end of voice (not played)").field("timeslot", 3).field("duration_s", "62.0").field("voice_frames", 999).field("call_id", 2))]);
    p.tick(t0 + Duration::from_secs(63));
    assert_eq!(p.len(), 2, "the ends join their calls");
    assert!(p.calls().all(|c| !c.active && !c.playing && c.end == End::Done));
    assert!(p.playing().is_none());
}

/// DMR tells a call at its start and at its end only: a 30 s call is active all along and its end joins its row.
/// A call whose end never comes is ended after VOICE_MAX; a decode without `voice` still ends after IDLE.
#[test]
fn a_long_dmr_call_lasts_until_its_end() {
    let mut p = CallsPanel::default();
    let t0 = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    p.scope(true, Some(ModeId("dmr")), 403.774e6);
    let dmr = |slot: u8, tg: u32| Decode::new(ModeId("dmr"), "call").field("slot", slot).field("kind", "group").field("source", 7).field("destination", tg);
    p.push(&[at(0, dmr(1, 9).field("voice", "on")), at(0, dmr(2, 10))]);
    p.tick(t0 + Duration::from_secs(20));
    assert_eq!(p.calls().map(|c| c.active).collect::<Vec<_>>(), [true, false], "the call with voice on goes on");
    p.push(&[at(30, dmr(1, 9).field("duration_s", "30.03").field("voice_frames", 1500))]);
    assert_eq!(p.len(), 2, "the end joins the call");
    let c = p.calls().next().unwrap();
    assert_eq!((c.active, c.end, c.duration_s), (false, End::Done, Some(30.03)));
    // a lost end
    p.push(&[at(100, dmr(1, 11).field("voice", "on"))]);
    p.tick(t0 + Duration::from_secs(100) + VOICE_MAX - Duration::from_secs(1));
    assert!(p.calls().last().unwrap().active);
    p.tick(t0 + Duration::from_secs(101) + VOICE_MAX);
    assert!(!p.calls().last().unwrap().active);
}

/// The fields that `docs/PLUGINS.md` ("Voice calls") gives to the author of a plugin are enough for each mode.
#[test]
fn a_plugin_mode_fills_the_list_with_the_fields_of_the_guide() {
    let mut p = CallsPanel::default();
    let t0 = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    p.scope(true, Some(ModeId("acme_voice")), 433.92e6);
    let call = |src: u32| Decode::new(ModeId("acme_voice"), "call").field("source", src).field("talkgroup", 9);
    p.push(&[at(0, call(7).field("voice", "on"))]);
    p.push(&[at(2, Decode::new(ModeId("acme_voice"), "text message").field("kind", "data").field("source", 7).field("destination", 8))]);
    p.tick(t0 + Duration::from_secs(20));
    let c = p.calls().next().unwrap();
    assert_eq!((p.len(), c.active, c.group, c.from.as_str(), c.to.as_str()), (1, true, true, "7", "9"));
    p.push(&[at(21, call(7).field("duration_s", "20.5"))]);
    let c = p.calls().next().unwrap();
    assert_eq!((p.len(), c.active, c.end, c.duration_s), (1, false, End::Done, Some(20.5)));
    // without `voice` the list ends the call itself
    p.push(&[at(40, call(5))]);
    p.tick(t0 + Duration::from_secs(46));
    assert_eq!(p.calls().map(|c| c.active).collect::<Vec<_>>(), [false, false]);
}

/// A finger-sized list: every call is one tappable row, the details take its place and give it back.
#[test]
fn on_a_phone_a_tap_opens_the_details_and_back_gives_the_list() {
    use egui_kittest::{Harness, kittest::Queryable as _};
    let mut p = CallsPanel::default();
    for i in 0..12 {
        p.push(&[Decode::new(ModeId("dmr"), "group call").field("kind", "group").field("source", 7).field("destination", 100 + i)]);
    }
    assert_eq!(p.len(), 12);
    let mut h = Harness::builder().with_size(egui::vec2(374.0, 560.0)).build_ui_state(
        |ui, p: &mut CallsPanel| {
            crate::widgets::phone_bar::touch_sized(ui);
            p.ui(ui, &ListenCaps::default(), &crate::widgets::empty::Empty::test());
        },
        p,
    );
    let rows = |h: &Harness<'_, CallsPanel>| {
        let on = |n: &egui_kittest::Node<'_>| n.rect().bottom() <= 560.0 && n.rect().height() >= 44.0;
        h.query_all_by_label_contains(" UTC, ").filter(on).count()
    };
    assert!(rows(&h) >= 8, "{} rows are on the screen", rows(&h));
    h.query_all_by_label_contains(" UTC, ").next().unwrap().click();
    h.run();
    assert!(h.query_by_label("Keep (never delete)").is_some() && rows(&h) == 0);
    h.get_by_label("Back to the calls").click();
    h.run();
    assert!(rows(&h) >= 8);
    // the search is one tap away
    assert!(h.query_by_label("Search calls").is_none());
    h.get_by_label("Filter").click();
    h.run();
    assert!(h.query_by_label("Search calls").is_some());
}

/// A plugin's mode is not in the table of outputs: a length ends its call, a message with two ends is no call.
#[test]
fn a_mode_that_was_not_measured_ends_its_call_with_a_length() {
    let mut p = CallsPanel::default();
    let d = |s: &str| Decode::new(ModeId("some_plugin"), s).field("source", 7).field("destination", 9);
    p.push(&[at(0, d("a message"))]);
    assert_eq!(p.len(), 0);
    p.push(&[at(1, d("call").field("voice", "on")), at(5, d("end of call").field("duration_s", "4.0"))]);
    assert_eq!(p.len(), 1);
    let c = p.calls().next().unwrap();
    assert!(!c.active && c.duration_s == Some(4.0));
    // a measured data mode stays without calls
    p.push(&[at(9, Decode::new(ModeId("vdl2"), "x").field("source", 1).field("destination", 2).field("duration_s", "1.0"))]);
    assert_eq!(p.len(), 1);
}
