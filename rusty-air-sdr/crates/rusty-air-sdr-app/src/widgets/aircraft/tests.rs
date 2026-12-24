// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the Aircraft tab: reading the decodes of each aviation mode,
//! merging them into one aircraft, prediction, the table order, drawing.

use super::store::{AircraftStore, Report};
use super::*;
use rusty_air_sdr_core::ModeId;
use std::time::{Duration, UNIX_EPOCH};

fn at(d: Decode, t: f64) -> Decode {
    Decode { time: UNIX_EPOCH + Duration::from_secs_f64(t), ..d }
}

fn adsb(icao: &str, t: f64) -> Decode {
    at(
        Decode::new(ModeId("adsb"), "x")
            .field("icao", icao)
            .field("message", "airborne position")
            .field("callsign", "BAW123")
            .field("altitude_ft", 37000)
            .field("speed_kt", "450")
            .field("track_deg", "90")
            .field("squawk", "1000")
            .field("hex", "8D4CA1B2FFFFFF")
            .at(51.0, 0.0),
        t,
    )
}

#[test]
fn reads_adsb() {
    let r = Report::of(&adsb("4ca1b2", 100.0)).unwrap();
    assert_eq!(r.icao.as_deref(), Some("4CA1B2"));
    assert_eq!(r.callsign.as_deref(), Some("BAW123"));
    assert_eq!(r.alt_ft, Some(37000.0));
    assert_eq!(r.speed_kt, Some(450.0));
    assert_eq!(r.track_deg, Some(90.0));
    assert_eq!(r.squawk.as_deref(), Some("1000"));
    assert_eq!(r.position, Some((51.0, 0.0)));
    // other modes are not aircraft
    assert!(Report::of(&Decode::new(ModeId("ais"), "x").field("icao", "4CA1B2")).is_none());
}

#[test]
fn adsb_on_ground_holds_for_every_message() {
    // the tracker marks every line of a taxiing aircraft, not only its surface positions
    let id = Decode::new(ModeId("adsb"), "x").field("icao", "4CA1B2").field("message", "identification").field("on_ground", true);
    assert!(Report::of(&id).unwrap().on_ground);
    let air = Decode::new(ModeId("adsb"), "x").field("icao", "4CA1B2").field("message", "identification").field("on_ground", false);
    assert!(!Report::of(&air).unwrap().on_ground);
}

#[test]
fn adsb_landing_and_take_off_drop_stale_values() {
    let mut s = AircraftStore::default();
    let line = |g: bool, alt: Option<i32>, speed: Option<&str>, msg: &str| {
        let mut d = Decode::new(ModeId("adsb"), "x").field("icao", "4CA1B2").field("message", msg).field("on_ground", g);
        if let Some(a) = alt {
            d = d.field("altitude_ft", a);
        }
        if let Some(v) = speed {
            d = d.field("speed_kt", v).field("track_deg", "90").field("vrate_fpm", -640);
        }
        Report::of(&d).unwrap()
    };
    s.add("adsb", 1.0, line(false, Some(1500), Some("140"), "velocity"));
    // landing: the tracker sends no altitude and the taxi speed only
    s.add("adsb", 2.0, line(true, None, None, "surface position"));
    let a = s.iter().next().unwrap();
    assert!(a.on_ground && a.alt_ft.is_none() && a.speed_kt.is_none() && a.track_deg.is_none() && a.vrate_fpm.is_none());
    s.add("adsb", 3.0, line(true, None, Some("20"), "surface position"));
    // an ident while taxiing keeps the ground state and the taxi speed
    s.add("adsb", 4.0, line(true, None, Some("20"), "identification"));
    let a = s.iter().next().unwrap();
    assert!(a.on_ground && a.speed_kt == Some(20.0));
    // take-off: the taxi speed goes, the new altitude comes in
    s.add("adsb", 5.0, line(false, Some(500), None, "airborne position"));
    let a = s.iter().next().unwrap();
    assert!(!a.on_ground && a.speed_kt.is_none() && a.track_deg.is_none() && a.alt_ft == Some(500.0));
}

