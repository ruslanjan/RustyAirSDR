// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;

fn dec(mode: ModeId, text: &str) -> Decode {
    Decode::new(mode, text)
}

#[test]
fn ring_drops_oldest() {
    let mut log = DecodeLog::new(3, |m| m.0);
    for i in 0..5 {
        log.push(dec(ModeId("ais"), &format!("ship {i}")));
    }
    assert_eq!(log.len(), 3);
    assert_eq!(log.dropped, 2);
    assert_eq!(log.row(0).unwrap().decode.summary, "ship 2");
    assert_eq!(log.row(2).unwrap().decode.summary, "ship 4");
    assert_eq!(log.find(3).unwrap().decode.summary, "ship 2");
    assert!(log.find(1).is_none());
    log.clear();
    assert_eq!(log.len(), 0);
}

#[test]
fn cap_can_change() {
    let mut log = DecodeLog::new(MAX_ROWS, |m| m.0);
    log.extend((0..5003).map(|i| dec(ModeId("adsb"), &i.to_string())));
    assert_eq!(log.len(), 5003, "the default keeps more than 5000 rows");
    assert_eq!(log.dropped, 0);
    log.set_cap(5000);
    assert_eq!((log.len(), log.dropped), (5000, 3));
    assert_eq!(log.row(0).unwrap().decode.summary, "3");
    assert_eq!(log.find(4).unwrap().decode.summary, "3");
    log.set_cap(1_000_000);
    log.push(dec(ModeId("adsb"), "next"));
    assert_eq!(log.len(), 5001);
}

#[test]
fn search_keeps_newest_matches_and_handles_evictions() {
    let mut log = DecodeLog::new(6, |m| m.0);
    let row = || dec(ModeId("ais"), "ship");
    log.extend((0..6).map(|_| row()));
    assert!(log.search("SHIP", None, 2));
    assert_eq!(log.ids(), &[5, 6]);
    assert_eq!(
        log.rows.iter().filter(|r| r.search.get().is_some()).count(),
        2
    );
    log.push(row());
    assert!(log.search("SHIP", None, 2));
    assert_eq!(log.ids(), &[4, 5, 6, 7]);
    log.set_cap(3);
    assert!(!log.search("SHIP", None, 2));
    assert_eq!(log.ids(), &[5, 6, 7]);
    log.set_cap(6);
    log.extend((0..4).map(|_| row()));
    assert!(log.search("SHIP", None, 2));
    assert_eq!(log.ids(), &[10, 11]);
    assert!(!log.search("SHIP", None, usize::MAX));
    assert_eq!(log.ids(), &[6, 7, 8, 9, 10, 11]);
}

#[test]
fn mode_changes_and_unicode_filters_restart_unfinished_searches() {
    let mut log = DecodeLog::new(6, |_| "ADS-B");
    let mode = ModeId("monitor");
    let row = || dec(ModeId("adsb"), "M\u{dc}NCHEN").field("Stra\u{df}e", "Gr\u{dc}n");
    log.push_in(row(), mode);
    log.push(row());
    log.push_in(row(), mode);
    assert!(!log.search("", None, 10));
    assert!(log.rows.iter().all(|r| r.search.get().is_none()));
    assert!(log.search("absent", None, 1));
    let query = "ads-b M\u{fc}nchen stra\u{df}e=gr\u{fc}n";
    assert!(log.search(query, None, 2));
    assert_eq!(log.ids(), &[2, 3]);
    assert!(!log.search(query, Some(mode), 3));
    assert_eq!(log.ids(), &[1, 3]);
    log.clear_mode(ModeId("adsb"));
    assert!(log.ids().is_empty());
    assert!(!log.search("", None, 2));
    assert_eq!(log.ids(), &[1, 3]);
    assert_eq!(log.find(3).unwrap().id, 3);
    assert!(log.find(2).is_none());
    log.clear();
    log.push(row());
    assert!(!log.search("", None, 2));
    assert_eq!(log.ids(), &[4]);
}

#[test]
fn lookup_survives_gaps_larger_than_a_32_bit_index() {
    let mut log = DecodeLog::new(3, |m| m.0);
    log.push(dec(ModeId("ais"), "first"));
    log.next_id = 1 << 34;
    log.push(dec(ModeId("ais"), "later"));
    assert_eq!(log.find(1 << 34).unwrap().decode.summary, "later");
}
