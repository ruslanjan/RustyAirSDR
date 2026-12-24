// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the decode list.

use super::*;
use rusty_air_sdr_core::ModeId;
use super::export::{to_json, write_json_lines};
use serde_json::Value;
use std::time::{Duration, UNIX_EPOCH};

fn dec(mode: ModeId, s: &str) -> Decode {
    let mut d = Decode::new(mode, s).field("mmsi", 244_123_456);
    d.time = UNIX_EPOCH + Duration::from_secs(1_796_652_187);
    d
}

#[test]
fn ring_drops_oldest() {
    let mut log = DecodeLog::new(3);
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
    let mut log = DecodeLog::new(MAX_ROWS);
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
fn matches_follow_new_and_dropped_rows() {
    let mut p = DecodePanel::default();
    p.log.set_cap(4);
    p.filter = "klm".into();
    for i in 0..3 {
        p.log.push(dec(ModeId("adsb"), &format!("KLM{i}")));
        p.log.push(dec(ModeId("adsb"), &format!("SAS{i}")));
    }
    // the 4 rows left: KLM1 SAS1 KLM2 SAS2
    let shown = |p: &mut DecodePanel| -> Vec<String> {
        let ids: Vec<u64> = p.visible().iter().copied().collect();
        ids.iter().map(|&id| p.log.find(id).unwrap().decode.summary.clone()).collect()
    };
    assert_eq!(shown(&mut p), ["KLM1", "KLM2"]);
    p.log.push(dec(ModeId("adsb"), "KLM3"));
    p.log.push(dec(ModeId("adsb"), "x"));
    assert_eq!(shown(&mut p), ["KLM2", "KLM3"]);
    p.filter = "sas".into();
    assert_eq!(shown(&mut p), ["SAS2"]);
    p.clear();
    assert!(shown(&mut p).is_empty());
    p.log.push(dec(ModeId("adsb"), "SAS9"));
    assert_eq!(shown(&mut p), ["SAS9"]);
}

#[test]
fn filter() {
    let mut log = DecodeLog::new(10);
    log.push(dec(ModeId("ais"), "MMSI 244123456 TITANIC"));
    log.push(dec(ModeId("adsb"), "KLM123 FL350"));
    log.push(dec(ModeId("pocsag"), "Hello pager"));
    assert_eq!(log.filtered(""), vec![0, 1, 2]);
    assert_eq!(log.filtered("klm"), vec![1]);
    assert_eq!(log.filtered("ADS-B fl350"), vec![1]);
    assert_eq!(log.filtered("ais titanic"), vec![0]);
    assert_eq!(log.filtered("mmsi=244"), vec![0, 1, 2]);
    assert!(log.filtered("nothing").is_empty());
    assert!(matches("abc", &[]));
}

#[test]
fn json_lines() {
    let d = dec(ModeId("ais"), "ship \"A\"").at(54.5, 25.25);
    let mut out = Vec::new();
    let n = write_json_lines(&mut out, [&d, &dec(ModeId("nfm"), "x")], false).unwrap();
    assert_eq!(n, 2);
    let text = String::from_utf8(out).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2);
    let v: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(v["mode"], "AIS");
    assert_eq!(v["summary"], "ship \"A\"");
    assert_eq!(v["time"], "2026-12-07T14:03:07.000Z");
    assert_eq!(v["fields"]["mmsi"], "244123456");
    assert_eq!(v["position"]["lat"], 54.5);
    let v2: Value = serde_json::from_str(lines[1]).unwrap();
    assert!(v2.get("position").is_none());
}

#[test]
fn json_lines_with_raw_hex() {
    let d = dec(ModeId("ais"), "x").with_raw(vec![0x14, 0xAB]);
    let plain = dec(ModeId("nfm"), "y");
    assert_eq!(to_json(&d, true)["raw_hex"], "14AB");
    assert!(to_json(&d, false).get("raw_hex").is_none());
    assert!(to_json(&plain, true).get("raw_hex").is_none());
    // a receiver's own hex field counts too
    let hexf = dec(ModeId("adsb"), "z").field("hex", "8d4840d6");
    assert_eq!(to_json(&hexf, true)["raw_hex"], "8D4840D6");
}

