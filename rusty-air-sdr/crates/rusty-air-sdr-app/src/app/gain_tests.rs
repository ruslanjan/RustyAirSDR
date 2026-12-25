// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The gain stages of a radio (LNA, VGA ...) in the Gain part of the left panel,
//! and the radio switches (amp, antenna power) on a change of source.

use super::*;
use eframe::App as _;
use rusty_air_sdr_core::GainStage;

fn app_with_stages() -> RustyAirSdrApp {
    app_and_ctx().0
}

#[test]
fn gain_follows_opening_arguments_then_waits_for_the_latest_result() {
    let mut app = app_with_stages();
    app.sent.source = Some(SourceKind::Device { driver: "airspyhf".into(), args: "gain=45".into() });
    app.sent.gain = Some(None);
    let result = |request, gain| Snapshot {
        gain_request: request,
        gain,
        gain_control: Some(rusty_air_sdr_core::GainControl::hf_plus(gain)),
        ..Snapshot::default()
    };
    let opening = result(None, Some(42.0));
    app.follow_radio_gain(&opening);
    assert_eq!(app.s.gain(), Some(42.0));
    assert_eq!(app.sent.gain, Some(Some(42.0)));
    app.s.gain_db = 24.0;
    app.sent.gain = Some(Some(24.0));
    app.sent.gain_pending = app.sent.gain;
    app.follow_radio_gain(&result(Some(Some(12.0)), Some(12.0)));
    assert_eq!(app.s.gain(), Some(24.0));
    // Failed command. Revert to the applied gain without re-sending it.
    app.follow_radio_gain(&result(Some(Some(24.0)), Some(12.0)));
    assert_eq!(app.s.gain(), Some(12.0));
    assert_eq!(app.sent.gain, Some(Some(12.0)));
}

fn app_and_ctx() -> (RustyAirSdrApp, egui::Context) {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = RustyAirSdrApp::new(&cc, Options { no_engine: true, ..Options::default() });
    let gain_stages = vec![
        GainStage::new("hackrf.lna", "LNA", (0.0, 40.0), 8.0, "dB", 16.0),
        GainStage::new("hackrf.vga", "VGA", (0.0, 62.0), 2.0, "dB", 20.0),
    ];
    app.snap = Arc::new(Snapshot { running: true, sample_rate: 2.4e6, gain_stages, ..Snapshot::default() });
    (app, ctx)
}

#[test]
fn only_changed_stages_of_a_gain_by_hand_go_to_the_engine() {
    let mut app = app_with_stages();
    let (lna, vga) = ("hackrf.lna".to_owned(), "hackrf.vga".to_owned());
    app.s.stage_gains.insert(lna.clone(), 24.0);
    // a stage of another radio is not sent to this one
    app.s.stage_gains.insert("airspy.mixer".into(), 9.0);
    app.s.gain_auto = true;
    assert!(app.pending_stages().is_empty());
    app.s.gain_auto = false;
    assert_eq!(app.pending_stages(), [(lna.clone(), Some(24.0))]);
    app.sent.stages.insert(lna.clone(), 24.0);
    assert!(app.pending_stages().is_empty());
    app.s.stage_gains.insert(vga.clone(), 30.0);
    assert_eq!(app.pending_stages(), [(vga, Some(30.0))]);
    // a stage that follows the Gain again is taken back
    app.s.stage_gains.remove(&lna);
    assert_eq!(app.pending_stages()[0], (lna, None));
}

#[test]
fn a_gain_from_a_panel_takes_the_stages_of_this_radio_back() {
    let mut app = app_with_stages();
    app.s.gain_auto = false;
    app.s.gain_db = 30.0;
    app.s.stage_gains.insert("hackrf.lna".into(), 24.0);
    app.s.stage_gains.insert("airspy.mixer".into(), 9.0);
    // the Gain controls' own value: the stages stay
    app.send(rusty_air_sdr_engine::Command::SetGain(Some(30.0)));
    assert_eq!(app.s.stage_gains.len(), 2);
    // a preset's gain: this radio's stages follow it, another radio's are kept
    app.send(rusty_air_sdr_engine::Command::SetGain(Some(12.0)));
    assert_eq!(app.s.stage_gains.keys().collect::<Vec<_>>(), ["airspy.mixer"]);
}

