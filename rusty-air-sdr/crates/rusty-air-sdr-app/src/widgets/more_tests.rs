// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of Radio settings and the Tuner
//! section: headless frames, and the commands that a click sends.

use crate::settings::{Settings, SourceType};
use crate::widgets::radio_settings::{RadioUi, radio_settings};
use crate::widgets::tuner::{TunerUi, rate_row, second_mode};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use rusty_air_sdr_core::{DirectSampling, ModeId};
use rusty_air_sdr_engine::{Command, SecondSpec, Snapshot};

/// The combo box that shows `text`.
fn combo<'a, S>(h: &'a Harness<'_, S>, text: &'a str) -> egui_kittest::Node<'a> {
    h.get_by(move |n| n.role() == Role::ComboBox && n.value().is_some_and(|v| v == text))
}

fn snap_rtl() -> Snapshot {
    Snapshot {
        controls: Some(rusty_air_sdr_core::SourceControls { bias_tee: true, ppm: true, rtl: true, offset_tuning: true, amp: true, amp_on: false, ..Default::default() }),
        rates: vec![1.024e6, 2.048e6, 2.4e6],
        auto_rate: 2.0e6,
        rate_note: Some("the radio runs at 2.048 Msps".into()),
        ..Snapshot::default()
    }
}

type RadioState = (Settings, RadioUi, Vec<Command>);

#[test]
fn radio_settings_send_their_commands() {
    let snap = snap_rtl();
    let mut s = Settings::default();
    s.source.kind = SourceType::RtlUsb;
    let mut h = Harness::builder().with_size(egui::vec2(400.0, 900.0)).build_ui_state(
        move |ui, (s, r, out): &mut RadioState| {
            radio_settings(ui, s, &snap, r, out);
        },
        (s, RadioUi::default(), Vec::new()),
    );
    h.run();
    for l in ["Frequency correction", "Direct sampling (HF)", "Offset tuning", "Treat as DXpatrol SDR", "Converter (up-converter / LNB)"] {
        h.get_by_label(l);
    }
    h.get_by_label("RTL AGC (chip gain)").click();
    h.run();
    match h.state().2.last() {
        Some(Command::SetRadioSettings(r)) => assert!(r.rtl_agc),
        other => panic!("{other:?}"),
    }
    h.get_by_label("Tuner AGC").click();
    h.run();
    assert!(!h.state().0.gain_auto);
    // a converter of the list
    combo(&h, "None").click();
    h.run();
    h.get_by_label("Ham It Up / Ham It Up Plus (125 MHz up)").click();
    h.run();
    match h.state().2.last() {
        Some(Command::SetRadioSettings(r)) => assert!(r.converter.active() && r.converter.lo_hz == 125e6),
        other => panic!("{other:?}"),
    }
    h.get_by_label_contains("antenna 98.000000 MHz -> up-converter");
    // the calibration asks for a running receiver
    h.get_by_label("Calibrate...").click();
    h.run();
    h.get_by_label("Not with a converter in front of the radio.");
    // a preset keeps the settings and the ppm
    h.state_mut().0.radio.direct_sampling = DirectSampling::Q;
    h.state_mut().0.ppm = 3.0;
    h.state_mut().1.preset_name = "HF".into();
    h.run();
    h.get_by_label("Save").click();
    h.run();
    assert_eq!(h.state().0.radio_presets.len(), 1);
    h.state_mut().0.radio.direct_sampling = DirectSampling::Off;
    h.state_mut().0.ppm = 0.0;
    h.run();
    combo(&h, "Load (1)").click();
    h.run();
    h.get_by_label("HF").click();
    h.run();
    assert_eq!(h.state().0.radio.direct_sampling, DirectSampling::Q);
    assert_eq!(h.state().0.ppm, 3.0);
}

type TunerState = (Settings, TunerUi, Vec<Command>);

#[test]
fn tuner_reports_actual_rtl_rate_and_usable_bandwidth() {
    let active = rusty_air_sdr_core::SourceKind::RtlUsb { index: 0 };
    let mut snap = snap_rtl();
    snap.running = true;
    snap.sample_rate = 2.4e6;
    snap.asked_rate = 2.0e6;
    let mut h = Harness::builder().with_size(egui::vec2(320.0, 300.0)).build_ui_state(
        move |ui, (s, _, out): &mut TunerState| rate_row(ui, s, &snap, Some(&active), out),
        (Settings::default(), TunerUi::default(), Vec::new()),
    );
    h.run();
    h.get_by_label("Live 2.4 Msps · 1.8 MHz usable");
    combo(&h, "Auto (2.4 Msps)").click();
    h.run();
    h.get_by_label("1.024 Msps · 768 kHz usable").click();
    h.run();
    assert!(matches!(h.state().2.last(), Some(Command::SetSampleRate(Some(r))) if *r == 1.024e6));
}

