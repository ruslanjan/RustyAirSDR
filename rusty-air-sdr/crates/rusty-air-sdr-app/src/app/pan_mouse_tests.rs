// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;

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