#[test]
fn reads_other_aviation_modes() {
    // VDL2: the source address when the source is an aircraft, never the ground station's
    let v = Decode::new(ModeId("vdl2"), "x").field("src", "4CA1B2").field("src_type", "aircraft").field("dst", "123456").field("dst_type", "ground (DEL)").field("reg", ".G-ABCD");
    let r = Report::of(&v).unwrap();
    assert_eq!(r.icao.as_deref(), Some("4CA1B2"));
    assert_eq!(r.registration.as_deref(), Some("G-ABCD"));
    let up = Decode::new(ModeId("vdl2"), "x").field("src", "123456").field("src_type", "ground (DEL)").field("dst", "ABCDEF").field("dst_type", "aircraft");
    assert_eq!(Report::of(&up).unwrap().icao.as_deref(), Some("ABCDEF"));
    // UAT: "hex" is the frame, "address" the aircraft
    let u = Decode::new(ModeId("uat"), "x").field("hex", "00112233445566").field("address", "A1B2C3").field("altitude_ft", "5000");
    assert_eq!(Report::of(&u).unwrap().icao.as_deref(), Some("A1B2C3"));
    // ADS-L: metres and km/h
    let l = Decode::new(ModeId("ads_l"), "x").field("address", "3E1234").field("alt_m", "1000").field("speed_kmh", "185.2").field("climb_ms", "1");
    let r = Report::of(&l).unwrap();
    assert!((r.alt_ft.unwrap() - 3280.8).abs() < 0.1);
    assert!((r.speed_kt.unwrap() - 100.0).abs() < 0.01);
    assert!((r.vrate_fpm.unwrap() - 196.85).abs() < 0.01);
    // ACARS: registration, flight and the text
    let a = Decode::new(ModeId("acars"), "x").field("reg", "G-ABCD").field("flight", "BA0123").field("label", "H1").field("text", "HELLO");
    let r = Report::of(&a).unwrap();
    assert_eq!(r.icao, None);
    assert_eq!(r.message, Some(("H1".into(), "HELLO".into())));
    // a decode that names no aircraft
    assert!(Report::of(&Decode::new(ModeId("acars"), "x").field("text", "x")).is_none());
}

#[test]
fn merges_by_registration() {
    let mut s = AircraftStore::default();
    // ACARS first: only the registration
    s.feed(&[at(Decode::new(ModeId("acars"), "x").field("reg", "G-ABCD").field("text", "ONE"), 10.0)]);
    assert!(s.get("reg:G-ABCD").is_some());
    // VDL2 names the address and the registration: the rows become one
    s.feed(&[at(Decode::new(ModeId("vdl2"), "x").field("src", "4CA1B2").field("src_type", "aircraft").field("reg", "G-ABCD").field("text", "TWO"), 20.0)]);
    assert_eq!(s.len(), 1);
    // ACARS again: the registration lands on the address's row
    s.feed(&[at(Decode::new(ModeId("acars"), "x").field("reg", "G-ABCD").field("text", "THREE"), 30.0)]);
    s.feed(&[adsb("4CA1B2", 40.0)]);
    assert_eq!(s.len(), 1);
    let a = s.get("icao:4CA1B2").unwrap();
    assert_eq!(a.key, "icao:4CA1B2");
    assert_eq!(a.registration.as_deref(), Some("G-ABCD"));
    assert_eq!(a.callsign.as_deref(), Some("BAW123"));
    assert_eq!(a.count, 4);
    assert_eq!(a.first_seen, 10.0);
    assert_eq!(a.modes, ["acars", "vdl2", "adsb"]);
    let texts: Vec<&str> = a.messages.iter().map(|m| m.text.as_str()).collect();
    assert_eq!(texts, ["ONE", "TWO", "THREE"]);
    assert_eq!(a.trail.len(), 1);
}

#[test]
fn trail_prediction_purge() {
    let mut s = AircraftStore::default();
    s.feed(&[adsb("4CA1B2", 100.0), adsb("4CA1B2", 101.0)]);
    let a = s.get("icao:4CA1B2").unwrap();
    // the same point twice is one fix, at the later time
    assert_eq!(a.trail.len(), 1);
    assert_eq!(a.trail[0].t, 101.0);
    // 450 kt east for 60 s: 13.9 km east
    let (la, lo) = a.predicted(161.0, 60.0).unwrap();
    let (km, brg) = great_circle(51.0, 0.0, la, lo);
    assert!((km - 13.89).abs() < 0.05, "{km}");
    assert!((brg - 90.0).abs() < 0.5);
    assert!(a.predicted(162.0, 60.0).is_none(), "too old");
    s.purge(200.0, 60.0);
    assert!(s.is_empty());
}

