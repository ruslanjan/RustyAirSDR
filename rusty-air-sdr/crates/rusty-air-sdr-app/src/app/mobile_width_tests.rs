// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Narrow desktop windows: the top bar, the spectrum's header and the status
//! bar wrap instead of cutting their controls off. The phone draws none of
//! them: its own header wraps (`the_spectrum_header_has_the_desktop_switches`).

use super::*;

/// Every widget named `label` lies inside a window of `size`.
fn inside(h: &Harness<'static, State>, label: &str, size: egui::Vec2) {
    let all: Vec<_> = h.query_all_by_label(label).map(|n| n.rect()).collect();
    assert!(!all.is_empty(), "{label} is drawn");
    for r in all {
        assert!(r.left() >= -0.5 && r.right() <= size.x + 0.5 && r.bottom() <= size.y + 0.5 && r.width() > 1.0, "{label} cut off: {r:?}");
    }
}

fn dmr_window(size: egui::Vec2) -> Harness<'static, State> {
    let mut app = new_app();
    app.s.mode = ModeId("dmr");
    let mut h = harness(app, size);
    h.run();
    h.run();
    h
}

#[test]
fn a_1024_window_reaches_every_control_of_the_bars() {
    let size = vec2(1024.0, 700.0);
    let h = dmr_window(size);
    assert!(!h.state().0.mobile.on);
    for label in ["Settings", "Mute", "Memory", "Labels", "Identify all", "Identify", "Pick", "Spectrum", "Whole span", "Follow calls", "Full view"] {
        inside(&h, label, size);
    }
    // the status bar: the readings wrap beside the clock, none under it
    inside(&h, "decodes 0", size);
    // the second half of the top bar is on a row of its own, under Modes
    let modes = h.get_by_label("Modes").rect();
    let mute = h.get_by_label("Mute").rect();
    assert!(mute.top() > modes.bottom(), "wrapped: {modes:?} {mute:?}");
}

#[test]
fn a_wide_window_keeps_the_top_bar_on_one_row() {
    let size = vec2(1600.0, 900.0);
    let h = dmr_window(size);
    let modes = h.get_by_label("Modes").rect();
    let mute = h.get_by_label("Mute").rect();
    assert!(mute.top() < modes.bottom() && mute.left() > modes.right(), "one row: {modes:?} {mute:?}");
    inside(&h, "Settings", size);
}

#[test]
fn the_phone_has_none_of_the_desktop_bars() {
    let h = dmr_window(PHONE);
    assert!(h.state().0.mobile.on);
    assert!(h.query_by_label("Memory").is_none(), "desktop bars on the phone");
    for label in ["Pick", "Display", "Whole span", "Follow calls"] {
        inside(&h, label, PHONE);
    }
}

/// The narrowest phones, and the common ones with a 1080 pixel screen.
const NARROW: [egui::Vec2; 2] = [vec2(320.0, 568.0), vec2(360.0, 780.0)];

#[test]
fn a_narrow_phone_shows_the_whole_width_of_the_radio_tab() {
    use crate::settings::SourceType as S;
    let mut bad = Vec::new();
    for size in NARROW {
        for kind in [S::TestSignal, S::File, S::RtlTcp, S::RtlUsb, S::Device] {
            for running in [false, true] {
                let mut app = new_app();
                app.mobile.tab = PhoneTab::Radio;
                app.s.source.kind = kind;
                app.snap = std::sync::Arc::new(rusty_air_sdr_engine::Snapshot { running, ..Default::default() });
                let mut h = harness(app, size);
                h.run();
                h.run();
                for label in ["More", "Refresh", "Copy diagnostics", "Radios…", "Record IQ", "Record audio", "Keep recording", "Recorder…"] {
                    let r = h.get_by_label(label).rect();
                    if r.left() < 0.0 || r.right() > size.x {
                        bad.push(format!("{} wide, {kind:?}, running {running}: {label} {r:?}", size.x));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn the_iq_file_window_fits_a_small_phone() {
    let dir = std::env::temp_dir().join(format!("rasdr_iq_window_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("Recordings")).expect("folder");
    for i in 0..20 {
        std::fs::write(dir.join(format!("Recordings/rusty_air_sdr_wfm_98.000MHz_2.4Msps_20261223-0850{i:02}.cs8")), b"iq").expect("file");
    }
    std::fs::write(dir.join("Recordings/rusty_air_sdr_audio_wfm_98.000MHz_1.wav"), b"sound").expect("file");
    for size in NARROW {
        let mut h = harness(new_app(), size);
        h.run();
        h.state_mut().0.open_file_list(dir.clone());
        h.run();
        h.run();
        inside(&h, "Read the folder again", size);
        inside(&h, "Open IQ file", size);
        // an older Android without the storage permission
        assert!(h.query_by_label_contains("Allow the storage access").is_none());
        h.state_mut().0.mobile.no_access = true;
        h.run();
        inside(&h, "Allow the storage access…", size);
        h.state_mut().0.mobile.no_access = false;
        h.run();
        let rows = h.query_all_by_label_contains("20261223-0850").filter(|n| n.rect().bottom() <= size.y).count();
        assert!(rows >= 4, "{rows} rows at {size:?}");
        assert!(h.query_by_label_contains("audio_wfm").is_none(), "sound is not in the list");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_side_panel_that_gave_way_gets_its_width_back() {
    let (wide, narrow) = (vec2(1500.0, 860.0), vec2(1000.0, 860.0));
    let mut h = dmr_window(wide);
    let left = |h: &Harness<'static, State>| h.get_by_label("<<").rect().right();
    let before = left(&h);
    h.set_size(narrow);
    h.run();
    h.run();
    assert!(left(&h) < before - 20.0, "the panel gives way: {before} {}", left(&h));
    h.set_size(wide);
    h.run();
    h.run();
    assert!((left(&h) - before).abs() < 2.0, "{before} {}", left(&h));
}

#[test]
fn wide_settings_of_a_mode_stay_in_a_narrow_right_panel() {
    use rusty_air_sdr_core::{Param, ParamKind};
    for (w, stacked) in [(680.0, true), (844.0, true), (1024.0, true), (1800.0, false)] {
        let mut app = new_app();
        app.s.mode = ModeId("nfm");
        app.tab = crate::app::Tab::Params;
        let choice = ParamKind::Choice(["6.25 kHz", "12.5 kHz", "25 kHz", "custom"].map(String::from).to_vec());
        let params = vec![Param::new("bw", "Channel width", "25 kHz", choice)];
        app.snap = std::sync::Arc::new(rusty_air_sdr_engine::Snapshot { running: true, mode: Some(ModeId("nfm")), params, ..Default::default() });
        let mut h = harness(app, vec2(w, 700.0));
        h.run();
        h.run();
        let (name, last) = (h.get_by_label("Channel width").rect(), h.get_by_label("custom").rect());
        assert!(last.right() <= w && name.left() > w - 420.0, "{w}: {name:?} {last:?}");
        assert_eq!(last.top() > name.bottom(), stacked, "{w}: {name:?} {last:?}");
        assert!(h.get_by_label("Reset this mode").rect().left() > w - if stacked { 304.0 } else { 420.0 }, "not under the spectrum");
    }
}
