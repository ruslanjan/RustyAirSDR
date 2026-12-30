// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The decodes of the frame in which the receiver stops or goes to another frequency.

use super::*;

const MODE: Option<ModeId> = Some(ModeId("dmr"));

fn dmr(src: u32) -> Decode {
    Decode::new(ModeId("dmr"), "call").field("slot", 1).field("source", src).field("destination", 9)
}

fn rows(p: &CallsPanel) -> Vec<(&str, bool, End)> {
    p.calls().map(|c| (c.from.as_str(), c.active, c.end)).collect()
}

#[test]
fn dmr_hand_tuning_keeps_the_call_until_the_engine_leaves_the_signal() {
    let mut p = CallsPanel::default();
    let on = || dmr(1).field("voice", "on");
    p.take(&[on()], true, MODE, 430e6);
    for hz in [1500.0, 2500.0] {
        p.take(&[], true, MODE, 430e6 + hz);
        assert_eq!(rows(&p), [("1", true, End::Open)], "{hz}");
    }
    p.take(&[on()], true, MODE, 430e6 + 2500.0);
    assert_eq!(p.len(), 1);
    // Relative to the start of this signal, not to the preceding step.
    p.take(&[dmr(1).field("duration_s", "2.00"), on()], true, MODE, 430e6 + 2501.0);
    assert_eq!(rows(&p), [("1", false, End::Done), ("1", true, End::Open)]);
}

#[test]
fn the_end_that_comes_with_a_retune_is_of_the_call_before() {
    let mut p = CallsPanel::default();
    p.take(&[dmr(1).field("voice", "on")], true, MODE, 430e6);
    let end = dmr(1).field("duration_s", "2.00");
    p.take(&[end, dmr(2).field("voice", "on")], true, MODE, 431e6);
    assert_eq!(rows(&p), [("1", false, End::Done), ("2", true, End::Open)]);
    // a small step of the dial, or a radio that was lost: the frequency stays, and the end ends the row
    p.take(&[dmr(2).field("duration_s", "1.00")], true, MODE, 431e6 + 100.0);
    assert_eq!(rows(&p)[1], ("2", false, End::Done));
}

#[test]
fn a_wide_slot_end_does_not_move_the_new_primary_call_before_a_retune() {
    let mut p = CallsPanel::default();
    let mode = Some(ModeId("tetra"));
    let call = |id: u32| Decode::new(ModeId("tetra"), "voice").field("call_id", id).field("timeslot", 2);
    let wide = || call(8).field("wide_freq_hz", 410_325_000);
    p.take(&[wide().field("voice", "on")], true, mode, 410.0e6);
    p.take(&[call(9).field("voice", "on").field("audio", "start"), wide().field("duration_s", 2)], true, mode, 410.1e6);
    assert_eq!(p.len(), 2);
    assert_eq!(p.playing().unwrap().call_id, "9");
    assert_eq!(p.calls().next().unwrap().end, End::Done);
}

/// P25 phase 2 tells the grant of a call on another channel again after each retune or start: that is one call, and
/// its length is not known here.
#[test]
fn a_call_on_another_channel_goes_on_after_a_retune_or_a_start() {
    let mode = Some(ModeId("p25_phase_2"));
    let grant = |s: u64, src: u32| {
        let mut d = Decode::new(ModeId("p25_phase_2"), "grant").field("type", "grant").field("group", true);
        d.time = std::time::UNIX_EPOCH + Duration::from_secs(1_800_000_000 + s);
        d.field("tg", 100).field("src", src).field("channel", "1-20").field("freq_hz", 851_000_000)
    };
    let mut p = CallsPanel::default();
    p.take(&[grant(0, 7)], true, mode, 850e6);
    p.tick(std::time::UNIX_EPOCH + Duration::from_secs(1_800_000_009));
    p.take(&[grant(9, 7)], true, mode, 850.1e6);
    p.take(&[], false, mode, 850.1e6);
    p.take(&[grant(18, 7)], true, mode, 850.1e6);
    assert_eq!(p.len(), 1, "{:?}", rows(&p));
    let c = p.calls().next().unwrap();
    assert_eq!((c.active, super::ui::length_of(c).as_str()), (true, "-"));
    // another caller, and the same one much later, are other calls
    p.take(&[grant(19, 8)], true, mode, 850.1e6);
    p.take(&[grant(200, 7)], true, mode, 850.2e6);
    assert_eq!(p.len(), 3, "{:?}", rows(&p));
}

