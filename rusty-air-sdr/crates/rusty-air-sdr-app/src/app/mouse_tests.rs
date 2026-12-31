// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the mouse on the spectrum and the waterfall: whole frames of the
//! window with pointer and wheel events, no GPU.

use super::*;
use eframe::App as _;
use egui::{Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, TouchPhase, pos2, vec2};

#[path = "edge_mouse_tests.rs"]
mod edges;

struct Rig {
    ctx: egui::Context,
    app: RustyAirSdrApp,
    frame: eframe::Frame,
    seq: u64,
    mods: Modifiers,
}

impl Rig {
    /// The window with a running FM receiver on 100 MHz, 2.4 MHz wide.
    fn new() -> Rig {
        Rig::in_context(egui::Context::default())
    }

    fn in_context(ctx: egui::Context) -> Rig {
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
        let mut rig = Rig { ctx, app, frame: eframe::Frame::_new_kittest(), seq: 0, mods: Modifiers::NONE };
        rig.run(vec![]);
        rig.run(vec![]);
        rig
    }

    fn run(&mut self, events: Vec<Event>) {
        self.seq += 1;
        Arc::make_mut(&mut self.app.snap).spectrum_seq = self.seq;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 840.0))),
            events: std::iter::once(Event::ModifiersChanged(self.mods)).chain(events).collect(),
            ..Default::default()
        };
        let (app, frame) = (&mut self.app, &mut self.frame);
        let mut out = self.ctx.run_ui(input, |ui| app.ui(ui, frame));
        out.textures_delta.clear();
    }

    fn move_to(&mut self, p: Pos2) {
        self.run(vec![Event::PointerMoved(p)]);
    }

    fn button(&mut self, p: Pos2, button: PointerButton, pressed: bool) {
        self.run(vec![Event::PointerButton { pos: p, button, pressed, modifiers: self.mods }]);
    }

    fn click(&mut self, p: Pos2) {
        self.move_to(p);
        self.button(p, PointerButton::Primary, true);
        self.button(p, PointerButton::Primary, false);
        self.run(vec![]);
    }

    fn drag(&mut self, from: Pos2, to: Pos2, button: PointerButton) {
        self.move_to(from);
        self.button(from, button, true);
        for k in 1..=4 {
            self.move_to(from + (to - from) * (k as f32 / 4.0));
        }
        self.button(to, button, false);
        self.run(vec![]);
    }

    fn wheel(&mut self, p: Pos2, notches: f32) {
        self.move_to(p);
        self.run(vec![Event::MouseWheel { unit: MouseWheelUnit::Line, delta: vec2(0.0, notches), phase: TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: self.mods }]);
        // egui smooths the wheel over some frames
        for _ in 0..30 {
            self.run(vec![]);
        }
    }

    /// Screen x of a frequency.
    fn x(&self, freq: f64) -> f32 {
        let g = &self.app.geom;
        let v = g.view.unwrap();
        g.x.0 + ((freq - v.lo()) / v.rate) as f32 * (g.x.1 - g.x.0)
    }

    fn in_spectrum(&self, freq: f64) -> Pos2 {
        pos2(self.x(freq), self.app.geom.spectrum.unwrap().center().y)
    }

    fn in_waterfall(&self, freq: f64) -> Pos2 {
        pos2(self.x(freq), self.app.geom.waterfall.unwrap().center().y)
    }
}

#[test]
fn click_and_drag_tune() {
    let mut r = Rig::new();
    r.click(r.in_spectrum(100.5e6));
    assert_eq!(r.app.s.offset, 500_000.0);
    r.click(r.in_waterfall(99.7e6));
    assert_eq!(r.app.s.offset, -300_000.0);
    // a drag takes the channel with it
    let (a, b) = (r.in_spectrum(99.7e6), r.in_spectrum(100.2e6));
    r.drag(a, b, PointerButton::Primary);
    assert_eq!(r.app.s.offset, 200_000.0);
    let (a, b) = (r.in_waterfall(100.2e6), r.in_waterfall(100.9e6));
    r.drag(a, b, PointerButton::Primary);
    assert_eq!(r.app.s.offset, 900_000.0);
    // the radio's centre did not move
    assert_eq!(r.app.s.center, 100e6);
}