#[test]
fn emergency_and_units() {
    let mut s = AircraftStore::default();
    s.feed(&[at(Decode::new(ModeId("adsb"), "x").field("icao", "AAAAAA").field("squawk", "7700"), 1.0)]);
    assert_eq!(s.get("icao:AAAAAA").unwrap().emergency(), Some("emergency"));
    assert_eq!(Units::Metric.alt(37000.0), "11278 m");
    assert_eq!(Units::Aviation.speed(450.0), "450 kt");
    assert_eq!(Units::Metric.speed(450.0), "833 km/h");
    assert_eq!(Units::Aviation.dist(185.2), "100.0 nm");
    assert!(is_aviation("vdl2") && !is_aviation("dmr"));
}

#[test]
fn table_sorts_and_filters() {
    let mut p = AircraftPanel::default();
    p.feed(&[adsb("000001", 10.0)]);
    p.feed(&[at(Decode::new(ModeId("adsb"), "x").field("icao", "000002").field("altitude_ft", 1000).field("callsign", "EZY1"), 20.0)]);
    p.sort = (Col::Alt, false);
    let keys: Vec<&str> = p.rows(None, 30.0).iter().map(|a| a.key.as_str()).collect();
    assert_eq!(keys, ["icao:000001", "icao:000002"]);
    p.sort = (Col::Callsign, true);
    let keys: Vec<&str> = p.rows(None, 30.0).iter().map(|a| a.key.as_str()).collect();
    assert_eq!(keys, ["icao:000001", "icao:000002"]); // BAW123 before EZY1
    p.filter = "ezy".into();
    assert_eq!(p.rows(None, 30.0).len(), 1);
}

#[test]
fn labels() {
    let mut s = AircraftStore::default();
    s.feed(&[adsb("4CA1B2", 1.0)]);
    let a = s.get("icao:4CA1B2").unwrap();
    let st = AircraftSettings::default();
    assert_eq!(map::label_lines(a, &st), ["BAW123", "11278 m  833 km/h", "sqk 1000"]);
    assert_eq!(map::label_lines(a, &AircraftSettings { labels: Labels::Name, ..st.clone() }), ["BAW123"]);
    assert!(map::label_lines(a, &AircraftSettings { labels: Labels::Off, ..st }).is_empty());
}

/// The whole tab draws, in each view, with and without a pick and a station.
#[test]
fn draws() {
    let mut p = AircraftPanel::default();
    let now = now_unix();
    p.feed(&[adsb("4CA1B2", now - 2.0), adsb("4CA1B3", now - 1.0)]);
    p.feed(&[at(Decode::new(ModeId("acars"), "x").field("reg", "G-ABCD").field("text", "HI"), now)]);
    crate::widgets::tile_map::with(|t| t.set_download(false));
    let ctx = egui::Context::default();
    for view in [AcView::MapAndTable, AcView::Map, AcView::Table] {
        for station in [None, Some((51.5, -0.1))] {
            let mut s = AircraftSettings { view, ..Default::default() };
            p.selected = Some("icao:4CA1B2".into());
            let out = ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0))), ..Default::default() }, |ui| {
                p.ui(ui, &mut s, station, false, &crate::widgets::empty::Empty::test());
            });
            let mut td = out.textures_delta;
            td.clear();
            if view != AcView::Table {
                assert!(s.map.is_some());
            }
        }
    }
}

/// The phone layout: the map and the list draw, the options fold away.
#[test]
fn draws_on_a_phone() {
    crate::widgets::tile_map::with(|t| t.set_download(false));
    let mut p = AircraftPanel { phone: true, ..Default::default() };
    let now = now_unix();
    p.feed(&[adsb("4CA1B2", now - 1.0)]);
    let ctx = egui::Context::default();
    let mut s = AircraftSettings::default();
    for view in [AcView::Map, AcView::Table] {
        p.phone_view = view;
        let out = ctx.run_ui(
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(390.0, 700.0))), ..Default::default() },
            |ui| p.ui(ui, &mut s, Some((51.5, -0.1)), false, &crate::widgets::empty::Empty::test()),
        );
        let mut td = out.textures_delta;
        td.clear();
    }
    assert!(s.map.is_some());
    assert_eq!(phone::PHONE_COLS[0], Col::Name);
}
