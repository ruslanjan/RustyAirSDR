// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the phone's sheets (panels docked on the desktop) and of its
//! status line (source errors, end of file), and the More tab's sound output.

use super::*;

#[test]
fn a_panel_docked_on_the_desktop_opens_from_the_more_tab() {
    let mut h = harness(new_app(), vec2(1400.0, 840.0));
    h.run();
    let id = "store_memories";
    {
        let app = &mut h.state_mut().0;
        app.s.dock.on = true;
        app.open_panel(id);
        app.dock_act(id, crate::app::docking::TabAct::Edge(crate::dock::Zone::Bottom));
        assert!(app.is_docked(id));
    }
    h.run();
    let title = h.state().0.dock_title(id);
    h.state_mut().0.s.prefs.phone = PhoneLayout::On;
    h.run();
    // the phone has no dock space: its sheets are its own and start closed
    assert!(!h.state().0.is_docked(id));
    let before = h.query_all_by_label(&title).count();
    h.get_by_label("More").click();
    h.run();
    h.get_by_label("Memory").click();
    h.run();
    assert!(h.state().0.mobile.sheets.contains(id));
    assert!(h.query_all_by_label(&title).count() > before, "the Memory sheet is on the screen");
    assert!(h.query_by_label("Drag this line to dock the window").is_none(), "no dock handle on a phone sheet");
    // a phone tab closes the sheet, not the desktop's docked panel
    h.get_by_label("Spectrum").click();
    h.run();
    assert!(!h.state().0.mobile.sheets.contains(id));
    assert!(h.state().0.s.open_panels.contains(id));
    h.state_mut().0.s.prefs.phone = PhoneLayout::Off;
    h.run();
    assert!(h.state().0.is_docked(id), "back on the desktop the panel is docked where it was");
}

#[test]
fn the_phone_shows_a_source_error_with_retry() {
    let mut app = new_app();
    app.snap = Arc::new(rusty_air_sdr_engine::Snapshot { error: Some("source: no such file: gone.cf32".into()), ..Default::default() });
    let mut h = harness(app, PHONE);
    h.run();
    assert!(h.query_by_label("source: no such file: gone.cf32").is_some());
    let retry = h.get_by_label("Retry").rect();
    assert!(retry.height() >= 34.0, "a finger-sized button: {retry:?}");
    h.get_by_label("Source").click();
    h.run();
    assert_eq!(h.state().0.mobile.tab, PhoneTab::Radio);
}

#[test]
fn the_phone_says_when_a_file_ended() {
    let mut h = harness(new_app(), PHONE);
    h.run();
    assert!(h.query_by_label("End of file").is_none());
    assert!(h.state().0.phone_status_line().is_empty());
    h.state_mut().0.snap = Arc::new(rusty_air_sdr_engine::Snapshot { finished: true, ..Default::default() });
    h.run();
    assert_eq!(h.state().0.phone_status_line(), vec![crate::app::mobile::PhoneStatus::EndOfFile]);
    assert!(h.query_by_label("End of file").is_some());
    assert!(h.query_by_label("Play again").is_some());
    assert!(h.query_by_label("Retry").is_none(), "a normal end is no error");
}

#[test]
fn saved_kiwisdr_servers_are_on_the_radio_tab() {
    use crate::settings::{SavedServer, SourceType};
    let mut app = new_app();
    let f = &mut app.s.source;
    (f.kind, f.device_driver, f.device_args) = (SourceType::Device, "kiwisdr".into(), "host=a.example.org:8073".into());
    f.servers = ["a", "b"].map(|n| SavedServer { driver: "kiwisdr".into(), args: format!("host={n}.example.org:8073"), favourite: n == "b" }).to_vec();
    let mut h = harness(app, PHONE);
    h.run();
    h.get_by_label("Radio").click();
    h.run();
    h.get_by_label("host=b.example.org:8073").scroll_to_me();
    h.run();
    for l in ["host=b.example.org:8073", "Add to favourites"] {
        let r = h.get_by_label(l).rect();
        assert!(r.right() <= PHONE.x + 0.5 && r.height() >= 32.0, "{l}: inside the screen, finger sized: {r:?}");
    }
    h.get_by_label("host=b.example.org:8073").click();
    h.run();
    assert_eq!(h.state().0.s.source.device_args, "host=b.example.org:8073");
}

#[test]
fn the_more_tab_picks_the_sound_output() {
    let mut h = harness(new_app(), PHONE);
    let dev = |id: &str, name: &str, default| rusty_air_sdr_engine::OutputDevice { id: id.into(), name: name.into(), host: "WASAPI".into(), default };
    crate::widgets::sound_output::set_devices(
        &h.ctx,
        vec![dev("wasapi:spk", "Speakers", true), dev("wasapi:vac1", "Line 1 (Virtual Audio Cable)", false), dev("wasapi:vac2", "Line 2 (Virtual Audio Cable)", false)],
    );
    h.run();
    h.get_by_label("More").click();
    h.run();
    fn combo<'a>(h: &'a Harness<'static, State>) -> egui_kittest::Node<'a> {
        h.get_by(|n| n.role() == egui::accesskit::Role::ComboBox && n.value().is_some_and(|v| v == crate::widgets::sound_output::DEFAULT_TEXT))
    }
    // below the Layout button: scrolled to on a short screen
    combo(&h).scroll_to_me();
    h.run();
    let rect = combo(&h).rect();
    assert!(rect.height() >= 44.0, "a finger needs 44 points: {rect:?}");
    assert!(rect.width() > PHONE.x * 0.7, "the list spans the screen: {rect:?}");
    assert!(h.get_by_label("Find devices").rect().height() >= 44.0);
    combo(&h).click();
    h.run();
    h.get_by_label("Line 2 (Virtual Audio Cable)").click();
    h.run();
    assert_eq!(h.state().0.s.audio_device, "wasapi:vac2");
}

