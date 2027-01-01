// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the phone layout and of the fingers on the spectrum: whole
//! frames of the window at the size of a phone, no GPU.

use super::*;
use crate::prefs::PhoneLayout;
use crate::widgets::phone_bar::PhoneTab;
use eframe::App as _;
use egui::{Event, PointerButton, Pos2, TouchDeviceId, TouchId, TouchPhase, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

#[path = "mobile_sheet_tests.rs"]
mod sheets;
#[path = "mobile_floor_tests.rs"]
mod floor;
#[path = "mobile_drag_tests.rs"]
mod drag;
#[path = "mobile_edge_tests.rs"]
mod edge;
#[path = "mobile_marker_tests.rs"]
mod marker;
#[path = "mobile_iq_format_tests.rs"]
mod iq_format;
#[path = "mobile_display_tests.rs"]
mod display;
#[path = "mobile_panorama_tests.rs"]
mod panorama;
#[path = "mobile_scan_tests.rs"]
mod scan;

#[path = "mobile_switch_tests.rs"]
mod switch_tests;
#[path = "mobile_list_tests.rs"]
mod list_tests;
#[path = "mobile_width_tests.rs"]
mod width_tests;

#[path = "mobile_menu_tests.rs"]
mod menus;
#[path = "mobile_plugins_tests.rs"]
mod plugins;
#[path = "mobile_save_note_tests.rs"]
mod save_note;

#[path = "mobile_tabs_tests.rs"]
mod right_tabs;
#[path = "mobile_popup_tests.rs"]
mod popups;
#[path = "mobile_fav_tests.rs"]
mod favourites;

const PHONE: egui::Vec2 = vec2(390.0, 800.0);

#[test]
fn replay_is_in_the_calls_list_and_respects_mute() {
    use crate::widgets::calls::desk::{Clip, Tape};
    use rusty_air_sdr_core::Decode;
    for size in [PHONE, vec2(1024.0, 700.0), vec2(1400.0, 860.0)] {
        let mut app = new_app();
        app.show_tab(Some("calls:tetra"));
        app.s.muted = true;
        if size.x == 1024.0 {
            app.s.theme = Theme::Light;
        }
        app.panels.retain(|p| p.id() != "audio_recorder");
        let call = |id| Decode::new(ModeId("tetra"), "end").field("talkgroup", id).field("call_id", id).field("duration_s", "3.0");
        app.calls.push(&[call(1), call(2), call(3).field("encrypted", "yes")]);
        let clip = Clip { rate: 8000, pcm: Arc::new(vec![800; 24000]) };
        let desk = app.calls.desk.clone().unwrap();
        desk.lock().attached = true;
        for id in [2, 3] {
            desk.lock().tapes.insert(id, Tape { clip: Some(clip.clone()), secs: 3.0, ..Default::default() });
        }
        let mut h = harness(app, size);
        h.run_steps(5);
        let play = h.get_by_label("Play");
        assert!(play.rect().right() <= size.x, "{:?}", play.rect());
        if size == PHONE {
            assert!(play.rect().height() >= 44.0, "{:?}", play.rect());
        }
        h.get_by_label("Play").click();
        h.run_steps(4);
        assert_eq!(h.state().0.calls.selected, Some(2));
        assert!(!h.state().0.calls.replay.active());
        h.get_by_label_contains("No sound. Select this receiver");
        assert!(h.state().0.s.muted && desk.lock().save.is_empty());
    }
}

#[test]
fn stopped_radio_explains_saved_power_switches() {
    for size in [PHONE, vec2(1024.0, 700.0), vec2(1400.0, 860.0)] {
        let mut app = new_app();
        if size.x == 1024.0 {
            app.s.theme = Theme::Light;
        }
        app.s.rf_amp = true;
        app.s.bias_tee = true;
        let mut h = harness(app, size);
        h.run();
        if size == PHONE {
            h.get_by_label("Radio").click();
            h.run();
        }
        h.get_by_label("Radio closed. Checked settings apply when reception resumes.");
        h.get_by_label("RF amplifier (amp / preamp)").scroll_to_me();
        h.run();
        h.get_by_label("RF amplifier (amp / preamp)").click();
        h.run();
        assert!(!h.state().0.s.rf_amp);
    }
}

#[test]
fn favourites_recall_the_exact_dial_and_mode_on_phone_and_desktop() {
    use crate::panels::{Panel, PanelCtx, PanelGroup};
    use rusty_air_sdr_store::memory::Memory;
    struct Bank(Vec<Memory>);
    impl Panel for Bank {
        fn id(&self) -> &'static str { "store_memories" }
        fn title(&self) -> &str { "Memory" }
        fn group(&self) -> PanelGroup { PanelGroup::Data }
        fn ui(&mut self, _: &mut egui::Ui, _: &mut PanelCtx<'_>) {}
        fn spectrum_memories(&self) -> &[Memory] { &self.0 }
    }
    for size in [PHONE, vec2(1400.0, 860.0)] {
        let mut app = new_app();
        if size != PHONE {
            app.s.theme = Theme::Light;
        }
        app.s.source.kind = SourceType::File;
        app.s.center = 7_100_000.0;
        app.s.tune_step = 10_000.0;
        app.s.follow_calls = true;
        app.snap = Arc::new(Snapshot { center: app.s.center, sample_rate: 96_000.0, ..Snapshot::default() });
        app.panels.retain(|p| p.id() != "store_memories");
        let mark = |id, freq_hz, name: &str, favourite| Memory {
            id, freq_hz, mode: "lsb".into(), name: name.into(), favourite, ..Memory::default()
        };
        app.panels.push(Box::new(Bank(vec![
            mark(1, 7_123_450, "Local net", true),
            mark(2, 7_064_000, "Club A", true),
            mark(3, 7_064_050, "Club B", true),
            mark(4, 7_101_000, "Hidden", false),
        ])));
        let mut h = harness(app, size);
        h.run();
        h.get_by_label("Wavelength  4222.43 cm  ·  42.22 m");
        assert!(h.query_by_label("Hidden").is_none());
        let net = h.get_by_label("Local net");
        assert!(net.rect().right() <= size.x && net.rect().bottom() <= size.y);
        net.click();
        h.run();
        assert_eq!(h.state().0.s.mode, ModeId("lsb"));
        assert_eq!(h.state().0.s.offset, 23_450.0);
        h.get_by_label("Wavelength  4208.53 cm  ·  42.09 m");
        assert!(!h.state().0.s.follow_calls);
        h.get_by_label("2 memories").click();
        h.run();
        h.get_by_label_contains("Club B").click();
        h.run();
        assert_eq!(h.state().0.s.offset, -35_950.0);
    }
}

#[test]
fn show_channel_returns_to_the_tuned_frequency_without_changing_zoom() {
    for size in [PHONE, vec2(1400.0, 860.0)] {
        let mut app = new_app();
        app.s.source.kind = SourceType::Device;
        app.s.center = 100e6;
        app.s.offset = 0.0;
        app.snap = Arc::new(Snapshot { running: true, center: 100e6, sample_rate: 912e3, spectrum: vec![-90.0; 4096], ..Default::default() });
        app.s.zoom = 6.0;
        app.view_pan = -250e3;
        app.followed_offset = Some(0.0);
        let mut h = harness(app, size);
        h.run_steps(3);
        let button = h.get_by_label_contains("Show channel");
        if size == PHONE {
            assert!(button.rect().height() >= 44.0);
        }
        button.click();
        h.run_steps(4);
        let app = &h.state().0;
        assert_eq!((app.s.zoom, app.shown_channel()), (6.0, 100e6));
        assert_eq!(app.geom.view.unwrap().center, 100e6);
    }
}

#[test]
fn band_strip_opens_the_regional_plan_without_tuning() {
    let mut r = Rig::new();
    let y = r.app.geom.spectrum.unwrap().top() - 15.0;
    let p = pos2(r.x(100.3e6), y);
    r.tap(p);
    assert_eq!(r.app.s.offset, 0.0);
    assert!(egui::Popup::is_any_open(&r.ctx));
}

fn new_app() -> RustyAirSdrApp {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx);
    RustyAirSdrApp::new(&cc, Options { no_engine: true, ..Options::default() })
}

#[test]
fn audio_stream_panel_fits_and_mutes_only_the_local_output() {
    let mut app = new_app();
    app.s.muted = false;
    app.mobile.sheets.insert("net_audio".into());
    let mut h = harness(app, PHONE);
    h.run();
    for label in ["Generate password", "Start sharing", "Mute this device only"] {
        let r = h.get_by_label(label).rect();
        assert!(r.height() >= 44.0, "{label} {r:?}");
        assert!(r.left() >= 0.0 && r.right() <= PHONE.x && r.bottom() <= PHONE.y, "{label} {r:?}");
    }
    h.get_by_label("Mute this device only").click();
    h.run();
    assert!(h.state().0.s.muted);
    h.get_by_label("Generate password").click();
    h.run();
    assert!(h.query_by_label("Copy password").is_some());
    assert!(h.state().0.panels.iter().all(|p| p.audio_listeners().is_none()));
}

#[test]
fn follow_calls_for_analogue_voice_on_the_phone() {
    for mode in ["lsb", "usb", "am", "nfm", "simplex_fm"] {
        let mut app = new_app();
        app.s.mode = ModeId(mode);
        let mut h = harness(app, PHONE);
        h.run();
        h.get_by_label("Follow calls").click();
        h.run();
        assert!(h.state().0.s.whole_span && h.state().0.follow_calls_here(), "{mode}");
    }
}

type State = (RustyAirSdrApp, eframe::Frame);

fn harness(app: RustyAirSdrApp, size: egui::Vec2) -> Harness<'static, State> {
    Harness::builder().with_size(size).with_max_steps(60).with_accessibility_check(false).build_ui_state(
        |ui, (app, frame): &mut State| app.ui(ui, frame),
        (app, eframe::Frame::_new_kittest()),
    )
}