/// Automatic gain is the default of every radio. Sent at the first start it would take away a gain in the arguments of
/// the radio, or not, depending on which is first.
#[test]
fn automatic_gain_is_sent_only_after_a_gain_by_hand() {
    let mut app = app_with_stages();
    app.spawn_engine(false);
    app.s.gain_auto = true;
    for (auto, sent) in [(true, None), (false, Some(Some(12.0))), (true, Some(None))] {
        (app.s.gain_auto, app.s.gain_db, app.last_device_send) = (auto, 12.0, None);
        app.sync();
        assert_eq!(app.sent.gain, sent);
    }
    app.engine.shutdown();
}

/// The left panel draws one slider for each stage, with a gain by hand and with automatic gain.
#[test]
fn stage_sliders_draw() {
    let (mut app, ctx) = app_and_ctx();
    let mut frame = eframe::Frame::_new_kittest();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 840.0));
    for i in 0..6 {
        app.s.gain_auto = i < 3;
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        ctx.run_ui(input, |ui| app.ui(ui, &mut frame)).textures_delta.clear();
    }
    // drawing alone changes no stage
    assert!(app.s.stage_gains.is_empty());
}

/// A snapshot of a radio with an amp, on or off.
fn amp_snap(on: bool) -> Arc<Snapshot> {
    let controls = rusty_air_sdr_core::SourceControls { amp: true, amp_on: on, ..Default::default() };
    Arc::new(Snapshot { running: true, controls: Some(controls), ..Snapshot::default() })
}

#[test]
fn the_amp_switch_goes_off_for_another_radio() {
    let mut app = app_with_stages();
    app.sent.source = Some(rusty_air_sdr_core::SourceKind::Device { driver: "hackrf".into(), args: String::new() });
    // the user switched the HackRF's amp on
    (app.s.rf_amp, app.sent.rf_amp) = (true, Some(true));
    // the same radio again (Start): the switch stays
    app.s.source.kind = crate::settings::SourceType::Device;
    app.s.source.device_driver = "hackrf".into();
    app.s.source.device_args = String::new();
    assert_eq!(app.s.source.to_kind().ok(), app.sent.source);
    app.apply_source();
    assert!(app.s.rf_amp);
    // another radio: off, and no "off" is sent over its own arguments
    app.s.source.kind = crate::settings::SourceType::TestSignal;
    app.apply_source();
    assert!(!app.s.rf_amp);
    assert_eq!(app.sent.rf_amp, None);
}

#[test]
fn the_amp_switch_shows_what_the_radio_has() {
    let mut app = app_with_stages();
    // `amp=on` in the device arguments: the switch shows it on
    let snap = amp_snap(true);
    app.follow_amp(&snap);
    app.snap = snap;
    assert!(app.s.rf_amp);
    assert_eq!(app.sent.rf_amp, Some(true));
    // the user's click off is not undone by a snapshot that has not seen it yet
    app.s.rf_amp = false;
    let snap = amp_snap(true);
    app.follow_amp(&snap);
    assert!(!app.s.rf_amp);
    // a radio closed: nothing known, the switch stays
    let closed = Arc::new(Snapshot::default());
    app.follow_amp(&closed);
    app.snap = closed;
    assert!(!app.s.rf_amp);
    // a radio opens with its amp off
    app.s.rf_amp = true;
    let snap = amp_snap(false);
    app.follow_amp(&snap);
    assert!(!app.s.rf_amp);
}