/// Grants without a call identifier, 50 s apart, were one call after a retune: the updates of P25 phase 1 name no source.
#[test]
fn a_later_grant_of_the_group_after_a_retune_is_another_call() {
    let mode = Some(ModeId("p25"));
    let grant = |s: u64, src: &str, id: &str, hz: &str| {
        let mut d = Decode::new(ModeId("p25"), "grant").field("type", "grant").field("tg", 100).field("channel_id", "1-20");
        d.time = std::time::UNIX_EPOCH + Duration::from_secs(1_800_000_000 + s);
        for (k, v) in [("src", src), ("call_id", id), ("freq_hz", hz)].into_iter().filter(|f| !f.1.is_empty()) {
            d = d.field(k, v);
        }
        d
    };
    // the calls after a first grant, a silence, a retune and a second grant
    let calls = |a: Decode, b: Decode| {
        let mut p = CallsPanel::default();
        p.take(&[a], true, mode, 850e6);
        p.tick(std::time::UNIX_EPOCH + Duration::from_secs(1_800_000_007));
        p.take(&[], true, mode, 850.1e6);
        p.take(&[b], true, mode, 850.1e6);
        p.len()
    };
    assert_eq!(calls(grant(0, "", "", ""), grant(50, "", "", "")), 2, "no source in both");
    assert_eq!(calls(grant(0, "7", "", ""), grant(50, "7", "", "")), 2);
    assert_eq!(calls(grant(0, "7", "", ""), grant(8, "", "", "")), 1, "an update names no source");
    assert_eq!(calls(grant(0, "7", "", ""), grant(8, "8", "", "")), 2);
    assert_eq!(calls(grant(0, "7", "3", ""), grant(50, "7", "3", "")), 1, "the network's identifier");
    assert_eq!(calls(grant(0, "7", "3", ""), grant(50, "", "3", "")), 2, "an unknown source ties for a short time only");
    assert_eq!(calls(grant(0, "7", "3", ""), grant(70, "7", "3", "")), 2);
    // the same channel number on another frequency is another site
    assert_eq!(calls(grant(0, "7", "", "851000000"), grant(8, "7", "", "852000000")), 2);
    assert_eq!(calls(grant(0, "7", "", "851000000"), grant(8, "7", "", "")), 1);

    // The receiver followed a grant before its idle timeout. A later update must still
    // check the original channel and use the whole 10 s window, including after idle.
    for (seconds, hz, want) in [(8, "851000000", 1), (2, "852000000", 2), (11, "851000000", 2)] {
        let mut p = CallsPanel::default();
        p.take(&[grant(0, "7", "", "851000000")], true, mode, 850e6);
        p.take(&[], true, mode, 850.1e6);
        p.tick(std::time::UNIX_EPOCH + Duration::from_secs(1_800_000_000 + seconds));
        p.take(&[grant(seconds, "7", "", hz)], true, mode, 850.1e6);
        assert_eq!(p.len(), want, "{seconds} s, {hz} Hz");
    }
}

/// Without an end the length was the time until the list gave up, or went back to 0:00: a silence, a stop and a retune
/// now all leave the length of the sound, or none.
#[test]
fn a_call_without_an_end_has_the_length_of_its_sound_or_none() {
    let t0 = std::time::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    for sound in [None, Some(3.0)] {
        for how in ["silence", "stop", "retune"] {
            let mut p = CallsPanel::with_desk(super::desk::CallDesk::default());
            let mut d = dmr(1);
            d.time = t0;
            p.take(&[d], true, MODE, 430e6);
            p.tick(t0 + Duration::from_secs(4));
            assert_eq!(super::ui::length_of(p.calls().next().unwrap()), "0:04");
            let id = p.calls().next().unwrap().id;
            if let Some(secs) = sound {
                p.desk.as_ref().unwrap().lock().tapes.insert(id, super::desk::Tape { secs, ..Default::default() });
            }
            match how {
                "stop" => p.take(&[], false, MODE, 430e6),
                "retune" => p.take(&[], true, MODE, 431e6),
                _ => {}
            }
            p.tick(t0 + Duration::from_secs(6));
            let want = if sound.is_some() { "0:03" } else { "-" };
            assert_eq!(super::ui::length_of(p.calls().next().unwrap()), want, "{how}");
            // the recorder lets go of the sound
            p.desk.as_ref().unwrap().lock().tapes.clear();
            p.tick(t0 + Duration::from_secs(600));
            assert_eq!(super::ui::length_of(p.calls().next().unwrap()), want, "{how}, later");
        }
    }
}