#[test]
fn selected_row_shows_the_raw_bytes() {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    let mut panel = DecodePanel::default();
    panel.log.push(dec(ModeId("ais"), "ship").with_raw(b"\x14\xABhello".to_vec()));
    panel.log.push(dec(ModeId("nfm"), "no bytes"));
    panel.selected = Some(1);
    let mut harness = Harness::builder().with_size(egui::vec2(900.0, 700.0)).build_ui_state(|ui, p: &mut DecodePanel| p.ui(ui, &Empty::test()), panel);
    harness.run();
    harness.get_by_label("Raw bytes (7)");
    harness.get_by_label("Copy hex");
    // a decode without bytes has no hex view
    harness.state_mut().selected = Some(2);
    harness.run();
    assert!(harness.query_by_label_contains("Raw bytes").is_none());
}

/// Clear takes the rows of one mode out of the middle of the log: the others stay found by their id, new rows come up,
/// and "All modes" shows what is left.
#[test]
fn clear_of_one_mode_keeps_the_table_whole() {
    let mut p = DecodePanel::default();
    let shown = |p: &mut DecodePanel| -> Vec<String> {
        let ids: Vec<u64> = p.visible().iter().copied().collect();
        ids.iter().map(|&id| p.log.find(id).expect("a row for each id").decode.summary.clone()).collect()
    };
    let add = |p: &mut DecodePanel, mode, from: usize, to: usize| (from..to).for_each(|i| p.log.push(dec(ModeId(mode), &format!("{mode} {i}"))));
    add(&mut p, "ais", 0, 2);
    add(&mut p, "pocsag", 0, 5);
    add(&mut p, "ais", 2, 4);
    p.mode = Some(ModeId("pocsag"));
    assert_eq!(shown(&mut p).len(), 5);
    p.selected = p.visible().back().copied();
    p.clear();
    assert!(p.selected.is_none() && shown(&mut p).is_empty() && p.count() == 0);
    add(&mut p, "pocsag", 5, 8);
    assert_eq!(shown(&mut p), ["pocsag 5", "pocsag 6", "pocsag 7"]);
    assert_eq!(p.count(), 3);
    // the row a click selects is the row shown
    p.selected = p.visible().back().copied();
    assert_eq!(p.log.find(p.selected.unwrap()).unwrap().decode.summary, "pocsag 7");
    p.all_modes = true;
    assert_eq!(shown(&mut p), ["ais 0", "ais 1", "ais 2", "ais 3", "pocsag 5", "pocsag 6", "pocsag 7"]);
    p.all_modes = false;
    p.mode = Some(ModeId("ais"));
    assert_eq!(shown(&mut p).len(), 4);
    // "Clear all" is every mode
    p.clear_all();
    assert!(p.log.len() == 0 && shown(&mut p).is_empty());
}

#[test]
fn a_long_message_goes_on_in_the_second_line() {
    assert_eq!(split_line("CQ K1ABC FN42", 40), ("CQ K1ABC FN42", ""));
    assert_eq!(split_line("CQ K1ABC FN42", 10), ("CQ K1ABC", " FN42"));
    assert_eq!(split_line("ABCDEFGH", 3), ("ABC", "DEFGH"));
    assert_eq!(split_line("\u{4f60}\u{597d}\u{5417}", 4), ("\u{4f60}\u{597d}", "\u{5417}"));
}

#[test]
fn all_modes_off_closes_a_row_of_another_mode() {
    use egui_kittest::{Harness, kittest::Queryable as _};
    let mut p = DecodePanel::default();
    p.log.push(dec(ModeId("ais"), "a ship"));
    p.log.push(dec(ModeId("pocsag"), "a page"));
    p.show_mode(ModeId("pocsag"));
    (p.all_modes, p.selected) = (true, Some(1));
    let mut h = Harness::new_ui_state(|ui, p: &mut DecodePanel| p.ui(ui, &crate::widgets::empty::Empty::test()), p);
    h.get_by_label("All modes").click();
    h.run();
    assert!(!h.state().all_modes && h.state().selected.is_none());
}

#[test]
fn on_a_phone_a_message_opens_in_place_of_the_list() {
    use egui_kittest::{Harness, kittest::Queryable as _};
    let mut p = DecodePanel::default();
    p.log.push(dec(ModeId("ais"), "a ship"));
    p.show_mode(ModeId("ais"));
    p.selected = Some(1);
    let mut h = Harness::builder().with_size(egui::vec2(828.0, 160.0)).build_ui_state(
        |ui, p: &mut DecodePanel| {
            crate::widgets::phone_bar::touch_sized(ui);
            p.ui(ui, &crate::widgets::empty::Empty::test());
        },
        p,
    );
    h.run();
    assert!(h.query_by_label("a ship").is_some() && h.query_by_label("Filter decodes").is_none());
    h.get_by_label("Back to the messages").click();
    h.run();
    assert!(h.state().selected.is_none() && h.query_by_label("Filter decodes").is_some());
}