#[test]
fn a_narrow_window_gets_the_tabs_at_the_bottom() {
    let mut h = harness(new_app(), PHONE);
    h.run();
    assert!(h.state().0.mobile.on);
    // the tabs are at the bottom of the screen, over its whole width
    let tab = h.get_by_label("Radio").rect();
    assert!(tab.top() > PHONE.y - 80.0, "{tab:?}");
    assert!(tab.height() >= 44.0, "a finger needs 44 points: {tab:?}");
    assert!(h.query_by_label("File").is_none(), "no menu bar in the phone layout");

    h.get_by_label("Radio").click();
    h.run();
    assert_eq!(h.state().0.mobile.tab, PhoneTab::Radio);
    assert!(h.query_by_label("Source").is_some());

    h.get_by_label("More").click();
    h.run();
    h.get_by_label("Transmit").click();
    h.run();
    assert_eq!(h.state().0.s.workspace, Workspace::Tx);
    // a tab brings the receive page back
    h.get_by_label("Results").click();
    h.run();
    assert_eq!((h.state().0.s.workspace, h.state().0.mobile.tab), (Workspace::Rx, PhoneTab::Results));

    // the mode name of the top bar opens the mode list
    h.get_by_label("Spectrum").click();
    h.run();
    let mode = rusty_air_sdr_modes::registry::name(h.state().0.s.mode);
    h.get_by_label(mode).click();
    h.run();
    assert_eq!(h.state().0.mobile.tab, PhoneTab::Modes);
}