#[test]
fn a_call_without_a_length_is_last_and_has_an_empty_cell() {
    let mut p = CallsPanel::default();
    let grant = Decode::new(ModeId("dmr"), "grant").field("type", "grant").field("slot", 2).field("source", 5).field("destination", 6);
    let mut old = grant.field("channel", 20).field("duration_s", "30");
    old.time -= Duration::from_secs(60);
    p.push(&[old, dmr(1).field("duration_s", "0")]);
    p.sort = Sort::Longest;
    let csv = p.csv();
    let rows: Vec<Vec<&str>> = csv.lines().skip(1).map(|l| l.split(',').collect()).collect();
    assert_eq!(rows.iter().map(|r| (r[3], r[5])).collect::<Vec<_>>(), [("1", "0.00"), ("5", "")]);
}

#[test]
fn a_call_that_comes_late_after_a_stop_is_over() {
    let mut p = CallsPanel::default();
    p.take(&[], true, MODE, 430e6);
    p.take(&[], false, MODE, 430e6);
    p.take(&[dmr(1).field("voice", "on")], false, MODE, 430e6);
    assert_eq!(rows(&p), [("1", false, End::Open)]);
}

/// A short call of the new frequency also ends in the frame: what started before that end is of the new frequency.
#[test]
fn a_short_call_after_a_retune_leaves_the_others_on_the_air() {
    let mut p = CallsPanel::default();
    let on = |src| dmr(src).field("voice", "on");
    let other = |src: u32| Decode::new(ModeId("dmr"), "call").field("slot", 2).field("source", src).field("destination", 7);
    p.take(&[on(1)], true, MODE, 430e6);
    let ended = |src, s: &str| dmr(src).field("duration_s", s);
    p.take(&[ended(1, "2.00"), on(2), other(3).field("voice", "on"), ended(2, "0.10")], true, MODE, 431e6);
    assert_eq!(rows(&p), [("1", false, End::Done), ("2", false, End::Done), ("3", true, End::Open)]);
    // both slots end with the retune
    p.take(&[on(4), ended(4, "1.00"), other(3).field("duration_s", "2.00"), on(5)], true, MODE, 432e6);
    assert_eq!(rows(&p)[2..], [("3", false, End::Done), ("4", false, End::Done), ("5", true, End::Open)]);
}

/// A step of 100 Hz ends a D-STAR call and joins the rest of it late, without the header that has the names. Whose call
/// that is, nobody knows: the row has no names until the call sends them, never those of the call before.
#[test]
fn a_call_after_a_fine_tuning_step_never_gets_the_names_of_the_one_before() {
    let mode = Some(ModeId("d_star"));
    let late = || Decode::new(ModeId("d_star"), "starts").field("my", "?").field("ur", "?").field("voice", "on").field("late_entry", "true");
    let call = |my: &str, ur: &str| Decode::new(ModeId("d_star"), "call").field("my", my).field("ur", ur);
    let end = |d: Decode| d.field("voice_frames", 50).field("duration_s", "1.00");
    let names = |p: &CallsPanel| p.calls().map(|c| format!("{}>{}", c.from, c.to)).collect::<Vec<_>>();
    for step in [0.0, 100.0, 12_500.0] {
        let hz = 145.6e6 + step;
        let mut p = CallsPanel::default();
        p.take(&[call("LY1TST", "CQCQCQ").field("voice", "on")], true, mode, 145.6e6);
        p.take(&[end(call("LY1TST", "CQCQCQ"))], true, mode, hz);
        p.take(&[late()], true, mode, hz);
        p.take(&[late()], true, mode, hz);
        assert_eq!(names(&p), ["LY1TST>CQCQCQ", ">"], "{step}: one row for the rest");
        // a chain of steps
        p.take(&[end(late())], true, mode, hz + 100.0);
        p.take(&[late()], true, mode, hz + 100.0);
        assert_eq!(names(&p), ["LY1TST>CQCQCQ", ">", ">"], "{step}");
        // one name, then both
        p.take(&[call("N0CALL", "?")], true, mode, hz + 100.0);
        assert_eq!(names(&p)[2], "N0CALL>", "{step}");
        p.take(&[end(call("N0CALL", "ECHO"))], true, mode, hz + 100.0);
        assert_eq!(names(&p), ["LY1TST>CQCQCQ", ">", "N0CALL>ECHO"], "{step}");
        assert!(p.calls().all(|c| c.end == End::Done), "{step}");
    }
}