/// The Signal identifier as a phone sheet: its capture buttons are on the screen, finger sized, and off
/// while nothing runs (they need live samples), with the reason in text and not only on hover.
#[test]
fn the_signal_identifier_sheet_on_the_phone() {
    let mut h = harness(new_app(), PHONE);
    h.run();
    h.state_mut().0.open_panel(crate::app::plot_mouse::IDENTIFY_PANEL);
    h.run();
    h.run();
    assert!(h.state().0.mobile.sheets.contains(crate::app::plot_mouse::IDENTIFY_PANEL));
    for label in ["Strongest", "Identify tuned", "Scan signals"] {
        let b = h.get_by_label(label);
        let r = b.rect();
        assert!(r.right() <= PHONE.x + 0.5 && r.height() >= 34.0, "{label}: inside the screen, finger sized: {r:?}");
        assert!(egui_kittest::kittest::NodeT::accesskit_node(&b).is_disabled(), "{label}: off while stopped");
    }
    assert!(h.query_all_by_label_contains("Start the radio or a recording first").next().is_some());
}

/// HD Radio's sound settings (the digital program HD1 to HD8, digital audio on or off, the analog host) are on the phone's Decodes tab,
/// in its Settings, inside the screen.
#[test]
fn hd_radio_sound_settings_on_the_phone() {
    let mut app = new_app();
    app.s.mode = ModeId("hd_radio");
    let def = rusty_air_sdr_modes::registry::lookup("hd_radio").expect("hd_radio");
    Arc::make_mut(&mut app.snap).params = (def.receiver)().params();
    app.tab = Tab::Params;
    app.mobile.tab = PhoneTab::Decodes;
    let mut h = harness(app, PHONE);
    h.run();
    for label in ["Program", "Digital audio (HDC)"] {
        let nodes: Vec<_> = h.get_all_by_label(label).collect();
        assert!(!nodes.is_empty(), "{label}");
        for n in nodes {
            let r = n.rect();
            assert!(r.right() <= PHONE.x + 0.5 && r.bottom() <= PHONE.y, "{label}: inside the screen: {r:?}");
        }
    }
    let tallest = h.get_all_by_label("Program").map(|n| n.rect().height()).fold(0.0, f32::max);
    assert!(tallest >= 30.0, "the program list is finger sized: {tallest}");
}

#[test]
fn sweep_exposes_identification_on_a_phone() {
    let mut app = new_app();
    app.s.workspace = Workspace::Scan;
    app.s.scan_tab = "Sweep range".into();
    let mut h = harness(app, PHONE);
    h.run();
    let r = h.get_by_label("Identify modes").rect();
    assert!(r.left() >= 0.0 && r.right() <= PHONE.x && r.bottom() <= PHONE.y, "{r:?}");
}

#[test]
fn phone_can_enable_ai_voice_for_digital_speech() {
    let mut app = new_app();
    app.s.mode = ModeId("dmr");
    app.s.cleanup_advanced = false;
    let mut h = harness(app, PHONE);
    h.run();
    h.get_by_label("Audio cleanup").click();
    h.run();
    let ai = h.get_by_label("AI voice cleanup");
    assert!(ai.rect().right() <= PHONE.x && ai.rect().bottom() <= PHONE.y);
    ai.click();
    h.run();
    let s = h.state().0.s.cleanup.settings_for("dmr");
    assert!(s.master && s.neural);
    h.get_by_label("AI strength");
}

/// CDR's sound settings (which audio service, digital DRA sound on or off, the analogue programme) are on the phone: in the Decodes
/// tab's Settings, inside the screen and finger sized, and a tap changes the mode's setting.
#[test]
fn cdr_sound_settings_on_the_phone() {
    let mut app = new_app();
    app.s.mode = ModeId("cdr");
    let params = rusty_air_sdr_modes::registry::receiver(ModeId("cdr")).expect("cdr is built").params();
    app.snap = Arc::new(Snapshot { running: true, mode: Some(ModeId("cdr")), params, ..Snapshot::default() });
    let mut h = harness(app, PHONE);
    h.run();
    h.get_by_label("Decodes").click();
    h.run();
    h.get_by_label("Settings (3)").click();
    h.run();
    // each setting is named twice (its label and its control)
    for label in ["Audio service (in the order of the multiplex)", "Digital audio (DRA)"] {
        for n in h.get_all_by_label(label) {
            let r = n.rect();
            assert!(r.left() >= 0.0 && r.right() <= PHONE.x + 0.5 && r.bottom() <= PHONE.y, "{label}: {r:?}");
        }
    }
    let d = h.get_all_by_label("Digital audio (DRA)").max_by(|a, b| a.rect().height().total_cmp(&b.rect().height())).unwrap();
    assert!(d.rect().height() >= 18.0, "{:?}", d.rect());
    d.click();
    h.run();
    let s = &h.state().0.s;
    assert_eq!(s.params.get("cdr").and_then(|p| p.get("digital")).map(String::as_str), Some("false"));
}