#[test]
fn wheel_moves_the_channel() {
    let mut r = Rig::new();
    let p = r.in_spectrum(100.3e6);
    r.wheel(p, 1.0);
    assert_eq!(r.app.s.offset, 10_000.0);
    r.wheel(p, -3.0);
    assert_eq!(r.app.s.offset, -20_000.0);
    let p = r.in_waterfall(99.5e6);
    r.wheel(p, 2.0);
    assert_eq!(r.app.s.offset, 0.0);
    assert_eq!(r.app.s.zoom, 1.0);
    // outside the plots the wheel does nothing
    r.wheel(pos2(5.0, 5.0), 3.0);
    assert_eq!(r.app.s.offset, 0.0);
}

#[test]
fn wheel_at_the_band_edge_moves_a_radio() {
    let mut r = Rig::new();
    r.app.s.offset = 1_195_000.0;
    let p = r.in_spectrum(100e6);
    // a file can not move: the channel stops at the last step in the band (at the edge the engine gives no signal)
    r.app.s.source.kind = SourceType::File;
    r.wheel(p, 2.0);
    assert_eq!((r.app.s.offset, r.app.s.center), (1_190_000.0, 100e6));
    // a radio moves its centre and the channel stays there
    r.app.s.source.kind = SourceType::RtlUsb;
    r.wheel(p, 2.0);
    assert_eq!((r.app.s.offset, r.app.s.center), (1_190_000.0, 100.02e6));
}

#[test]
fn middle_80_retunes_at_either_edge_and_preserves_the_requested_frequency() {
    for sign in [1.0, -1.0] {
        let mut r = Rig::new();
        r.app.s.source.kind = SourceType::Device;
        r.app.s.source.device_driver = "airspy".into();
        Arc::make_mut(&mut r.app.snap).sample_rate = 6e6;
        r.app.clean_spectrum();
        r.app.s.offset = sign * 2.39e6;
        r.run(vec![]);
        let v = r.app.geom.view.unwrap();
        assert_eq!((v.center, v.rate), (100e6, 4.8e6));
        let part = r.app.spectrum_view.unwrap();
        assert!((part.0 - 0.1).abs() < 1e-9 && (part.1 - 0.9).abs() < 1e-9);
        assert_eq!(r.app.waterfall.width(), 4096);
        assert_eq!(r.app.waterfall.shown().0, 409..3687);
        r.wheel(r.in_spectrum(100e6), 2.0 * sign as f32);
        assert_eq!(r.app.s.center + r.app.s.offset, 100e6 + sign * 2.41e6);
        assert!(r.app.s.offset.abs() < 2.4e6);
        let v = r.app.geom.view.unwrap();
        assert_eq!((v.center, v.rate), (r.app.s.center, 4.8e6));
        // Absolute tuning just beyond the crop must not clamp to its last bin.
        r.app.tune_to(100e6 - sign * 2.45e6, false);
        assert_eq!(r.app.s.center + r.app.s.offset, 100e6 - sign * 2.45e6);
    }
}

#[test]
fn dial_and_marker_move_on_the_same_pointer_frame() {
    let mut r = Rig::new();
    let p = r.in_spectrum(100.3e6);
    r.move_to(p);
    r.button(p, PointerButton::Primary, true);
    r.move_to(p + vec2(32.0, 0.0));
    assert!(r.app.s.offset > 300e3);
    assert_eq!(r.app.geom.dial, r.app.shown_channel());
}

#[test]
fn hf_crop_follows_both_filter_edges_with_tune_beside() {
    for shift in [-30e3, 0.0, 30e3] {
        let mut r = Rig::new();
        r.app.s.source.kind = SourceType::Device;
        r.app.s.prefs.middle_80 = true;
        let snap = Arc::make_mut(&mut r.app.snap);
        snap.sample_rate = 912e3;
        snap.dc_shift = shift;
        let (lo, hi) = (-355_680.0 - shift, 369_360.0 - shift);
        snap.usable = Some((lo, hi));
        r.run(vec![]);
        let v = r.app.geom.view.unwrap();
        assert_eq!((v.lo(), v.hi()), (100e6 + lo, 100e6 + hi));
        assert_eq!(r.app.shown_channel(), 100e6);
        let (a, b) = r.app.steps_in_band(1000.0);
        assert!(a > lo && a <= lo + 1000.0 && b < hi && b >= hi - 1000.0);
    }
}