#[test]
fn tuner_rate_and_second_mode() {
    let snap = snap_rtl();
    let mut h = Harness::builder().with_size(egui::vec2(420.0, 500.0)).build_ui_state(
        move |ui, (s, t, out): &mut TunerState| {
            rate_row(ui, s, &snap, None, out);
            second_mode(ui, s, &snap, t, out);
        },
        (Settings::default(), TunerUi::default(), Vec::new()),
    );
    h.run();
    h.get_by_label("the radio runs at 2.048 Msps");
    combo(&h, "Auto (2 Msps)").click();
    h.run();
    h.get_by_label("2.4 Msps").click();
    h.run();
    assert!(matches!(h.state().2.last(), Some(Command::SetSampleRate(Some(r))) if *r == 2.4e6));
    assert_eq!(h.state().0.sample_rate, Some(2.4e6));
    h.get_by_label("Second mode").click();
    h.run();
    h.get_by_label("Play its sound").click();
    h.run();
    assert!(h.state().2.len() == 1, "a stopped second mode waits for Run");
    h.get_by_label("Run").click();
    h.run();
    let spec = SecondSpec { mode: ModeId("ais"), freq: 162e6, audio: true, call: false };
    assert!(matches!(h.state().2.last(), Some(Command::SetSecondMode(Some(x))) if *x == spec));
    h.get_by_label_contains("Second: ");
    // AIS at 162 MHz is far from the capture of this test: the pop-up says so before Run
    h.get_by_label_contains("Does not fit");
}

/// The mode list of the pop-up was a drop-down of its own: egui keeps one pop-up open, so opening the list closed the
/// Second mode pop-up and the mode could not be changed.
#[test]
fn the_second_mode_can_be_changed_in_its_pop_up() {
    let mut s = Settings::default();
    s.second.mode = ModeId("am");
    let snap = snap_rtl();
    let mut h = Harness::builder().with_size(egui::vec2(420.0, 700.0)).build_ui_state(
        move |ui, (s, t, out): &mut TunerState| second_mode(ui, s, &snap, t, out),
        (s, TunerUi::default(), Vec::new()),
    );
    h.run();
    h.get_by_label("Second mode").click();
    h.run();
    let shown = |id| rusty_air_sdr_modes::registry::name(ModeId(id));
    combo(&h, shown("am")).click();
    h.run();
    h.get_by_label("Play its sound");
    // the search box has the keyboard, and finds a mode by its other name
    assert!(h.get_by_label("Search modes").is_focused());
    h.get_by_label("Search modes").type_text("nbfm");
    h.run();
    h.get_by_label(shown("nfm")).click();
    h.run();
    assert_eq!(h.state().0.second.mode, ModeId("nfm"));
    assert!(h.query_by_label("Search modes").is_none(), "a choice closes the list");
    h.get_by_label("Play its sound");
    // the button closes the list too, and changes nothing
    combo(&h, shown("nfm")).click();
    h.run();
    h.get_by_label("Search modes");
    combo(&h, shown("nfm")).click();
    h.run();
    assert!(h.query_by_label("Search modes").is_none());
    assert_eq!(h.state().0.second.mode, ModeId("nfm"));
    h.get_by_label("Run").click();
    h.run();
    assert!(matches!(h.state().2.last(), Some(Command::SetSecondMode(Some(x))) if x.mode == ModeId("nfm")));
}

/// The default of the new mode is mostly outside the captured band: a second mode that ran stopped when its mode changed.
#[test]
fn a_new_second_mode_keeps_a_frequency_that_fits() {
    let default = |m| rusty_air_sdr_modes::registry::info(ModeId(m)).expect("a mode").default_frequency;
    let (ais, nfm) = (default("ais"), default("nfm"));
    // the centre and the rate of the capture, the frequency before, and after
    for (center, rate, before, after) in [
        (100e6, 2.4e6, 100.3e6, 100.3e6), // it fits, the default does not
        (nfm, 2.4e6, nfm + 0.3e6, nfm + 0.3e6), // both fit: the user's own stays
        (nfm, 2.4e6, 100.3e6, nfm), // only the default fits
        (100e6, 2.4e6, ais, nfm), // neither fits: the default of the old mode goes
        (100e6, 2.4e6, 95e6, 95e6), // neither fits: the user's own stays
        (ais, 2.4e6, ais, ais), // the default of the old mode, but the new one does not fit
        (300e6, 900e6, ais, nfm), // both defaults fit
    ] {
        assert_eq!(freq_after_picks(center, rate, before, &["ais", "nfm"]), after, "{center} {before}");
    }
}

/// AIS and ADS-B are on the same channels everywhere: on the frequency of another mode they decode nothing.
#[test]
fn a_new_second_mode_with_fixed_channels_goes_to_them() {
    let default = |m| rusty_air_sdr_modes::registry::info(ModeId(m)).expect("a mode").default_frequency;
    let (ais, adsb, nfm, aprs) = (default("ais"), default("adsb"), default("nfm"), default("aprs"));
    for (center, rate, before, picks, after) in [
        (ais, 2.4e6, 161.8e6, &["nfm", "ais"][..], ais),
        (adsb, 2.4e6, 1090.5e6, &["nfm", "adsb"], adsb),
        (100e6, 2.4e6, 100.3e6, &["nfm", "ais"], 100.3e6), // its channels do not fit
        (aprs, 2.4e6, 144.8e6, &["nfm", "aprs"], 144.8e6), // another channel in each region
        // the default of AIS stays while ADS-B does not fit: it is not the user's own at the next pick
        (300e6, 900e6, ais, &["ais", "adsb", "nfm"], nfm),
        (300e6, 900e6, 161.8e6, &["nfm", "ais", "adsb", "nfm"], nfm),
        (300e6, 900e6, 161.8e6, &["ais", "adsb", "nfm"], 161.8e6),
    ] {
        assert_eq!(freq_after_picks(center, rate, before, picks), after, "{center} {before} {picks:?}");
    }
}

