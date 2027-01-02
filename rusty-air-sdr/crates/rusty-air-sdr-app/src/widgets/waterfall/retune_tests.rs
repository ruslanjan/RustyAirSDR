// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the waterfall while the radio goes to other frequencies.

use super::*;

const RATE: f64 = 1.024e6;
/// The band: 1024 bins of 1 kHz. The detail: an FFT of 16384 (62.5 Hz), 2048 bins, an eighth of the band.
const FFT: usize = 16384;
const BINS: usize = 2048;

/// A band with a carrier at `f`.
fn band(center: f64, f: f64) -> Vec<f32> {
    let mut v = vec![-90.0; 1024];
    let k = (f - center + RATE / 2.0) / 1e3;
    if (0.0..1024.0).contains(&k) {
        v[k as usize] = -20.0;
    }
    v
}

fn detail(center: f64, lo: f64, f: f64) -> Vec<f32> {
    let mut v = vec![-102.0; BINS];
    let k = (f - (center + (lo - 0.5) * RATE)) / (RATE / FFT as f64);
    if (0.0..BINS as f64).contains(&k) {
        v[k as usize] = -20.0;
    }
    v
}

/// The frequencies of the columns over -50 dB of each row (newest first).
fn carriers(ring: &Ring, span: (f64, f64), center: f64, rows: usize) -> Vec<Vec<f64>> {
    let col = (span.1 - span.0) / ring.width() as f64;
    let freq = |i: usize| center + (span.0 + (i as f64 + 0.5) * col - 0.5) * RATE;
    (0..rows).map(|a| ring.row_by_age(a).iter().enumerate().filter(|(_, v)| **v > -50.0).map(|(i, _)| freq(i)).collect()).collect()
}

fn fine_carriers(w: &Waterfall, center: f64, rows: usize) -> Vec<Vec<f64>> {
    let f = w.fine.as_ref().unwrap();
    // the whole history as a part of the band
    let (a, b) = f.local((0.47, 0.48), w.pos).unwrap();
    let width = 0.01 / (b - a);
    carriers(&f.ring, (0.47 - a * width, 0.47 - a * width + width), center, rows)
}

#[test]
fn live_retunes_keep_full_rows_in_place_and_recover_their_rf() {
    let mut w = Waterfall::default();
    let f = 7_420_500.0;
    let centers = [7_360_000.0, 7_560_000.0];
    for (seq, center) in centers.into_iter().enumerate() {
        w.follow_live(center, RATE);
        w.feed(&band(center, f), seq as u64, None);
    }
    // The middle 80% still contains the carrier, though the previous
    // capture no longer covers the whole screen. One pixel per kHz.
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(819.2, 16.0));
    let mut out = egui::Context::default().run_ui(Default::default(), |ui| {
        w.paint(ui, rect, (0.1, 0.9), ColorMap::Turbo, WfLevels::Fixed(-100.0, -20.0));
    });
    out.textures_delta.clear();
    let tex = w.texture.as_ref().unwrap().id();
    for (age, center) in centers.into_iter().rev().enumerate() {
        let y = age as f32 + 0.5;
        let quad = out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Mesh(m) if m.texture_id == tex && m.calc_bounds().y_range().contains(y) => Some(m.calc_bounds()),
            _ => None,
        }).expect("the row is visible");
        assert!(quad.left() <= rect.left() && quad.right() >= rect.right());
        assert!((quad.center().x - rect.center().x).abs() < 0.01);
        let x = quad.center().x + ((f - center) / 1000.0) as f32;
        let rf = centers[1] + f64::from(x - rect.center().x) * 1e3 + w.row_offset(y / rect.height());
        assert!((rf - f).abs() < 0.1, "carrier on row {age} at {rf}, expected {f}");
    }
}

