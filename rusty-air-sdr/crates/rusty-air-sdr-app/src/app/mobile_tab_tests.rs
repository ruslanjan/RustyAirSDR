// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;

#[test]
fn simtx_switch_is_on_the_more_tab() {
    let mut h = harness(new_app(), PHONE);
    h.run();
    h.get_by_label("More").click();
    h.run();
    let real = h.get_by_label("Real radio").rect();
    assert!(real.height() >= 44.0, "a finger needs 44 points: {real:?}");
    h.get_by_label("SimTX game").click();
    h.run();
    assert!(h.state().0.simtx_on());
    assert!(h.query_by_label("SimTX settings").is_some());
    h.get_by_label("Real radio").click();
    h.run();
    assert!(!h.state().0.simtx_on());
}

#[test]
fn satellite_passes_open_from_the_more_tab_with_touch_sized_buttons() {
    let mut h = harness(new_app(), PHONE);
    h.run();
    h.get_by_label("More").click();
    h.run();
    h.get_by_label("Satellite passes").click();
    h.run();
    let up = h.get_by_label("Update orbits").rect();
    assert!(up.height() >= 44.0 && up.right() <= PHONE.x, "a finger needs 44 points, inside the screen: {up:?}");
    assert!(h.query_by_label("Only what my setup can hear").is_some(), "the filters are on the main page");
    let take = h.get_by_label("Take every listed pass").rect();
    assert!(take.right() <= PHONE.x, "beside the filters, inside the screen: {take:?}");
    h.get_by_label("Advanced").click();
    h.run();
    let dl = h.get_by_label("Download from Celestrak").rect();
    assert!(dl.height() >= 44.0 && dl.right() <= PHONE.x, "{dl:?}");
    assert!(h.query_by_label("Automatic update").is_some() && h.query_by_label("Back to passes").is_some());
}

#[test]
fn notch_filters_are_on_the_radio_tab() {
    let mut app = new_app();
    let controls = rusty_air_sdr_core::SourceControls { fm_notch: true, dab_notch: true, ..Default::default() };
    app.snap = Arc::new(Snapshot { running: true, controls: Some(controls), ..Snapshot::default() });
    let mut h = harness(app, PHONE);
    h.run();
    h.get_by_label("Radio").click();
    h.run();
    h.get_by_label("FM notch (88-108 MHz)").scroll_to_me();
    h.run();
    let fm = h.get_by_label("FM notch (88-108 MHz)").rect();
    assert!(fm.right() <= PHONE.x + 0.5 && fm.height() >= 22.0, "inside the screen, finger sized: {fm:?}");
    h.get_by_label("FM notch (88-108 MHz)").click();
    h.run();
    h.get_by_label("DAB notch (174-240 MHz)").click();
    h.run();
    let r = &h.state().0.s.radio;
    assert!(r.fm_notch && r.dab_notch);
}

#[test]
fn the_spectrum_header_has_the_desktop_switches() {
    let mut app = new_app();
    app.s.mode = ModeId("dmr");
    let mut h = harness(app, PHONE);
    h.run();
    assert_eq!(h.state().0.mobile.tab, PhoneTab::Spectrum);
    for label in ["Identify all", "Identify", "Pick", "Display", "Whole span", "Follow calls"] {
        let r = h.get_by_label(label).rect();
        assert!(r.right() <= PHONE.x + 0.5 && r.height() >= 34.0, "{label}: inside the screen, finger sized: {r:?}");
    }
    // Follow calls brings Whole span with it, as on the desktop
    h.get_by_label("Follow calls").click();
    h.run();
    assert!(h.state().0.s.follow_calls && h.state().0.s.whole_span);
    h.get_by_label("Whole span: on").click();
    h.run();
    assert!(!h.state().0.s.follow_calls && !h.state().0.s.whole_span);
    h.get_by_label("Pick").click();
    h.run();
    assert!(h.state().0.identify_tool);
    // the settings of the picture open from a tap
    h.get_by_label("Display").click();
    h.run();
    assert!(h.query_by_label("Peak hold").is_some());
}