#[test]
fn a_desktop_window_keeps_the_desktop_layout() {
    let mut h = harness(new_app(), vec2(1400.0, 840.0));
    h.run();
    assert!(!h.state().0.mobile.on);
    assert!(h.query_by_label("File").is_some());
    // View > Phone layout > On
    h.state_mut().0.s.prefs.phone = PhoneLayout::On;
    h.run();
    assert!(h.state().0.mobile.on);
    h.get_by_label("More").click();
    h.run();
    h.get_by_label("Use the desktop layout").click();
    h.run();
    assert!(!h.state().0.mobile.on);
}

#[test]
fn the_radio_tab_shows_the_driver_list_of_a_dongle() {
    let mut app = new_app();
    app.s.source.kind = crate::settings::SourceType::RtlUsb;
    let mut h = harness(app, PHONE);
    h.run();
    h.get_by_label("Radio").click();
    h.run();
    // the Driver list is there on the phone too, wide enough for a finger
    let driver = h.get_by(|n| n.role() == egui::accesskit::Role::ComboBox && n.value().is_some_and(|v| v == "Built-in (Rust)"));
    let r = driver.rect();
    assert!(r.right() <= PHONE.x + 0.5, "inside the screen: {r:?}");
    assert!(r.height() >= 18.0, "{r:?}");
}