#[test]
fn stepped_capture_keeps_the_same_carrier_under_the_pointer() {
    let ctx = egui::Context::default();
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(256.0, 16.0));
    for limit in [2048, 1024] {
        let mut w = Waterfall::default();
        let carrier = 7_620_500.0;
        let input = || egui::RawInput { max_texture_side: Some(limit), ..Default::default() };
        let levels = WfLevels::Fixed(-100.0, -20.0);
        // The view is 128 kHz wide. Its centre stays at 7.6 MHz across
        // a 200 kHz change of hardware centre.
        for (seq, center) in [7.4e6, 7.6e6, 7.6e6].into_iter().enumerate() {
            w.follow_live(center, RATE);
            w.set_live_pan(800e3);
            let db: Vec<_> = band(center, carrier).into_iter().flat_map(|v| [v, v]).collect();
            w.feed(&db, seq as u64, None);
            let lo = 0.5 + (7.6e6 - center - 64e3) / RATE;
            let mut out = ctx.run_ui(input(), |ui| w.paint(ui, rect, (lo, lo + 0.125), ColorMap::Turbo, levels));
            if seq == 2 {
                for tex in w.pan_history.iter().chain(w.texture.iter()) {
                    assert!(out.textures_delta.set[&tex.id()].iter().all(|d| d.image.height() == 1));
                }
            }
            out.textures_delta.clear();
            for age in 0..=seq {
                let y = age as f32 + 0.5;
                let quad = out.shapes.iter().find_map(|s| match &s.shape {
                    egui::Shape::Mesh(m) if m.calc_bounds().y_range().contains(y) => Some(m.calc_bounds()),
                    _ => None,
                }).unwrap();
                let old = if age == seq { 7.4e6 } else { 7.6e6 };
                let col = (0.5 + (carrier - old) / RATE) * 2048.0;
                let cols = if old == center { w.held.0.clone() } else { 0..2048 };
                let x = quad.left() + ((col - cols.start as f64) / cols.len() as f64) as f32 * quad.width();
                assert!((x - 169.0).abs() < 0.01, "{x} at age {age}, limit {limit}");
                assert!(w.row_offset(y / rect.height()).abs() < 0.01);
            }
        }
        // Beyond the old capture, its last valid crop stays visible,
        // and the old row is still clickable at its original frequency.
        let lo = 0.5 + (300e3 - 64e3) / RATE;
        let mut out = ctx.run_ui(input(), |ui| w.paint(ui, rect, (lo, lo + 0.125), ColorMap::Turbo, levels));
        out.textures_delta.clear();
        assert_eq!(w.row_offset(0.0), 0.0);
        assert_eq!(w.row_offset(2.5 / 16.0), -164e3);
    }
}

#[test]
fn a_pending_retune_keeps_the_crop_of_an_asymmetric_passband() {
    let mut w = Waterfall::default();
    let ctx = egui::Context::default();
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(256.0, 16.0));
    let offset = RATE / 32.0;
    let step = RATE / 16.0;
    for (seq, shift) in [0.0, step].into_iter().enumerate() {
        let center = 7.4e6 + shift;
        w.follow_live(center, RATE);
        w.feed(&band(center, 7.45e6), seq as u64, None);
        // While waiting the live spectrum uses spare bins on the right.
        let lo = 0.1 + (offset + step - shift) / RATE;
        w.set_live_view(offset);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            w.paint(ui, rect, (lo, lo + 0.8), ColorMap::Turbo, WfLevels::Fixed(-100.0, -20.0));
        });
        out.textures_delta.clear();
        assert_eq!(w.shown().0, view_columns(1024, 0.1 + offset / RATE, 0.9 + offset / RATE));
        assert!((w.row_offset((seq as f32 + 0.5) / 16.0) + step).abs() < 0.001);
        assert!((w.row_offset(0.0) + step - shift).abs() < 0.001);
        assert_eq!(w.row_offset(1.0), 0.0);
    }
    w.follow(7.4e6, RATE);
    assert_eq!(w.row_offset(1.5 / 16.0), 0.0);
}

#[test]
fn panning_a_zoomed_live_band_only_uploads_the_new_row() {
    let ctx = egui::Context::default();
    let mut w = Waterfall::default();
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1098.0, 32.0));
    let db = vec![-110.0; 65_536];
    let span = 147_300.0 / 912_000.0;
    for seq in 0..64 {
        let pan = seq as f64 * 0.012;
        let lo = (0.5 - pan).max(0.1);
        let view = (lo, lo + span);
        w.follow_live(7.4e6 - (pan - 0.4).max(0.0) * 912_000.0, 912_000.0);
        w.feed(&db, seq, None);
        let input = egui::RawInput { max_texture_side: Some(8192), ..Default::default() };
        let levels = WfLevels::PerRow { below: 3.0, span: 40.0 };
        let mut out = ctx.run_ui(input, |ui| w.paint(ui, rect, view, ColorMap::Blue, levels));
        let updates = std::mem::take(&mut out.textures_delta.set);
        out.textures_delta.clear();
        if seq > 0 {
            let texture = w.texture.as_ref().unwrap().id();
            let rows = &updates[&texture];
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].image.height(), 1, "repainted history at frame {seq}");
            let need = (f64::from(rect.width()) / span).ceil() as usize;
            assert!(rows[0].image.width() >= need.min(w.width()));
        }
    }
}