// What a change of source carries over: not the antenna power of another
// radio, not the rate and centre typed for another IQ file.

fn rtl(index: u32) -> rusty_air_sdr_core::SourceKind {
    rusty_air_sdr_core::SourceKind::RtlUsb { index }
}

#[test]
fn antenna_power_goes_off_for_another_radio() {
    let mut app = app_with_stages();
    (app.s.source.kind, app.s.source.rtl_usb_index) = (crate::settings::SourceType::RtlUsb, 0);
    app.sent.source = Some(rtl(0));
    // the user turned antenna power on for this dongle
    (app.s.bias_tee, app.s.bias_tee_radio, app.sent.bias_tee) = (true, Some(rtl(0)), Some(true));
    // Start again on the same dongle: it stays on
    app.apply_source();
    assert!(app.s.bias_tee);
    assert_eq!(app.s.bias_tee_radio, Some(rtl(0)));
    // another radio: off, and nothing is sent to it
    app.s.source.rtl_usb_index = 1;
    app.apply_source();
    assert!(!app.s.bias_tee);
    assert_eq!((app.s.bias_tee_radio.clone(), app.sent.bias_tee), (None, None));
}

#[test]
fn amp_and_antenna_power_go_off_when_the_radio_changed_without_an_engine() {
    let mut app = app_with_stages();
    app.sent.source = Some(rtl(0));
    (app.s.rf_amp, app.s.bias_tee, app.s.bias_tee_radio) = (true, true, Some(rtl(0)));
    // the source form changed while the engine was gone, then a new engine starts
    app.s.source.kind = crate::settings::SourceType::TestSignal;
    app.spawn_engine(false);
    assert!(!app.s.rf_amp && !app.s.bias_tee);
    assert_eq!((app.s.bias_tee_radio.clone(), app.sent.rf_amp, app.sent.bias_tee), (None, None, None));
    // the same radio in a new engine: the user's switch stays
    app.s.rf_amp = true;
    app.spawn_engine(false);
    assert!(app.s.rf_amp);
    app.engine.shutdown();
}

/// A stage that the radio's own AGC sets is not pushed to the radio when a panel changes another one.
#[test]
fn a_change_of_one_stage_leaves_the_agc_of_the_others() {
    let mut app = app_with_stages();
    app.s.gain_auto = false;
    let mut snap = (*app.snap).clone();
    snap.gain_stages[0].auto = true;
    app.snap = Arc::new(snap);
    let command = rusty_air_sdr_engine::Command::SetGainStage { key: "hackrf.vga".into(), value: Some(30.0) };
    app.apply_requests(crate::panels::Requests { commands: vec![command], ..Default::default() });
    assert_eq!(app.s.stage_gains.keys().collect::<Vec<_>>(), ["hackrf.vga"]);
}

#[test]
fn another_iq_file_forgets_the_rate_and_centre_typed_for_the_old_one() {
    let mut app = app_with_stages();
    app.use_file(std::path::Path::new("/rec/a.cu8"));
    // the user typed the rate and centre of a raw file
    (app.s.source.file_rate, app.s.source.file_center) = ("2.4M".into(), "100.1".into());
    app.apply_source();
    // File > Open IQ file on the same file: the values stay
    app.use_file(std::path::Path::new("/rec/a.cu8"));
    assert_eq!((app.s.source.file_rate.as_str(), app.s.source.file_center.as_str()), ("2.4M", "100.1"));
    // another file (a SigMF recording): its own rate and centre are used
    app.use_file(std::path::Path::new("/rec/b.sigmf-data"));
    assert_eq!((app.s.source.file_rate.as_str(), app.s.source.file_center.as_str()), ("", ""));
    assert_eq!(
        app.s.source.to_kind(),
        Ok(rusty_air_sdr_core::SourceKind::File { path: "/rec/b.sigmf-data".into(), rate: None, center: None, looped: true })
    );
}