#[test]
fn every_phone_tab_draws_at_small_sizes() {
    let mut app = new_app();
    let ctx = egui::Context::default();
    let mut frame = eframe::Frame::_new_kittest();
    for size in [vec2(320.0, 568.0), PHONE, vec2(800.0, 360.0)] {
        for tab in PhoneTab::ALL {
            app.show_phone_tab(tab);
            for _ in 0..2 {
                let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, size)), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| app.ui(ui, &mut frame));
                out.textures_delta.clear();
                assert!(app.mobile.on, "{size:?}");
                assert!(!ctx.tessellate(out.shapes, out.pixels_per_point).is_empty());
            }
        }
    }
}

/// The phone window with a running receiver on 100 MHz, 2.4 MHz wide.
struct Rig {
    ctx: egui::Context,
    app: RustyAirSdrApp,
    frame: eframe::Frame,
    seq: u64,
}

impl Rig {
    fn new() -> Rig {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = RustyAirSdrApp::new(&cc, Options { no_engine: true, ..Options::default() });
        app.s.center = 100e6;
        app.s.tune_step = 10_000.0;
        app.snap = Arc::new(Snapshot {
            running: true,
            center: 100e6,
            sample_rate: 2.4e6,
            mode: Some(ModeId("fm")),
            spectrum: vec![-95.0; 4096],
            ..Snapshot::default()
        });
        let mut rig = Rig { ctx, app, frame: eframe::Frame::_new_kittest(), seq: 0 };
        rig.run(vec![]);
        rig.run(vec![]);
        assert!(rig.app.mobile.on);
        rig
    }

    fn run(&mut self, events: Vec<Event>) {
        self.seq += 1;
        Arc::make_mut(&mut self.app.snap).spectrum_seq = self.seq;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, PHONE)),
            time: Some(self.seq as f64 * 0.05),
            events,
            ..Default::default()
        };
        let (app, frame) = (&mut self.app, &mut self.frame);
        let mut out = self.ctx.run_ui(input, |ui| app.ui(ui, frame));
        out.textures_delta.clear();
    }

    fn touch(id: u64, phase: TouchPhase, pos: Pos2) -> Event {
        Event::Touch { device_id: TouchDeviceId(1), id: TouchId(id), phase, pos, force: None }
    }

    /// The first finger: the system sends a touch and a pointer event.
    fn finger(&mut self, phase: TouchPhase, p: Pos2) {
        let mut ev = vec![Self::touch(1, phase, p)];
        match phase {
            TouchPhase::Start => {
                ev.push(Event::PointerMoved(p));
                ev.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: Default::default() });
            }
            TouchPhase::Move => ev.push(Event::PointerMoved(p)),
            TouchPhase::End | TouchPhase::Cancel => {
                ev.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: false, modifiers: Default::default() });
                ev.push(Event::PointerGone);
            }
        }
        self.run(ev);
    }

    fn tap(&mut self, p: Pos2) {
        self.finger(TouchPhase::Start, p);
        self.finger(TouchPhase::End, p);
        self.run(vec![]);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.finger(TouchPhase::Start, from);
        for k in 1..=5 {
            self.finger(TouchPhase::Move, from + (to - from) * (k as f32 / 5.0));
        }
        self.finger(TouchPhase::End, to);
        self.run(vec![]);
    }

    /// Screen x of a frequency.
    fn x(&self, freq: f64) -> f32 {
        let g = &self.app.geom;
        let v = g.view.unwrap();
        g.x.0 + ((freq - v.lo()) / v.rate) as f32 * (g.x.1 - g.x.0)
    }

    fn in_waterfall(&self, freq: f64) -> Pos2 {
        pos2(self.x(freq), self.app.geom.waterfall.unwrap().center().y)
    }

    fn view(&self) -> crate::widgets::spectrum::Band {
        self.app.geom.view.unwrap()
    }
}