#[test]
fn reversing_tune_beside_keeps_old_columns_and_their_original_rf() {
    let mut r = Rig::new();
    r.app.s.source.kind = SourceType::Device;
    r.app.s.prefs.middle_80 = true;
    r.app.s.tune_step = 100.0;
    for shift in [30e3, -30e3] {
        let snap = Arc::make_mut(&mut r.app.snap);
        snap.sample_rate = 912e3;
        snap.dc_shift = shift;
        snap.usable = Some((-355_680.0 - shift, 369_360.0 - shift));
        for _ in 0..20 {
            r.run(vec![]);
        }
        if shift > 0.0 {
            continue;
        }
        let plot = r.app.geom.waterfall.unwrap();
        let p = pos2(plot.center().x, plot.top() + 31.0);
        let current = r.app.geom.view.unwrap().center;
        assert_eq!(current, 100e6 + 36_840.0);
        assert_eq!(r.app.waterfall.row_offset(0.0), 0.0);
        assert_eq!(r.app.waterfall.row_offset(31.0 / plot.height()), -60_000.0);
        let (cols, _) = r.app.waterfall.shown();
        assert!(r.app.waterfall.history(32).all(|row| row[cols.clone()].iter().all(|v| v.is_finite())));
        r.click(p);
        assert!((r.app.shown_channel() - (current - 60e3)).abs() < 100.0);
    }
}

#[test]
fn old_waterfall_rows_survive_a_large_retune_and_clicks_recall_the_original_rf() {
    let mut r = Rig::new();
    r.app.s.source.kind = SourceType::RtlUsb;
    r.app.s.prefs.middle_80 = true;
    for _ in 0..32 {
        r.run(vec![]);
    }
    // This screen column was 100.3 MHz when the row arrived.
    r.app.s.center = 105e6;
    Arc::make_mut(&mut r.app.snap).center = r.app.s.center;
    r.run(vec![]);
    let wf = &r.app.waterfall;
    assert!(wf.history(30).all(|row| row.iter().all(|v| v.is_finite())));
    let plot = r.app.geom.waterfall.unwrap();
    let p = pos2(r.x(105.3e6), plot.top() + 18.0);
    r.click(p);
    assert_eq!(r.app.s.center + r.app.s.offset, 100.3e6);
}

#[test]
fn fast_scrolling_waits_for_actual_fft_coverage_without_losing_any_steps() {
    use rusty_air_sdr_engine::SpectrumAt;
    for sign in [-1.0, 1.0] {
        let mut r = Rig::new();
        r.app.s.source.kind = SourceType::RtlUsb;
        r.app.s.prefs.middle_80 = true;
        Arc::make_mut(&mut r.app.snap).spectrum_at = Some(SpectrumAt { center: 100e6, dc_shift: 0.0 });
        r.run(vec![]);
        r.mods = Modifiers::SHIFT;
        // One notch fits in the 240 kHz of spare samples. Three do not.
        let p = r.in_spectrum(100e6);
        r.wheel(p, -sign as f32);
        assert_eq!(r.app.geom.view.unwrap().center, 100e6 + sign * 192e3);
        r.wheel(p, -2.0 * sign as f32);
        let target = 100e6 + sign * 576e3;
        assert_eq!(r.app.s.center, target);
        let covered = |r: &Rig| {
            let v = r.app.geom.view.unwrap();
            let data = r.app.picture().0;
            assert!(v.lo() >= data.lo() && v.hi() <= data.hi(), "view {v:?} outside {data:?}");
            assert_eq!(v.rate, 1.92e6);
            assert!(r.app.waterfall.shown().0.len() >= 3276);
        };
        covered(&r);
        // A known radio filter or a wrapped edge reduces the spare samples.
        Arc::make_mut(&mut r.app.snap).usable = Some((-960e3, 960e3));
        r.run(vec![]);
        assert_eq!(r.app.geom.view.unwrap().center, 100e6);
        Arc::make_mut(&mut r.app.snap).usable = None;
        Arc::make_mut(&mut r.app.snap).spectrum_at = Some(SpectrumAt { center: 100e6, dc_shift: sign * 125e3 });
        r.run(vec![]);
        assert_eq!(r.app.geom.view.unwrap().center, 100e6 + sign * 115e3);
        // Acknowledging the hardware centre does not mean the FFT has arrived.
        Arc::make_mut(&mut r.app.snap).center = target;
        r.run(vec![]);
        covered(&r);
        Arc::make_mut(&mut r.app.snap).spectrum_at = Some(SpectrumAt { center: target, dc_shift: 0.0 });
        r.run(vec![]);
        covered(&r);
        assert_eq!(r.app.geom.view.unwrap().center, target);
    }
}