#[test]
fn a_parallel_pan_cache_matches_individually_drawn_rows() {
    let mut w = Waterfall::default();
    for seq in 0..20 {
        let center = 7.4e6 + 5e3 * seq as f64;
        w.follow_live(center, RATE);
        w.set_inner((0.11, 0.905));
        w.feed(&band(center, 7.45e6), seq, None);
    }
    w.held = (0..w.ring.width(), 512);
    for levels in [WfLevels::Fixed(-100.0, -20.0), WfLevels::PerRow { below: 3.0, span: 40.0 }] {
        let image = w.pan_pixels(w.held.1, levels, 3);
        for (r, row) in image.chunks_exact(w.held.1).enumerate() {
            w.render_row(r, levels);
            assert_eq!(row, w.scratch);
        }
    }
}

#[test]
fn a_small_texture_needs_only_one_new_row_on_retune_even_after_wrap() {
    let mut w = Waterfall::default();
    let ctx = egui::Context::default();
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.35), egui::vec2(256.0, 16.0));
    let view = (0.4375, 0.5625); // 128 kHz, with a 64 kHz texture margin each side
    let levels = WfLevels::Fixed(-100.0, -20.0);
    // Each jump exceeds the cached margin. Both captures have a carrier
    // at the same position on screen but at different frequencies.
    let centers = [7_200_000.0, 7_400_000.0];
    for seq in 0..34 {
        let center = centers[seq as usize % 2];
        let f = center + 20_500.0;
        w.follow_live(center, RATE);
        let db: Vec<_> = band(center, f).into_iter().flat_map(|v| [v, v]).collect();
        w.feed(&db, seq, None);
        // Exercise the windowed fallback on a device with a small texture limit.
        let input = egui::RawInput { max_texture_side: Some(1024), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| w.paint(ui, rect, view, ColorMap::Turbo, levels));
        let updates = std::mem::take(&mut out.textures_delta.set);
        out.textures_delta.clear();
        if seq > 0 {
            let tex = w.texture.as_ref().unwrap().id();
            assert_eq!(updates[&tex].len(), 1);
            let update = &updates[&tex][0];
            assert_eq!(update.pos, Some([0, w.ring.head()]));
            let egui::ImageData::Color(image) = &update.image;
            assert_eq!(image.height(), 1);
            let peak = (0..image.width()).find(|&x| image[(x, 0)] == w.lut[255]);
            assert_eq!(peak, Some(w.held.1 / 2 + 40), "frame {seq}");
            for age in 0..w.ring.height().min(seq as usize + 1) {
                let old = centers[(seq as usize - age) % 2];
                assert_eq!(w.row_offset((age as f32 + 0.5) / 16.0), old - center);
            }
            let mut quads = 0;
            for s in out.shapes {
                if let egui::Shape::Mesh(m) = s.shape && m.texture_id == tex {
                    quads += 1;
                    assert!(m.calc_bounds().left() <= rect.left() && m.calc_bounds().right() >= rect.right());
                    assert!(m.vertices.iter().all(|v| v.pos.y.fract() == 0.0));
                }
            }
            assert!((1..=2).contains(&quads));
        }
    }
}

#[test]
fn the_rows_keep_their_frequencies_over_many_retunes() {
    let mut w = Waterfall::default();
    let f = 100.0305e6;
    let mut center = 100e6;
    // a drag: 60 steps of a part of a column or of some columns, and a frame at each centre
    for k in 0..60u64 {
        center += [330.0, 2_710.0, -450.0][k as usize % 3];
        w.follow(center, RATE);
        let db = detail(center, 0.4375, f);
        w.feed(&band(center, f), k, Some(DetailRow { db: &db, span: (0.4375, 0.5625), fft: FFT, fresh: true, moved: 0.0 }));
    }
    let rows = w.ring.height().min(16);
    for (age, c) in carriers(&w.ring, (0.0, 1.0), center, rows).iter().enumerate() {
        assert!(c.len() == 1 && (c[0] - f).abs() <= 1.1e3, "band, row {age}: {c:?}");
    }
    // the finer rows are as sharp as they came, and none drifted
    for (age, c) in fine_carriers(&w, center, rows).iter().enumerate() {
        assert!(c.len() == 1 && (c[0] - f).abs() <= 63.0, "detail, row {age}: {c:?}");
    }
}