#[test]
fn a_tap_tunes() {
    let mut r = Rig::new();
    r.tap(r.in_waterfall(100.5e6));
    assert_eq!(r.app.s.offset, 500_000.0);
    assert_eq!(r.app.s.center, 100e6);
}

#[test]
fn a_drag_with_one_finger_moves_the_view_and_not_the_channel() {
    let mut r = Rig::new();
    r.app.s.zoom = 4.0;
    r.run(vec![]);
    r.run(vec![]);
    let before = r.view().center;
    let (a, b) = (r.in_waterfall(100.05e6), r.in_waterfall(99.95e6));
    r.drag(a, b);
    // the picture went 100 kHz to the left: the view shows 100 kHz more
    assert!((r.view().center - before - 100e3).abs() < 5e3, "{} -> {}", before, r.view().center);
    assert_eq!(r.app.s.offset, 0.0, "a drag does not tune");
    assert_eq!(r.app.s.center, 100e6);
}

#[test]
fn a_drag_at_the_edge_of_the_band_moves_the_radio() {
    let mut r = Rig::new();
    r.app.s.source.kind = SourceType::RtlTcp;
    r.run(vec![]);
    // the whole band is on the screen: the view cannot move
    let (a, b) = (r.in_waterfall(100.2e6), r.in_waterfall(99.8e6));
    r.drag(a, b);
    assert!((r.app.s.center - 100.4e6).abs() < 20e3, "{}", r.app.s.center);
    assert_eq!(r.app.s.center + r.app.s.offset, 100e6, "the channel stays on its frequency");
}

#[test]
fn a_pinch_zooms_and_does_not_tune() {
    let mut r = Rig::new();
    let y = r.app.geom.waterfall.unwrap().center().y;
    let mid = r.x(100e6);
    let (a, b) = (pos2(mid - 40.0, y), pos2(mid + 40.0, y));
    r.finger(TouchPhase::Start, a);
    r.run(vec![Rig::touch(2, TouchPhase::Start, b)]);
    for k in 1..=6 {
        let d = 10.0 * k as f32;
        r.run(vec![Rig::touch(1, TouchPhase::Move, a - vec2(d, 0.0)), Event::PointerMoved(a - vec2(d, 0.0)), Rig::touch(2, TouchPhase::Move, b + vec2(d, 0.0))]);
    }
    r.run(vec![Rig::touch(2, TouchPhase::End, b + vec2(60.0, 0.0))]);
    r.finger(TouchPhase::End, a - vec2(60.0, 0.0));
    r.run(vec![]);
    // the fingers went from 80 to 200 points apart: about 2.5 times
    assert!(r.app.s.zoom > 1.8 && r.app.s.zoom < 3.2, "zoom {}", r.app.s.zoom);
    assert_eq!(r.app.s.offset, 0.0, "a pinch does not tune");
}

/// The zoom goes far past the bins of the whole-band spectrum (4096 here):
/// the engine's zoom FFT draws a deep view, about 146 Hz of 2.4 MHz.
#[test]
fn the_phone_zooms_down_to_a_few_hundred_hertz() {
    let mut r = Rig::new();
    r.app.s.zoom = 16384.0;
    r.run(vec![]);
    r.run(vec![]);
    assert_eq!(r.app.s.zoom, 16384.0);
    assert!((r.view().rate - 2.4e6 / 16384.0).abs() < 1.0, "{}", r.view().rate);
    assert_eq!(r.app.max_zoom(), crate::settings::MAX_ZOOM);
    // without a spectrum (stopped) there is nothing to zoom into
    Arc::make_mut(&mut r.app.snap).spectrum.clear();
    assert_eq!(r.app.max_zoom(), 1.0);
}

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