#[test]
fn tune_beside_does_not_shift_the_zoomed_view_after_a_hop() {
    let mut r = Rig::new();
    r.app.s.source.kind = SourceType::Device;
    r.app.s.prefs.middle_80 = true;
    r.app.s.zoom = 5.0;
    r.app.view_pan = 80e3;
    for shift in [-30e3, 30e3, -30e3] {
        let snap = Arc::make_mut(&mut r.app.snap);
        snap.sample_rate = 912e3;
        snap.dc_shift = shift;
        snap.usable = Some((-355_680.0 - shift, 369_360.0 - shift));
        r.run(vec![]);
        assert_eq!(r.app.geom.view.unwrap().center, 100_116_840.0);
        assert!(r.app.waterfall.row_offset(1.5 / r.app.geom.waterfall.unwrap().height()).abs() < 1.0);
    }
}

#[test]
fn stepped_pan_uses_the_whole_capture_without_sending_each_mouse_move() {
    for sign in [-1.0, 1.0] {
        let mut r = Rig::new();
        r.app.s.source.kind = SourceType::Device;
        r.app.s.mode = ModeId("am");
        r.app.s.prefs.middle_80 = true;
        r.app.s.zoom = 725040.0 / 147300.0;
        let snap = Arc::make_mut(&mut r.app.snap);
        snap.sample_rate = 912000.0;
        snap.usable = Some((-355_680.0, 369_360.0));
        snap.mode = Some(ModeId("am"));
        r.run(vec![]);
        let start = r.app.s.center;
        let mut hops = Vec::new();
        // Four seconds at 60 Hz, 240 kHz/s. Count changed hardware targets
        // before any coalescing by the engine or the driver.
        for i in 1..=240 {
            let before = r.app.s.center;
            let band = r.app.display_band();
            let view = r.app.pan_drag(band, -4.0 * sign as f32, 1000.0, 128.0);
            r.app.set_view(view);
            assert!((r.app.s.center + view.pan - start - sign * i as f64 * 4000.0).abs() < 1.0);
            // Even at the channel limit, allow six more moves for a
            // 100 ms tune and FFT before reaching the old capture edge.
            let pan_on_old = r.app.s.center + view.pan - before;
            assert!(pan_on_old.abs() + 24e3 < (band.rate - view.visible(band).rate) * 0.5);
            if before != r.app.s.center {
                hops.push(i);
                println!("frame {i} target {} Hz from start", r.app.s.center - start);
                Arc::make_mut(&mut r.app.snap).center = r.app.s.center;
            }
            if i <= 80 {
                assert_eq!(r.app.s.center + r.app.s.offset, start);
            }
        }
        println!("960 kHz, 240 moves, centre requests on frames {hops:?}");
        assert!((3..=6).contains(&hops.len()));
        assert!(hops[0] >= 45);
        // Reverse within the current capture. The last target remains valid.
        let last = r.app.s.center;
        for _ in 0..25 {
            let view = r.app.pan_drag(r.app.display_band(), 4.0 * sign as f32, 1000.0, 128.0);
            r.app.set_view(view);
            assert_eq!(r.app.s.center, last);
        }
    }
}

#[test]
fn zoomed_hf_pan_leaves_room_for_the_radio_to_catch_up() {
    for sign in [-1.0, 1.0] {
        let mut r = Rig::new();
        r.app.s.source.kind = SourceType::Device;
        r.app.s.source.device_driver = "airspyhf".into();
        r.app.s.prefs.middle_80 = true;
        r.app.s.center = 7_076_000.0;
        r.app.s.zoom = 725040.0 / 147300.0;
        let snap = Arc::make_mut(&mut r.app.snap);
        snap.center = r.app.s.center;
        snap.sample_rate = 912000.0;
        snap.usable = Some((-355_680.0, 369_360.0));
        r.run(vec![]);
        let start = r.app.s.center;
        let original_view = r.app.geom.view.unwrap();
        let band = r.app.display_band();
        let view = r.app.pan_drag(band, -sign as f32 * 291.0, 1000.0, 128.0);
        r.app.set_view(view);
        r.run(vec![]);
        let pending = r.app.geom.view.unwrap();
        assert!(pending.lo() >= start - 355_680.0 && pending.hi() <= start + 369_360.0, "{pending:?}");
        assert!((r.app.s.center - start) * sign > 0.0, "still waiting at the filter edge");
        Arc::make_mut(&mut r.app.snap).center = r.app.s.center;
        r.run(vec![]);
        let v = r.app.geom.view.unwrap();
        assert!((v.center - original_view.center - sign * 291000.0).abs() < 2.0, "{v:?}");
        assert!((r.app.s.center + r.app.s.offset - start).abs() < 1.0);
    }
}