#[test]
fn a_retune_moves_the_finer_history() {
    let mut w = Waterfall::default();
    let f = 100.01e6;
    let old = detail(100e6, 0.4375, f);
    let d = DetailRow { db: &old, span: (0.4375, 0.5625), fft: FFT, fresh: true, moved: 0.0 };
    w.follow(100e6, RATE);
    for seq in 1..4 {
        w.feed(&band(100e6, f), seq, Some(d));
    }
    // the radio goes up by 20 kHz: the picture is there at once, sharp where it was
    let center = 100.02e6;
    w.follow(center, RATE);
    for c in fine_carriers(&w, center, 3) {
        assert!(c.len() == 1 && (c[0] - f).abs() <= 63.0, "{c:?}");
    }
    // no detail of the new place yet: the old one is not a row of now. The row is from the band
    w.feed(&band(center, f), 4, Some(DetailRow { fresh: false, moved: (100e6 - center) / RATE, ..d }));
    let c = fine_carriers(&w, center, 4);
    assert!(c[0].len() >= 15 && c[0].iter().all(|x| (x - f).abs() <= 1e3), "{:?}", c[0]);
    assert!(c[1..].iter().all(|c| c.len() == 1), "{c:?}");
    // the next detail: its rows are sharp and the ones of before stay
    let new = detail(center, 0.4375, f);
    w.feed(&band(center, f), 5, Some(DetailRow { db: &new, span: (0.4375, 0.5625), fft: FFT, fresh: true, moved: 0.0 }));
    let lens: Vec<usize> = fine_carriers(&w, center, 5).iter().map(Vec::len).collect();
    assert!(lens[0] == 1 && lens[1] >= 15 && lens[2..] == [1, 1, 1], "{lens:?}");
}

#[test]
fn a_pan_keeps_narrow_carriers() {
    let mut w = Waterfall::default();
    let f = 100.01e6;
    w.follow(100e6, RATE);
    // the view goes to and fro: the part of the band that the engine sends moves by odd counts of bins
    for (seq, bins) in (1u64..).zip([0i32, 333, -700, 95, 0, 411]) {
        let lo = 0.4375 + f64::from(bins) / FFT as f64;
        let db = detail(100e6, lo, f);
        w.feed(&band(100e6, f), seq, Some(DetailRow { db: &db, span: (lo, lo + 0.125), fft: FFT, fresh: true, moved: 0.0 }));
    }
    let c = fine_carriers(&w, 100e6, 6);
    assert!(c.iter().all(|c| c.len() == 1 && (c[0] - f).abs() <= 63.0), "{c:?}");
}

#[test]
fn another_rate_starts_a_new_history() {
    let mut w = Waterfall::default();
    w.follow(100e6, RATE);
    w.feed(&band(100e6, 100.1e6), 1, None);
    w.follow(100e6, RATE);
    assert_eq!(carriers(&w.ring, (0.0, 1.0), 100e6, 1)[0].len(), 1);
    w.follow(100e6, RATE * 2.0);
    assert!(carriers(&w.ring, (0.0, 1.0), 100e6, 1)[0].is_empty());
}

#[test]
fn a_pan_does_not_make_the_texture_again() {
    let none = (0..0, 0);
    let held = hold_columns(4096, (0.4, 0.5), 400, 4096, &none);
    assert!(held.0.start <= 1434 && held.0.end >= 2252 && held.1 >= 400, "{held:?}");
    // a small pan stays inside, a long one does not
    assert_eq!(hold_columns(4096, (0.42, 0.52), 400, 4096, &held), held);
    assert_ne!(hold_columns(4096, (0.6, 0.7), 400, 4096, &held), held);
    // a deep zoom into it is too coarse, the whole band is held as it is
    assert_ne!(hold_columns(4096, (0.44, 0.45), 400, 4096, &held), held);
    let all = hold_columns(4096, (0.0, 1.0), 400, 4096, &none);
    assert_eq!(all, (0..4096, 400));
    assert_eq!(hold_columns(4096, (0.05, 1.05), 400, 4096, &all), all);
}

