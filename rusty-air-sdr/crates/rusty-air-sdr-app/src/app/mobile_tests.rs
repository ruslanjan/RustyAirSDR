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
fn hf_auto_tune_on_the_phone_fits_once_and_yields_to_manual_tuning() {
    use egui_kittest::kittest::NodeT;
    use rusty_air_sdr_engine::EngineConfig;
    let mut app = new_app();
    app.s.mode = ModeId("am");
    app.s.source.kind = SourceType::TestSignal;
    app.s.source.test_mode = app.s.mode;
    app.s.center = default_frequency(app.s.mode);
    app.s.offset = 389.0;
    app.s.tune_step = 5_000.0;
    let mut h = harness(app, PHONE);
    h.run();
    let button = h.get_by_label("Auto tune");
    assert!(button.accesskit_node().is_disabled());
    assert!(button.rect().height() >= 44.0 && button.rect().right() <= PHONE.x);
    assert!(h.query_by_label("Start reception to use Auto tune.").is_some());

    let app = &mut h.state_mut().0;
    app.engine = EngineSlot::spawn(EngineConfig {
        source: SourceKind::TestSignal(app.s.mode),
        mode: app.s.mode,
        offset: app.s.offset,
        audio: false,
        ..EngineConfig::default()
    }, true);
    let start = Instant::now();
    while h.get_by_label("Auto tune").accesskit_node().is_disabled() {
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", h.state().0.snap.error);
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    let centre = h.state().0.s.center;
    h.get_by_label("Auto tune").click();
    h.run_steps(3);
    assert!(h.state().0.auto_tune.is_some());
    let start = Instant::now();
    while h.state().0.auto_tune.is_some() || h.state().0.snap.offset != 0.0 {
        assert!(start.elapsed() < Duration::from_secs(5), "offset {}, notice {:?}",
            h.state().0.s.offset, crate::notice::current(&h.ctx));
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    let app = &h.state().0;
    assert_eq!((app.s.mode, app.s.center, app.s.offset, app.s.step()), (ModeId("am"), centre, 0.0, 5000.0));
    assert_eq!(app.s.params["am"]["bandwidth_khz"], "6");
    h.get_by_label("Auto tune").click();
    h.run_steps(3);
    assert!(h.state().0.auto_tune.is_some());
    h.get_by_label("+10 Hz").click();
    h.run_steps(3);
    assert!(h.state().0.auto_tune.is_none());
    assert_eq!(h.state().0.s.offset, 10.0);
}

#[test]
fn hf_quick_tuning_keeps_the_station_and_coarse_step() {
    let mut app = new_app();
    app.s.mode = ModeId("usb");
    app.s.source.kind = crate::settings::SourceType::Device;
    app.s.mode_tunes = true;
    app.s.tune_step = 5_000.0;
    app.s.center = 7_100_000.0;
    app.s.offset = 137.0;
    // The radio has settled 3 Hz above the requested centre.
    app.sent.center = Some(app.s.center);
    app.snap = Arc::new(Snapshot {
        running: true,
        center: 7_100_003.0,
        mode: Some(app.s.mode),
        params: vec![
            rusty_air_sdr_core::Param::float("low_cut_hz", "Low cut", 150.0, 0.0, 1000.0),
            rusty_air_sdr_core::Param::float("high_cut_hz", "High cut", 2700.0, 1500.0, 6000.0),
        ],
        ..Snapshot::default()
    });
    let mut h = harness(app, PHONE);
    h.run();
    for label in ["−10 Hz", "+10 Hz", "LSB", "AM", "USB"] {
        let rect = h.query_all_by_label(label).find(|n| n.rect().height() >= 44.0).expect(label).rect();
        assert!(rect.width() >= 44.0 && rect.right() <= PHONE.x, "{label} {rect:?}");
    }
    h.get_by_label("+10 Hz").click();
    h.run();
    assert_eq!(h.state().0.s.offset, 147.0);
    for (value, text) in [(7_100_150.0, "7100151"), (2700.0, "2450")] {
        let field = h.get_by(|n| n.role() == egui::accesskit::Role::SpinButton && n.numeric_value() == Some(value));
        assert!(field.rect().height() >= 44.0 && field.rect().right() <= PHONE.x);
        field.click();
        h.run();
        h.get_by(|n| n.is_focused()).type_text(text);
        h.key_press(egui::Key::Enter);
        h.run();
    }
    assert_eq!(h.state().0.channel_band(), (150.0, 2450.0));
    h.get_by_label("LSB").click();
    h.run();
    let app = &h.state().0;
    assert_eq!(app.s.mode, ModeId("lsb"));
    assert_eq!((app.s.center, app.s.offset, app.s.step()), (7_100_000.0, 148.0, 5_000.0));
    assert_eq!(app.s.params["usb"]["high_cut_hz"], "2450");
    assert!(app.live_filter().is_none());
    assert!(h.query_by_label("High cut").is_none());
}

#[test]
fn hf_quick_tuning_respects_fixed_bands_and_detector() {
    use rusty_air_sdr_core::Param;
    let mut app = new_app();
    app.s.mode = ModeId("am");
    app.s.source.kind = crate::settings::SourceType::File;
    app.s.center = 7_100_000.0;
    app.s.offset = -23_995.0;
    app.snap = Arc::new(Snapshot {
        mode: Some(app.s.mode),
        center: app.s.center,
        sample_rate: 48_000.0,
        params: vec![Param::float("bandwidth_khz", "Bandwidth", 6.0, 0.04, 20.0)],
        ..Snapshot::default()
    });
    let mut h = harness(app, vec2(1024.0, 700.0));
    h.run();
    assert_eq!(h.get_by_label("LSB").rect().top(), h.get_by_label("USB").rect().top());
    h.get_by_label("−10 Hz").click();
    h.run();
    assert_eq!((h.state().0.s.center, h.state().0.s.offset), (7_100_000.0, -24_000.0));
    h.get_by(|n| n.role() == egui::accesskit::Role::SpinButton && n.value().is_some_and(|v| v == "6.00 kHz")).click();
    h.run();
    h.get_by(|n| n.is_focused()).type_text("8.5");
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(h.state().0.s.params["am"]["bandwidth_khz"], "8.5");
    h.get_by_label("USB").click();
    h.run();
    assert_eq!(h.state().0.s.mode, ModeId("usb"));
    let snap = Arc::make_mut(&mut h.state_mut().0.snap);
    snap.mode = Some(ModeId("usb"));
    snap.params = vec![
        Param::choice("detector", "Detector", "CW", &["Voice", "CW"]),
        Param::float("high_cut_hz", "High cut (Hz)", 2700.0, 1500.0, 6000.0),
    ];
    h.run();
    assert!(h.query_by_label("High cut").is_none());
    assert!(h.query_by_label("Bandwidth").is_none());
    assert!(h.query_by_label("Auto tune").is_none());
}

#[test]
fn phone_filter_readout_shows_both_edges_with_the_controls() {
    let mut app = new_app();
    app.s.mode = ModeId("am");
    app.snap = Arc::new(Snapshot {
        mode: Some(app.s.mode),
        params: vec![rusty_air_sdr_core::Param::float("bandwidth_khz", "Bandwidth", 6.0, 1.0, 20.0)],
        ..Snapshot::default()
    });
    app.show_phone_tab(PhoneTab::Results);
    app.tab = Tab::Params;
    let mut h = harness(app, PHONE);
    h.run();
    let rect = h.get_by_label("Filter 6000 Hz   -3000 to +3000 Hz").rect();
    assert!(rect.right() <= PHONE.x && rect.bottom() <= PHONE.y);
}

#[test]
fn phone_tuner_shows_live_hf_bandwidth_and_selects_a_radio_rate() {
    let mut app = new_app();
    app.s.source.kind = crate::settings::SourceType::Device;
    app.s.source.device_driver = "airspyhf".into();
    app.sent.source = app.s.source.to_kind().ok();
    app.snap = Arc::new(Snapshot {
        running: true,
        sample_rate: 768_000.0,
        asked_rate: 2.4e6,
        auto_rate: 2.4e6,
        rates: vec![768_000.0, 192_000.0],
        ..Snapshot::default()
    });
    app.show_phone_tab(PhoneTab::Radio);
    app.more.show = Some("tuner".into());
    let mut h = harness(app, PHONE);
    h.run();
    let live = h.get_by_label("Live 768 ksps · 652.8 kHz usable").rect();
    assert!(live.right() <= PHONE.x && live.bottom() <= PHONE.y);
    h.get_by_label("Changing the rate reopens the radio.");
    h.get_by(|n| n.role() == egui::accesskit::Role::ComboBox && n.value().is_some_and(|v| v == "Auto (768 ksps)")).click();
    h.run();
    let choice = h.get_by_label("192 ksps · 127.68 kHz usable");
    assert!(choice.rect().right() <= PHONE.x && choice.rect().height() >= 22.0);
    choice.click();
    h.run();
    assert_eq!(h.state().0.s.sample_rate, Some(192_000.0));
}

#[test]
fn phone_radio_uses_hf_plus_gain_steps() {
    let mut app = new_app();
    app.s.source.kind = crate::settings::SourceType::Device;
    app.s.source.device_driver = "airspyhf".into();
    app.s.gain_auto = false;
    app.s.gain_db = 42.0;
    let mut h = harness(app, PHONE);
    h.run();
    h.get_by_label("Radio").click();
    h.run();
    let slider = h.get_by(|node| node.role() == egui::accesskit::Role::Slider
        && node.numeric_value() == Some(42.0));
    assert!(slider.rect().right() <= PHONE.x);
    let c = h.state().0.s.gain_range();
    assert_eq!((c.min, c.max, c.step), (0.0, 48.0, 6.0));
}

#[test]
fn radio_view_tracks_usable_passband_until_manual_zoom() {
    let mut r = Rig::new();
    r.app.sent.source = Some(SourceKind::Device { driver: "airspyhf".into(), args: String::new() });
    let snap = Arc::make_mut(&mut r.app.snap);
    snap.sample_rate = 768_000.0;
    snap.dc_shift = 30_000.0;
    r.run(vec![]);
    assert!((r.view().rate - 614_400.0).abs() < 1.0);
    assert_eq!(r.view().center, 100e6 - 30_000.0);
    Arc::make_mut(&mut r.app.snap).dc_shift = -30_000.0;
    r.run(vec![]);
    assert_eq!(r.view().center, 100e6 + 30_000.0);
    let snap = Arc::make_mut(&mut r.app.snap);
    snap.sample_rate = 192_000.0;
    snap.dc_shift = 30_000.0;
    r.run(vec![]);
    assert!((r.view().lo() - (100e6 - 96_000.0)).abs() < 1.0);
    assert!((r.view().hi() - (100e6 + 46_800.0)).abs() < 1.0);
    // A measured passband wins over the generic radio profile.
    Arc::make_mut(&mut r.app.snap).usable = Some((-93_000.0, 32_000.0));
    r.run(vec![]);
    assert!((r.view().rate - 125_000.0).abs() < 1.0);
    assert_eq!(r.view().center, 100e6 - 30_500.0);
    r.app.s.zoom = 1.0; // All
    r.run(vec![]);
    r.run(vec![]);
    assert_eq!(r.view().rate, 192_000.0);
    assert_eq!(r.view().center, 100e6);
}

fn new_app() -> RustyAirSdrApp {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx);
    RustyAirSdrApp::new(&cc, Options { no_engine: true, ..Options::default() })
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
    assert_eq!(r.app.s.offset, 0.0);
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

#[test]
fn the_move_of_old_recordings_is_shown_while_it_runs() {
    let mut h = harness(new_app(), PHONE);
    h.run();
    crate::filedlg::set_moving(Some("Moving the recordings to Download: 3 files done…".into()));
    h.step();
    let r = h.get_by_label_contains("3 files done").rect();
    assert!(r.left() >= 0.0 && r.right() <= PHONE.x, "{r:?}");
    crate::filedlg::set_moving(None);
    h.step();
    assert!(h.query_by_label_contains("3 files done").is_none());
}

#[test]
fn a_gap_in_a_recording_is_told_in_the_width_of_the_phone() {
    let mut h = harness(new_app(), PHONE);
    h.run();
    crate::filedlg::set_notice(crate::panels::audio::pause_text(49.4));
    h.step();
    h.step(); // the bar has the height of the note from the second frame on
    let r = h.get_by_label_contains("paused for 49 s").rect();
    assert!(r.left() >= 0.0 && r.right() <= PHONE.x, "{r:?}");
    let ok = h.get_by_label("OK").rect();
    assert!(ok.right() <= PHONE.x && ok.bottom() <= PHONE.y && ok.height() >= 44.0, "{ok:?}");
    assert!(ok.top() > 600.0 && r.right() <= ok.left(), "beside the text, and the note is not higher than it: {r:?} {ok:?}");
}