#[test]
fn middle_80_limits_zoom_and_pans_before_moving_the_radio() {
    let mut r = Rig::new();
    r.app.s.source.kind = SourceType::RtlUsb;
    r.app.s.prefs.middle_80 = true;
    r.app.s.zoom = 2.0;
    r.run(vec![]);
    let p = r.in_waterfall(100e6);
    r.mods = Modifiers::SHIFT;
    r.wheel(p, -3.0);
    assert_eq!(r.app.s.center, 100e6);
    assert!((r.app.view_pan - 288e3).abs() < 1.0);
    r.wheel(p, -3.0);
    // The second scroll opens up a new capture around the destination.
    assert_eq!(r.app.s.center, 100.576e6);
    assert!(r.app.view_pan.abs() < 1.0);
    assert_eq!(r.app.s.center + r.app.s.offset, 100e6);
    Arc::make_mut(&mut r.app.snap).center = r.app.s.center;
    r.run(vec![]);
    r.mods = Modifiers::CTRL;
    r.wheel(p, -20.0);
    let v = r.app.geom.view.unwrap();
    assert_eq!((v.center, v.rate), (r.app.s.center, 1.92e6));
    r.mods = Modifiers::NONE;
    r.app.s.prefs.wheel_zooms = true;
    r.wheel(p, -3.0);
    assert_eq!(r.app.geom.view.unwrap(), v);
    let (a, b) = (r.in_spectrum(v.center + 150e3), r.in_spectrum(v.center));
    r.drag(a, b, PointerButton::Middle);
    assert!((r.app.s.center - v.center - 150e3).abs() < 1e3);
    assert_eq!(r.app.view_pan, 0.0);
    // Changing to a recording keeps the preference dormant.
    r.app.s.source.kind = SourceType::File;
    r.run(vec![]);
    assert_eq!(r.app.geom.view.unwrap().rate, 2.4e6);
}

#[test]
fn ctrl_wheel_zooms_at_the_pointer() {
    let mut r = Rig::new();
    let f = 100.6e6;
    let p = r.in_spectrum(f);
    r.mods = Modifiers::CTRL;
    r.wheel(p, 3.0);
    r.mods = Modifiers::NONE;
    let zoom = r.app.s.zoom;
    assert!(zoom > 1.5, "{zoom}");
    assert_eq!(r.app.s.offset, 0.0);
    // the frequency under the pointer stayed there
    assert!((r.x(f) - p.x).abs() < 1.0, "{} {}", r.x(f), p.x);
    // the waterfall kept its history of the whole band
    assert_eq!(r.app.waterfall.width(), 4096);
    assert!(r.app.waterfall.shown().0.len() < 4096);

    // a drag with the right button pans; the channel does not move
    let before = r.app.geom.view.unwrap().center;
    let (a, b) = (r.in_waterfall(100.6e6), r.in_waterfall(100.5e6));
    r.drag(a, b, PointerButton::Secondary);
    let after = r.app.geom.view.unwrap().center;
    assert!((after - before - 100e3).abs() < 5e3, "{}", after - before);
    assert_eq!(r.app.s.offset, 0.0);

    // Shift + wheel pans by a tenth of the view per notch
    r.mods = Modifiers::SHIFT;
    let p = r.in_spectrum(after);
    r.wheel(p, 1.0);
    r.mods = Modifiers::NONE;
    let v = r.app.geom.view.unwrap();
    assert!((v.center - (after - 0.1 * v.rate)).abs() < 1.0);

    // a new channel out of the view brings the view to it
    r.app.s.offset = -1.0e6;
    r.run(vec![]);
    r.run(vec![]);
    let v = r.app.geom.view.unwrap();
    assert!((v.lo()..=v.hi()).contains(&99e6));

    // Ctrl + wheel down goes back to the whole band
    r.mods = Modifiers::CTRL;
    let p = r.in_spectrum(99e6);
    r.wheel(p, -20.0);
    assert_eq!(r.app.s.zoom, 1.0);
}