#[test]
fn the_texture_goes_with_the_finer_history() {
    let mut w = Waterfall::default();
    let f = 100.01e6;
    w.follow(100e6, RATE);
    let feed = |w: &mut Waterfall, seq, lo: f64| {
        let db = detail(100e6, lo, f);
        w.feed(&band(100e6, f), seq, Some(DetailRow { db: &db, span: (lo, lo + 0.125), fft: FFT, fresh: true, moved: 0.0 }));
    };
    feed(&mut w, 1, 0.4375);
    // the picture shows the finer history, and its texture holds columns 500..1500
    (w.fine_on, w.full_upload, w.held) = (true, false, (500..1500, 1000));
    let at = |w: &Waterfall| {
        let ring = &w.fine.as_ref().unwrap().ring;
        w.held.0.clone().map(|c| ring.row_by_age(1)[c]).collect::<Vec<f32>>()
    };
    feed(&mut w, 2, 0.4375);
    let before = at(&w);
    // the part moves by 300 bins: the same picture is 300 columns to the left
    feed(&mut w, 3, 0.4375 + 300.0 / FFT as f64);
    assert_eq!((w.held.clone(), w.full_upload), ((200..1200, 1000), false));
    assert_eq!(at(&w), before);
    // a part without some of the columns
    feed(&mut w, 4, 0.4375 + 600.0 / FFT as f64);
    assert!(w.full_upload);
}

#[test]
fn a_drag_does_not_change_the_colours_of_the_rows() {
    // the lowest 12 % of the band are quieter, too little for a filter edge: a row's noise floor is there
    let db: Vec<f32> = (0..1024).map(|i| if i < 123 { -96.0 } else { -90.0 }).collect();
    let per = WfLevels::PerRow { below: 3.0, span: 40.0 };
    let mut w = Waterfall { held: (0..1024, 512), ..Waterfall::default() };
    w.follow(100e6, RATE);
    w.feed(&db, 1, None);
    w.render_row(w.ring.head(), per);
    let before = w.scratch[300];
    // a retune that takes the quiet part out of the row
    w.follow(100.15e6, RATE);
    w.render_row(w.ring.head(), per);
    assert_eq!(w.scratch[300], before);
    // the next row has its own
    w.feed(&vec![-90.0; 1024], 2, None);
    w.render_row(w.ring.head(), per);
    assert_ne!(w.scratch[300], before);
}

#[test]
fn live_zoom_only_rebuilds_history_when_the_view_settles() {
    let ctx = egui::Context::default();
    let mut w = Waterfall::default();
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(384.0, 32.0));
    let mut db = vec![-110.0; 4096];
    db[2049] = -10.0;
    let mut frame = |seq: u64, span: f64, time: f64| {
        w.follow_live(100e6, RATE);
        w.feed(&db, seq, None);
        let view = (0.5 - span / 2.0, 0.5 + span / 2.0);
        let input = egui::RawInput { time: Some(time), max_texture_side: Some(4096), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| w.paint(ui, rect, view, ColorMap::Turbo, WfLevels::Fixed(-100.0, -20.0)));
        let updates = std::mem::take(&mut out.textures_delta.set);
        out.textures_delta.clear();
        let tex = w.texture.as_ref().unwrap();
        assert_eq!(w.held.0, 0..4096);
        assert_eq!(w.shown().0, view_columns(4096, view.0, view.1));
        let changes = &updates[&tex.id()];
        let last = changes.last().unwrap();
        let egui::ImageData::Color(image) = &last.image;
        assert!(image.pixels().contains(&w.lut[255]), "lost the narrow peak on frame {seq}");
        (changes.iter().any(|d| d.image.height() > 1), tex.resolution()[0])
    };
    assert_eq!(frame(0, 0.8, 0.0), (true, 512));
    for seq in 1..=44 {
        // Sweep from 480 to 1,920 required columns, then back again.
        let span = 0.2 + 0.15 * ((seq as i32 % 8) - 4).abs() as f64;
        let (rebuilt, _) = frame(seq, span, seq as f64 / 60.0);
        assert!(!rebuilt, "rebuilt all rows on zoom frame {seq}");
    }
    assert_eq!(frame(45, 0.2, 1.0), (true, 2048));
    assert_eq!(frame(46, 0.2, 1.05), (false, 2048));
}
