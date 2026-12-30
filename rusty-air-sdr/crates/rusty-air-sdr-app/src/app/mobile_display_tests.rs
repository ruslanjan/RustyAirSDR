// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The Display pop-up of the phone's spectrum header and its way to the
//! one place of the display settings, Settings > Spectrum and waterfall.

use super::*;
use crate::app::settings_window::Category;

/// `label` inside the width of the phone, after a scroll to it.
fn on_screen(h: &Harness<'static, State>, label: &str) {
    // in Settings the name over a row and its control can both carry it: the control is the last
    let n = h.query_all_by_label(label).last().unwrap_or_else(|| panic!("{label}: not drawn"));
    n.scroll_to_me();
    let r = n.rect();
    assert!(r.left() >= 0.0 && r.right() <= PHONE.x + 0.5, "{label}: inside the screen: {r:?}");
}

#[test]
fn clean_spectrum_sets_the_display_without_changing_tuning() {
    use crate::settings::SourceType;
    let mut h = harness(new_app(), PHONE);
    h.run();
    let before = (h.state().0.s.center, h.state().0.s.offset);
    h.get_by_label("Display").click();
    h.run();
    h.get_by_label("Clean spectrum").click();
    h.run();
    let s = &h.state().0.s;
    assert_eq!((s.center, s.offset), before);
    assert!(s.auto_range && s.prefs.fft_auto && s.spec_avg_s == 0.15);
    assert_eq!(s.colormap, crate::colormap::ColorMap::Blue);
    let app = &mut h.state_mut().0;
    for (kind, driver, zoom, expected, crop) in [
        (SourceType::Device, "airspy", 1.0, 1.0, true),
        (SourceType::Device, "airspyhf", 1.25, 1.0, true),
        (SourceType::Device, "airspyhf", 8.0, 6.4, true),
        (SourceType::RtlUsb, "", 1.0, 1.0, false),
        (SourceType::File, "airspy", 1.0, 1.0, false),
    ] {
        (app.s.source.kind, app.s.source.device_driver, app.s.zoom) = (kind, driver.into(), zoom);
        app.s.prefs.middle_80 = false;
        app.clean_spectrum();
        app.clean_spectrum();
        assert_eq!((app.s.zoom, app.crop_edges()), (expected, crop));
    }
}

#[test]
fn phone_display_can_limit_and_restore_the_live_band() {
    let mut app = new_app();
    app.s.source.kind = crate::settings::SourceType::RtlUsb;
    app.s.center = 100e6;
    app.snap = Arc::new(Snapshot {
        running: true, center: 100e6, sample_rate: 2.4e6, spectrum: vec![-90.0; 4096], ..Snapshot::default()
    });
    let mut h = harness(app, PHONE);
    h.run();
    h.get_by_label("Display").click();
    h.run();
    for width in [1.92e6, 2.4e6] {
        on_screen(&h, "Use middle 80%");
        h.get_by_label("Use middle 80%").click();
        h.run();
        h.run();
        assert_eq!(h.state().0.geom.view.unwrap().rate, width);
    }
}

#[test]
fn the_display_pop_up_keeps_what_is_used_while_looking() {
    let mut h = harness(new_app(), PHONE);
    h.run();
    h.get_by_label("Display").click();
    h.run();
    for label in
        ["Peak hold", "Labels", "Spectrum averaging", "Waterfall contrast", "Waterfall speed", "1 / s", "Colours", "All display settings…"]
    {
        on_screen(&h, label);
    }
    // the rest is in Settings, and the levels and the floor beside the spectrum
    for gone in ["FFT size", "Noise floor", "Levels per row", "Waterfall smoothing", "Mark faint signals", "Automatic levels"] {
        assert!(h.query_by_label(gone).is_none(), "{gone} is not in the pop-up");
    }
    let s = &h.state().0.s;
    assert!(s.auto_range && s.waterfall == crate::widgets::waterfall_look::WfLook::default());
    // a slower waterfall: one row a second, then what each row holds
    h.get_by_label("1 / s").click();
    h.run();
    h.get_by_label("Average").click();
    h.run();
    let w = h.state().0.s.waterfall;
    assert!(w.row_rate == 1.0 && w.combine == crate::widgets::waterfall_rate::RowCombine::Mean);
}