#[test]
fn divider_and_level_slider() {
    let mut r = Rig::new();
    let d = r.app.geom.divider.unwrap().center();
    let h0 = r.app.geom.spectrum.unwrap().height();
    r.drag(d, d + vec2(0.0, 100.0), PointerButton::Primary);
    assert!(r.app.s.spec_frac > 0.5, "{}", r.app.s.spec_frac);
    let h1 = r.app.geom.spectrum.unwrap().height();
    assert!((h1 - h0 - 100.0).abs() < 12.0, "{h0} {h1}");

    // the Max slider: a drag down lowers the top of the spectrum and turns
    // the automatic levels off
    assert!(r.app.s.auto_range);
    let (_, top) = r.app.spectrum.shown_range().unwrap();
    let s = r.app.geom.max_slider.unwrap();
    // the handle is at the value: find its y on the slider (-150 .. 20 dB, top = 20)
    let y = s.bottom() - (top + 150.0) / 170.0 * s.height();
    r.drag(pos2(s.center().x, y), pos2(s.center().x, y + 30.0), PointerButton::Primary);
    assert!(!r.app.s.auto_range);
    assert!(r.app.s.spec_max_db < top - 5.0, "{} {top}", r.app.s.spec_max_db);
    assert!(r.app.s.spec_min_db < r.app.s.spec_max_db - 4.9);
}

#[test]
fn scale_drag_pans_inside_the_capture_before_retuning() {
    for kind in [SourceType::File, SourceType::RtlUsb] {
        let mut r = Rig::new();
        r.app.s.source.kind = kind;
        r.app.s.zoom = 8.0;
        r.run(vec![]);
        r.run(vec![]);
        let y = r.app.geom.scale.unwrap().center().y;
        r.drag(pos2(r.x(100.05e6), y), pos2(r.x(100.0e6), y), PointerButton::Primary);
        assert_eq!(r.app.s.center, 100e6);
        assert!((r.app.geom.view.unwrap().center - 100.05e6).abs() < 1e3);
    }
}

#[test]
fn scale_drag_moves_the_radio() {
    let mut r = Rig::new();
    let s = r.app.geom.scale.unwrap();
    let (a, b) = (pos2(r.x(100.4e6), s.center().y), pos2(r.x(100.0e6), s.center().y));
    // a file has no centre to move
    r.app.s.source.kind = SourceType::File;
    r.drag(a, b, PointerButton::Primary);
    assert_eq!(r.app.s.center, 100e6);
    // a radio: the scale moves left by 400 kHz, so the centre goes up by 400 kHz
    r.app.s.source.kind = SourceType::RtlUsb;
    r.drag(a, b, PointerButton::Primary);
    assert!((r.app.s.center - 100.4e6).abs() < 5e3, "{}", r.app.s.center);
    assert_eq!(r.app.s.center + r.app.s.offset, 100e6, "the channel stays on its frequency");
    // The dial moves now. At 1x there are no spare samples, so the axis
    // stays with the old FFT instead of opening a 400 kHz hole.
    let v = r.app.geom.view.unwrap();
    assert_eq!(v.center, 100e6);
    assert_eq!(r.app.display_band().center, r.app.s.center);
    Arc::make_mut(&mut r.app.snap).center = r.app.s.center;
    r.run(vec![]);
    assert_eq!(r.app.geom.view.unwrap().center, r.app.s.center);
    assert!((r.x(100.4e6) - b.x).abs() < 3.0, "{} {}", r.x(100.4e6), b.x);
}

#[test]
fn a_right_or_middle_drag_at_the_band_edge_moves_a_radio() {
    for button in [PointerButton::Secondary, PointerButton::Middle] {
        for waterfall in [false, true] {
            let mut r = Rig::new();
            let at = |r: &Rig, f| if waterfall { r.in_waterfall(f) } else { r.in_spectrum(f) };
            let (a, b) = (at(&r, 100.4e6), at(&r, 100.0e6));
            // a file cannot tune: the whole band is on the screen, nothing moves
            r.app.s.source.kind = SourceType::File;
            r.drag(a, b, button);
            assert_eq!((r.app.s.center, r.app.s.offset, r.app.view_pan), (100e6, 0.0, 0.0));
            // a radio goes on where the band ends
            r.app.s.source.kind = SourceType::RtlUsb;
            r.drag(a, b, button);
            assert!((r.app.s.center - 100.4e6).abs() < 5e3, "{}", r.app.s.center);
            // Zoomed in: leave room for more movement after crossing the edge.
            r.app.s.center = 100e6;
            (r.app.s.zoom, r.app.view_pan) = (4.0, 0.8e6);
            r.run(vec![]);
            r.run(vec![]);
            let (a, b) = (at(&r, 100.9e6), at(&r, 100.6e6));
            r.drag(a, b, button);
            assert!(r.app.view_pan.abs() < 0.8e6, "{}", r.app.view_pan);
            assert!((r.app.s.center + r.app.view_pan - 101.1e6).abs() < 5e3);
        }
    }
}