/// Recording library > Open takes the same path as File > Open IQ file: the engine gets the file at once
/// (it did not before: the file played only after Apply or the next Start).
#[test]
fn the_recording_library_open_sends_the_file_like_the_menu() {
    let mut app = app_with_stages();
    // an engine that is not started: the source goes to it as soon as it is applied
    app.spawn_engine(false);
    let req = crate::panels::Requests { open_file: Some("/rec/lib.cu8".into()), ..Default::default() };
    app.apply_requests(req);
    assert_eq!(app.s.source.file_path, "/rec/lib.cu8");
    assert!(
        matches!(&app.sent.source, Some(rusty_air_sdr_core::SourceKind::File { path, .. }) if path == "/rec/lib.cu8"),
        "{:?}",
        app.sent.source
    );
    app.engine.shutdown();
}

/// The Panorama's sample rate, gain stage and LNB become the app's settings, so the left panel and
/// Settings > Radio show them (and sync sends them, the stages at most 5 times a second).
#[test]
fn a_rate_a_stage_and_a_converter_from_a_panel_become_the_settings() {
    use rusty_air_sdr_engine::Command;
    let mut app = app_with_stages();
    app.s.gain_auto = false;
    let req = crate::panels::Requests {
        commands: vec![
            Command::SetSampleRate(Some(3.2e6)),
            Command::SetGainStage { key: "hackrf.vga".into(), value: Some(30.0) },
        ],
        converter: Some(rusty_air_sdr_core::Converter::from_preset("hamitup")),
        ..Default::default()
    };
    app.apply_requests(req);
    assert_eq!(app.s.sample_rate, Some(3.2e6));
    assert_eq!(app.s.stage_gains.get("hackrf.vga"), Some(&30.0));
    assert_eq!(app.s.stage_gains.get("hackrf.lna"), Some(&16.0), "the other stage stays where it is");
    assert_eq!(app.s.radio.converter.preset, "hamitup");
    assert!(app.pending_stages().contains(&("hackrf.vga".to_owned(), Some(30.0))), "sync sends it");
    // Reset: the stage follows the one gain again; Auto rate
    let req = crate::panels::Requests {
        commands: vec![Command::SetSampleRate(None), Command::SetGainStage { key: "hackrf.vga".into(), value: None }],
        ..Default::default()
    };
    app.apply_requests(req);
    assert_eq!(app.s.sample_rate, None);
    assert!(!app.s.stage_gains.contains_key("hackrf.vga"));
}

/// After an IQ file the radio goes to the frequency of the settings (a profile, or the one it had before): the engine
/// had the centre of the file, and the app sent nothing because its own value had not changed.
#[test]
fn a_radio_after_an_iq_file_is_on_the_frequency_of_the_settings() {
    let path = std::env::temp_dir().join(format!("rusty-air-sdr-centre-{}.cu8", std::process::id()));
    std::fs::write(&path, vec![128u8; 480_000]).unwrap();
    let mut app = app_with_stages();
    app.s.center = 346e6;
    app.use_file(&path);
    (app.s.source.file_rate, app.s.source.file_center) = ("240000".into(), "98".into());
    app.spawn_engine(true);
    let wait = |app: &mut RustyAirSdrApp, center: f64| {
        let t0 = std::time::Instant::now();
        while t0.elapsed() < std::time::Duration::from_secs(10) {
            app.sync();
            app.poll();
            if app.snap.running && (app.snap.center - center).abs() < 1.0 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("the centre is {}, not {center}; {:?}", app.snap.center, app.snap.error);
    };
    wait(&mut app, 98e6);
    app.s.source.kind = crate::settings::SourceType::Device;
    (app.s.source.device_driver, app.s.source.device_args) = ("bandsim".into(), "center=346, noise=-80".into());
    app.apply_source();
    wait(&mut app, 346e6);
    app.engine.shutdown();
    let _ = std::fs::remove_file(&path);
}