#[test]
fn all_display_settings_opens_the_spectrum_page_of_settings() {
    let mut h = harness(new_app(), PHONE);
    h.run();
    h.get_by_label("Display").click();
    h.run();
    let b = h.get_by_label("All display settings…");
    b.scroll_to_me();
    assert!(b.rect().height() >= 18.0, "big enough to tap: {:?}", b.rect());
    b.click();
    h.run();
    h.run();
    let w = &h.state().0.settings_window;
    assert!(w.open && w.cat == Category::Spectrum && w.search.is_empty());
    // the settings that left the pop-up are on that page, and work from a tap
    for label in ["FFT size", "Noise floor", "Levels per row", "Waterfall smoothing", "Mark faint signals"] {
        on_screen(&h, label);
    }
    assert!(h.state().0.s.faint_marks && h.state().0.s.waterfall.per_row, "on by default");
    for label in ["Mark faint signals", "Levels per row"] {
        let n = h.query_all_by_label(label).last().unwrap();
        n.scroll_to_me();
        h.run();
        h.query_all_by_label(label).last().unwrap().click();
        h.run();
    }
    let s = &h.state().0.s;
    assert!(!s.faint_marks, "faint marks off");
    assert!(!s.waterfall.per_row, "levels per row off");
    // the FFT size: a combo box in Settings, Automatic too
    for (open, pick) in [("Automatic", "4096"), ("4096", "65536"), ("65536", "Automatic")] {
        h.get_by_value(open).scroll_to_me();
        h.run();
        h.get_by_value(open).click();
        h.run();
        h.get_by_label(pick).scroll_to_me();
        h.run();
        h.get_by_label(pick).click();
        h.run();
        if let Ok(n) = pick.parse::<usize>() {
            let s = &h.state().0.s;
            assert!(s.fft_size == n && !s.prefs.fft_auto);
        }
    }
    assert!(h.state().0.s.prefs.fft_auto);
}

/// Settings > Radio > Gain draws the stages of the open radio, as the left
/// panel does, on the desktop and on the phone.
#[test]
fn the_settings_gain_row_shows_the_stages_of_the_radio() {
    use rusty_air_sdr_core::GainStage;
    for size in [vec2(1400.0, 840.0), PHONE] {
        let mut app = new_app();
        let gain_stages = vec![
            GainStage::new("hackrf.lna", "LNA", (0.0, 40.0), 8.0, "dB", 16.0),
            GainStage::new("hackrf.vga", "VGA", (0.0, 62.0), 2.0, "dB", 20.0),
        ];
        app.snap = Arc::new(Snapshot { running: true, sample_rate: 2.4e6, gain_stages, ..Snapshot::default() });
        (app.s.gain_auto, app.settings_window.open, app.settings_window.cat) = (false, true, Category::Radio);
        let mut h = harness(app, size);
        h.run();
        for label in ["LNA", "VGA"] {
            // the left panel draws them too on the desktop
            let n = h.query_all_by_label(label).count();
            assert!(n >= if size == PHONE { 1 } else { 2 }, "{size:?}: {label} in the Settings row: {n}");
        }
        assert!(h.state().0.s.stage_gains.is_empty(), "drawing alone changes no stage");
    }
}

/// A stage in the hands of the radio's own AGC says "auto", not a number the
/// radio did not give, on the desktop and on the phone.
#[test]
fn a_stage_under_the_radio_s_agc_says_auto() {
    use rusty_air_sdr_core::GainStage;
    for size in [vec2(1400.0, 840.0), PHONE] {
        let mut app = new_app();
        let mut lna = GainStage::new("airspy.lna", "LNA", (0.0, 14.0), 1.0, "", 0.0);
        lna.auto = true;
        let vga = GainStage::new("airspy.vga", "VGA", (0.0, 15.0), 1.0, "", 5.0);
        app.snap = Arc::new(Snapshot { running: true, sample_rate: 2.5e6, gain_stages: vec![lna, vga], ..Snapshot::default() });
        (app.s.gain_auto, app.settings_window.open, app.settings_window.cat) = (true, true, Category::Radio);
        let mut h = harness(app, size);
        h.run();
        let autos = h.query_all_by(|n| n.value().as_deref() == Some("auto")).count();
        // the left panel draws them too on the desktop; the VGA keeps its number
        let want = if size == PHONE { 1 } else { 2 };
        assert_eq!(autos, want, "{size:?}: only the LNA says auto");
        let values: Vec<String> = h.query_all_by(|n| n.value().is_some()).filter_map(|n| n.value()).collect();
        assert!(values.iter().any(|v| v.trim_end_matches(".0") == "5"), "{size:?}: {values:?}");
    }
}