#[test]
fn a_drag_is_in_the_picture_of_its_own_frame() {
    // the scale, and the picture with the right button
    for (button, scale) in [(PointerButton::Primary, true), (PointerButton::Secondary, false)] {
        let mut r = Rig::new();
        r.app.s.source.kind = SourceType::RtlUsb;
        r.app.s.prefs.middle_80 = true;
        r.run(vec![]);
        let mut a = r.in_waterfall(100.2e6);
        if scale {
            a.y = r.app.geom.scale.unwrap().center().y;
        }
        r.move_to(a);
        r.button(a, button, true);
        r.move_to(a + vec2(20.0, 0.0));
        let x = r.x(100.2e6);
        for k in 1..=5 {
            let dx = -12.0 * k as f32;
            r.move_to(a + vec2(20.0 + dx, 0.0));
            assert!((r.x(100.2e6) - x - dx).abs() < 0.5, "{dx}: {}", r.x(100.2e6) - x);
        }
    }
}

#[test]
fn right_click_menu_identifies_the_signal() {
    let mut r = Rig::new();
    // a signal 100 kHz wide at 100.5 MHz (2.4 MHz over 4096 bins)
    let bin = 2.4e6 / 4096.0;
    let (a, b) = (((1.65e6 / bin) as usize), ((1.75e6 / bin) as usize));
    for v in &mut Arc::make_mut(&mut r.app.snap).spectrum[a..b] {
        *v = -50.0;
    }
    r.run(vec![]);
    let p = r.in_spectrum(100.51e6);
    r.move_to(p);
    r.button(p, PointerButton::Secondary, true);
    r.button(p, PointerButton::Secondary, false);
    r.run(vec![]);
    let f = r.app.menu_freq.unwrap();
    assert!((f - 100.51e6).abs() < 3e3, "{f}");
    // the region is the signal with some room, not the place of the pointer
    let g = &r.app.geom;
    let axis = super::central::test_axis(g.view.unwrap(), g.x);
    let (lo, hi) = r.app.identify_region_for_test(axis, f);
    assert!((430e3..=450e3).contains(&lo) && (550e3..=570e3).contains(&hi), "{lo} {hi}");
    // only noise: a small region around the pointer
    let (lo, hi) = r.app.identify_region_for_test(axis, 99.5e6);
    assert!(lo < -500e3 && hi > -500e3 && hi - lo < 120e3, "{lo} {hi}");
    // a right-click did not move the channel or the view
    assert_eq!((r.app.s.offset, r.app.s.zoom), (0.0, 1.0));
}

#[test]
fn identify_leaves_out_the_end_without_signal() {
    let mut r = Rig::new();
    // tuned 300 kHz beside the DC spike: the top eighth holds no signal; the other end is a filter edge
    let s = &mut Arc::make_mut(&mut r.app.snap);
    s.dc_shift = 300e3;
    for (v, e) in s.spectrum.iter_mut().zip(crate::widgets::auto_levels_probe::band(4096, 0.10, 0.05, 45.0)) {
        *v = e;
    }
    s.spectrum[3584..].fill(-160.0);
    r.run(vec![]);
    let g = &r.app.geom;
    let axis = super::central::test_axis(g.view.unwrap(), g.x);
    // only noise there: a small region, not all of the band
    let (lo, hi) = r.app.identify_region_for_test(axis, 100.2e6);
    assert!(hi - lo < 120e3, "{lo} {hi}");
}