/// The frequency of a second mode that runs on `freq` with the first mode of `modes`, after the user picked the others.
fn freq_after_picks(center: f64, rate: f64, freq: f64, modes: &[&'static str]) -> f64 {
    let name = |m| rusty_air_sdr_modes::registry::name(ModeId(m));
    let second = crate::widgets::tuner::SecondForm { on: true, mode: ModeId(modes[0]), freq, audio: true };
    let s = Settings { second, ..Settings::default() };
    let snap = Snapshot { center, sample_rate: rate, running: true, ..Snapshot::default() };
    let mut h = Harness::builder().with_size(egui::vec2(420.0, 700.0)).build_ui_state(
        move |ui, (s, t, out): &mut TunerState| second_mode(ui, s, &snap, t, out),
        (s, TunerUi::default(), Vec::new()),
    );
    h.run();
    h.get_by_label_contains("Second: ").click();
    h.run();
    for pick in modes.windows(2) {
        combo(&h, name(pick[0])).click();
        h.run();
        h.get_by_label("Search modes").type_text(name(pick[1]));
        h.run();
        h.get_by_label(name(pick[1])).click();
        h.run();
        let spec = SecondSpec { mode: ModeId(pick[1]), freq: h.state().0.second.freq, audio: true, call: false };
        assert!(matches!(h.state().2.last(), Some(Command::SetSecondMode(Some(x))) if *x == spec), "{:?}", h.state().2);
    }
    let after = h.state().0.second.freq;
    assert_eq!(h.query_by_label_contains("Does not fit").is_none(), (after - center).abs() < 0.45 * rate);
    after
}

#[test]
fn manual_rate_and_fit_check() {
    use crate::widgets::tuner::{manual_rate, second_fit};
    assert_eq!(manual_rate("2.4"), Some(2.4e6));
    assert_eq!(manual_rate(" 0,25 "), Some(0.25e6));
    assert_eq!(manual_rate("0"), None);
    assert_eq!(manual_rate("500"), None);
    assert_eq!(manual_rate("fast"), None);
    assert!(second_fit(100e6, 2e6, 100.5e6).is_ok_and(|t| t.starts_with("Fits: 0.500 MHz")));
    assert!(second_fit(100e6, 2e6, 101.5e6).is_err());
    assert!(second_fit(100e6, 0.0, 100e6).is_err());

    let snap = snap_rtl();
    let mut h = Harness::builder().with_size(egui::vec2(420.0, 300.0)).build_ui_state(
        move |ui, (s, _t, out): &mut TunerState| rate_row(ui, s, &snap, None, out),
        (Settings::default(), TunerUi::default(), Vec::new()),
    );
    h.run();
    assert!(h.query_by_label("Set").is_none());
    combo(&h, "Auto (2 Msps)").click();
    h.run();
    h.get_by_label("Manual…").click();
    h.run();
    h.get_by(|n| n.role() == egui::accesskit::Role::TextInput).focus();
    h.run();
    h.get_by(|n| n.role() == egui::accesskit::Role::TextInput).type_text("1.2");
    h.run();
    h.get_by_label("Set").click();
    h.run();
    assert_eq!(h.state().0.sample_rate, Some(1.2e6));
    assert!(matches!(h.state().2.last(), Some(Command::SetSampleRate(Some(r))) if *r == 1.2e6));
    assert!(h.query_by_label("Set").is_none());
}

#[test]
fn old_settings_load_with_the_new_defaults() {
    let s: Settings = serde_json::from_str::<Settings>(r#"{"mode":"fm","sample_rate":-5}"#).unwrap().sanitized();
    assert_eq!(s.sample_rate, None);
    assert!(!s.second.on && s.radio_presets.is_empty());
    let mut n = Settings { sample_rate: Some(2.4e6), ..Settings::default() };
    n.radio.decimation = 4;
    let back: Settings = serde_json::from_str(&serde_json::to_string(&n).unwrap()).unwrap();
    assert_eq!(back, n);
}

/// The whole window with Radio settings open.
#[test]
fn headless_window_with_the_new_parts() {
    use crate::app::{RustyAirSdrApp, Options};
    use eframe::App as _;
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let opts = Options { no_engine: true, show: Some("radio".into()), ..Options::default() };
    let mut app = RustyAirSdrApp::new(&cc, opts);
    let mut frame = eframe::Frame::_new_kittest();
    for _ in 0..4 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 1000.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| app.ui(ui, &mut frame));
        out.textures_delta.clear();
        assert!(!ctx.tessellate(out.shapes, out.pixels_per_point).is_empty());
    }
}