/// P25 and NXDN control channels: Follow calls is in the phone's spectrum header too (finger sized, on the screen), and
/// it stays on when Whole span goes off (the grants of the control channel do not need it).
#[test]
fn follow_calls_on_the_phone_for_p25_and_nxdn() {
    for mode in ["p25", "nxdn"] {
        let mut app = new_app();
        app.s.mode = ModeId(mode);
        let mut h = harness(app, PHONE);
        h.run();
        let r = h.get_by_label("Follow calls").rect();
        assert!(r.right() <= PHONE.x + 0.5 && r.height() >= 34.0, "{mode}: inside the screen, finger sized: {r:?}");
        h.get_by_label("Follow calls").click();
        h.run();
        assert!(h.state().0.s.follow_calls && h.state().0.s.whole_span, "{mode}");
        h.get_by_label("Whole span: on").click();
        h.run();
        assert!(h.state().0.s.follow_calls && !h.state().0.s.whole_span, "{mode}");
        assert!(h.query_by_label("Follow calls: on").is_some(), "{mode}");
    }
}

/// finger sized and inside the screen, a scan tunes the radio to the first channel, and a found service plays from a tap.
#[test]
fn band_scan_on_the_phone() {
    let mut app = new_app();
    app.s.mode = ModeId("dab");
    app.s.center = 100e6;
    app.s.source.kind = crate::settings::SourceType::RtlUsb;
    app.snap = Arc::new(Snapshot { running: true, mode: Some(ModeId("dab")), ..Snapshot::default() });
    let mut h = harness(app, PHONE);
    h.run();
    h.get_by_label("Results").click();
    h.run();
    h.get_by_label("Settings").click();
    h.run();
    h.get_by_label("Band scan: find multiplexes…").click();
    h.run();
    let r = h.get_by_label("Start band scan").rect();
    assert!(r.height() >= 44.0 && r.right() <= PHONE.x + 0.5, "finger sized, inside the screen: {r:?}");
    h.get_by_label("Start band scan").click();
    h.run();
    assert!(h.state().0.extras.band_scan.running());
    assert_eq!(h.state().0.s.center, 174.928e6, "5A first");
    h.get_by_label("Stop band scan").click();
    h.run();
    assert!(!h.state().0.extras.band_scan.running());
    assert_eq!(h.state().0.s.center, 100e6, "nothing found: back where it was");

    let svc = crate::widgets::band_scan::Service { name: "Radio 4".into(), id: "C224".into(), info: "DAB+".into() };
    let found = crate::widgets::band_scan::Found { label: "12C".into(), hz: 227.36e6, name: "BBC".into(), services: vec![svc], ..Default::default() };
    h.state_mut().0.extras.band_scan.found.push(found);
    h.run();
    let p = h.get_by_label("Play Radio 4").rect();
    assert!(p.height() >= 44.0 && p.right() <= PHONE.x + 0.5, "{p:?}");
    h.get_by_label("Play Radio 4").click();
    h.run();
    let s = &h.state().0.s;
    assert_eq!(s.center, 227.36e6);
    assert_eq!(s.params.get("dab").and_then(|p| p.get("service")).map(String::as_str), Some("C224"));

    // in DVB the DAB results (and their Play) are not offered, and say why
    h.state_mut().0.s.mode = ModeId("dvb");
    h.state_mut().0.snap = Arc::new(Snapshot { running: true, mode: Some(ModeId("dvb")), ..Snapshot::default() });
    h.run();
    assert!(h.query_by_label("Play Radio 4").is_none());
    h.get_by_label("The last band scan was in DAB: its results are not shown here.");
}

#[test]
fn the_recordings_folder_is_told_on_the_radio_tab() {
    let mut app = new_app();
    app.mobile.tab = PhoneTab::Radio;
    let mut h = harness(app, PHONE);
    h.run();
    // a touch screen has no hover text: the folder is a line of its own, in the width of the phone
    let line = h.get_by_label_contains("Saved in ").rect();
    assert!(line.left() >= 0.0 && line.right() <= PHONE.x, "{line:?}");
    let open = h.get_by_label("Open folder").rect();
    assert!(open.height() >= 30.0 && open.right() <= PHONE.x && open.top() > line.top(), "{open:?}");
}