#[test]
fn the_edges_that_the_radio_tells_are_used_at_once() {
    let mut r = Rig::new();
    // 25 % of the band on each side is 12 dB lower: no edge that can be known by its shape
    let quiet = crate::widgets::auto_levels_probe::band(4096, 0.25, 0.002, 12.0);
    // Measure this source from its first frame, without averaging in the
    // flat placeholder spectrum Rig used to lay out the window.
    r.app.spectrum.new_source();
    Arc::make_mut(&mut r.app.snap).spectrum = quiet;
    r.run(vec![]);
    let floor = |r: &Rig| r.app.spectrum.shown_range().unwrap().0;
    let click = |r: &Rig| {
        let g = &r.app.geom;
        let (lo, hi) = r.app.identify_region_for_test(super::central::test_axis(g.view.unwrap(), g.x), 100.2e6);
        hi - lo
    };
    assert_eq!(r.app.geom.inner, (0.0, 1.0));
    let guessed = floor(&r);
    assert!(click(&r) > 1e6, "{}", click(&r));
    // the radio tells it: 0.26 .. 0.74 of the 2.4 MHz, from the next frame on
    Arc::make_mut(&mut r.app.snap).usable = Some((-576e3, 576e3));
    r.run(vec![]);
    let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9;
    assert!(near(r.app.geom.inner, (0.26, 0.74)), "{:?}", r.app.geom.inner);
    assert!(click(&r) < 120e3, "{}", click(&r));
    for _ in 0..60 {
        r.run(vec![]);
    }
    assert!(floor(&r) > guessed + 8.0, "{} {guessed}", floor(&r));
    // another rate of the radio, then a source that tells nothing
    let s = Arc::make_mut(&mut r.app.snap);
    (s.sample_rate, s.usable) = (1.2e6, Some((-480e3, 420e3)));
    r.run(vec![]);
    assert!(near(r.app.geom.inner, (0.1, 0.85)), "{:?}", r.app.geom.inner);
    Arc::make_mut(&mut r.app.snap).usable = None;
    r.run(vec![]);
    assert_eq!(r.app.geom.inner, (0.0, 1.0));
}

#[test]
fn a_zoomed_view_asks_for_a_finer_spectrum_and_draws_it() {
    let mut r = Rig::new();
    assert_eq!(r.app.spectrum_view, None, "the whole band has no finer part");
    r.app.s.zoom = 16.0;
    r.run(vec![]);
    // the view is 1/16 of the band around the centre
    let (lo, hi) = r.app.spectrum_view.unwrap();
    assert!((lo - (0.5 - 1.0 / 32.0)).abs() < 1e-9 && (hi - (0.5 + 1.0 / 32.0)).abs() < 1e-9, "{lo} {hi}");
    assert!(!r.app.waterfall.fine_shown());
    // the engine answers with 4096 bins of 0.4375..0.5625 (an FFT of 32768)
    let detail = rusty_air_sdr_engine::SpectrumDetail { spectrum: vec![-104.0; 4096], span: (0.4375, 0.5625), fft_size: 32768, rbw_hz: 146.8, ..Default::default() };
    Arc::make_mut(&mut r.app.snap).detail = Some(Arc::new(detail));
    r.run(vec![]);
    assert!(r.app.waterfall.fine_shown());
    // 2048 of its columns are on the screen (the history of the band had 256 there)
    assert_eq!(r.app.waterfall.shown().0, 1024..3072);
    // a view that leaves the detail shows the band again, until the engine follows
    r.app.view_pan = 0.9e6;
    r.run(vec![]);
    assert!(!r.app.waterfall.fine_shown());
    assert_eq!(r.app.waterfall.shown().0.len(), 256);
}

/// Reading the sound outputs takes a while on Windows and macOS. The "Find devices" button was narrower until then,
/// and when it grew the left panel and the spectrum moved: a click in that moment tuned beside the signal.
#[test]
fn finding_sound_outputs_does_not_move_the_spectrum() {
    fn slow() -> Vec<rusty_air_sdr_engine::OutputDevice> {
        std::thread::sleep(std::time::Duration::from_secs(1));
        Vec::new()
    }
    let ctx = egui::Context::default();
    crate::widgets::sound_output::read(&ctx, true, slow);
    let mut r = Rig::in_context(ctx);
    assert!(crate::widgets::sound_output::reading(&r.ctx), "the frames came before the list");
    let x = r.app.geom.x;
    while crate::widgets::sound_output::reading(&r.ctx) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    r.run(vec![]);
    r.run(vec![]);
    assert_eq!(r.app.geom.x, x);
}
