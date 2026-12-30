// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the waterfall: the ring, the reduction and the finer history.

use super::*;
use crate::widgets::band_edges::{ROW_SHARE, floor_of};

#[test]
fn reduce_keeps_peaks() {
    let mut s = vec![-100.0f32; 16];
    s[5] = -10.0;
    let r = reduce_max(&s, 4);
    assert_eq!(r, vec![-100.0, -10.0, -100.0, -100.0]);
    assert_eq!(reduce_max(&s, 32), s);
    assert!(reduce_max(&s, 0).is_empty());
    assert_eq!(reduce_max(&[f32::NAN, 1.0], 1), vec![1.0]);
    assert_eq!(
        reduce_max(&(0..10).map(|v| v as f32).collect::<Vec<_>>(), 3),
        vec![2.0, 5.0, 9.0]
    );
}

#[test]
fn ring_order() {
    let mut r = Ring::new(2, 3);
    for v in 1..=4 {
        r.push(&[v as f32, v as f32]);
    }
    assert_eq!(r.row_by_age(0), &[4.0, 4.0]);
    assert_eq!(r.row_by_age(1), &[3.0, 3.0]);
    assert_eq!(r.row_by_age(2), &[2.0, 2.0]);
    // short rows are padded, long rows cut
    r.push(&[9.0]);
    assert_eq!(r.row_by_age(0), &[9.0, f32::NEG_INFINITY]);
    r.push(&[1.0, 2.0, 3.0]);
    assert_eq!(r.row_by_age(0), &[1.0, 2.0]);
}

#[test]
fn resize_keeps_newest() {
    let mut r = Ring::new(1, 4);
    for v in 1..=6 {
        r.push(&[v as f32]);
    }
    r.set_height(2);
    assert_eq!((r.row_by_age(0)[0], r.row_by_age(1)[0]), (6.0, 5.0));
    r.set_height(5);
    assert_eq!(r.height(), 5);
    assert_eq!((r.row_by_age(0)[0], r.row_by_age(1)[0]), (6.0, 5.0));
    assert_eq!(r.row_by_age(2)[0], f32::NEG_INFINITY);
    r.push(&[7.0]);
    assert_eq!(
        (r.row_by_age(0)[0], r.row_by_age(1)[0], r.row_by_age(2)[0]),
        (7.0, 6.0, 5.0)
    );
}

#[test]
fn feed_once_per_seq() {
    let mut w = Waterfall::default();
    let s = vec![-50.0f32; 8192];
    assert!(w.feed(&s, 1, None));
    assert!(!w.feed(&s, 1, None));
    assert_eq!(w.ring.width(), s.len().min(FULL_COLUMNS));
    assert!(w.feed(&s[..512], 2, None));
    assert_eq!(w.ring.width(), 512);
    assert!(!w.feed(&[], 3, None));
}

#[test]
fn columns_of_a_view() {
    assert_eq!(view_columns(1000, 0.0, 1.0), 0..1000);
    assert_eq!(view_columns(1000, 0.25, 0.5), 250..500);
    // part columns are whole columns
    assert_eq!(view_columns(1000, 0.2504, 0.2506), 250..251);
    assert_eq!(view_columns(1000, 0.9999, 1.5), 999..1000);
    assert_eq!(view_columns(1000, f64::NAN, 1.0), 0..1000);
    assert_eq!(view_columns(0, 0.0, 1.0), 0..1);
}

#[test]
fn row_of_the_view() {
    let mut w = Waterfall::default();
    let mut s = vec![-100.0f32; 1000];
    s[300] = -10.0;
    w.feed(&s, 1, None);
    w.held = (250..350, 50);
    w.render_row(w.ring.head(), WfLevels::Fixed(-100.0, 0.0));
    assert_eq!(w.scratch.len(), 50);
    // bin 300 is column 25 of the 50
    let bright = w.scratch.iter().position(|&c| c == w.lut[230]);
    assert_eq!(bright, Some(25));
}

#[test]
fn levels_per_row_follow_each_rows_floor() {
    // the floor of the row on the screen (10th percentile), not the bins'
    let mut row = vec![-100.0f32; 100];
    row[..10].fill(-110.0);
    row[50] = -60.0;
    assert_eq!(floor_of(&row, ROW_SHARE), Some(-100.0));
    assert_eq!(floor_of(&[f32::NEG_INFINITY, f32::NAN], ROW_SHARE), None);
    let per = WfLevels::PerRow { below: 3.0, span: 40.0 };
    assert_eq!(per.for_row(&row), (-103.0, -63.0));
    assert_eq!(WfLevels::Fixed(-1.0, 2.0).for_row(&row), (-1.0, 2.0));
    // two rows 20 dB apart (a gain change) get the same colours
    let mut w = Waterfall::default();
    w.feed(&row, 1, None);
    w.held = (0..100, 100);
    w.render_row(w.ring.head(), per);
    let before = w.scratch.clone();
    let up: Vec<f32> = row.iter().map(|v| v + 20.0).collect();
    w.feed(&up, 2, None);
    w.render_row(w.ring.head(), per);
    assert_eq!(w.scratch, before);
    // the noise is a dark grain, the signal bright
    assert_eq!(before[20], w.lut[(3.0f32 / 40.0 * 255.0 + 0.5) as usize]);
    assert_eq!(before[50], w.lut[255]);
    // a row without data: any range (it is all black)
    assert_eq!(per.for_row(&[f32::NEG_INFINITY; 4]), (0.0, 1.0));
    assert!(!per.differs(&WfLevels::PerRow { below: 3.1, span: 40.0 }));
    assert!(per.differs(&WfLevels::Fixed(-103.0, -63.0)));
}

#[test]
fn a_burst_outside_the_zoom_is_visible_in_history_after_panning() {
    let mut w = Waterfall::default();
    let mut band = vec![-100.0; 65_536];
    let bin = band.len() * 7 / 8;
    band[bin] = -20.0;
    let db = vec![-106.0; 4096];
    let left = DetailRow { db: &db, span: (0.125, 0.140625), fft: 262_144, fresh: true, moved: 0.0 };
    w.feed(&band, 1, Some(left));
    band[bin] = -100.0;
    w.feed(&band, 2, Some(left));
    assert_eq!(w.ring.width(), FULL_COLUMNS);
    assert_eq!(w.ring.row_by_age(1)[FULL_COLUMNS * 7 / 8], -20.0);
    // A later detail centred on the burst sees it only in the older row.
    let right = DetailRow { span: (0.875 - 1.0 / 128.0, 0.875 + 1.0 / 128.0), ..left };
    w.feed(&band, 3, Some(right));
    let ring = &w.fine.as_ref().unwrap().ring;
    assert!(ring.row_by_age(2)[2048] > -30.0);
    assert!(ring.row_by_age(1)[2048] < -95.0);
    assert!(ring.row_by_age(0)[2048] < -95.0);
}

#[test]
fn a_detail_makes_a_finer_history() {
    let mut w = Waterfall::default();
    let band = vec![-90.0f32; 1024];
    w.feed(&band, 1, None);
    assert!(w.fine.is_none());
    // 2048 bins of the part 0.5..0.625 (an FFT of 16384), a carrier in bin 1000
    let mut db = vec![-102.0f32; 2048];
    db[1000] = -10.0;
    let d = DetailRow { db: &db, span: (0.5, 0.625), fft: 16384, fresh: true, moved: 0.0 };
    w.feed(&band, 2, Some(d));
    let f = w.fine.as_ref().unwrap();
    assert_eq!((f.ring.width(), f.ring.head()), (2048, w.ring.head()));
    assert_eq!(f.ring.row_by_age(0)[1000], -10.0);
    // the row before is from the band, 12 dB down (the bins are 16 times narrower)
    assert!((f.ring.row_by_age(1)[1000] + 102.04).abs() < 0.01);
    // the same detail again: the history stays, a row is added
    w.feed(&band, 3, Some(d));
    assert_eq!(w.fine.as_ref().unwrap().ring.row_by_age(1)[1000], -10.0);
    // the end of the detail drops it (a retune: retune_tests.rs)
    w.feed(&band, 4, Some(d));
    w.feed(&band, 5, None);
    assert!(w.fine.is_none() && !w.fine_shown());
    w.feed(&band, 6, Some(DetailRow { db: &[], ..d }));
    assert!(w.fine.is_none());
}

#[test]
fn shift_moves_the_rows() {
    let mut r = Ring::new(4, 2);
    r.push(&[1.0, 2.0, 3.0, 4.0]);
    r.shift(1);
    assert_eq!(r.row_by_age(0), &[f32::NEG_INFINITY, 1.0, 2.0, 3.0]);
    r.shift(-2);
    assert_eq!(r.row_by_age(0), &[2.0, 3.0, f32::NEG_INFINITY, f32::NEG_INFINITY]);
    r.shift(9);
    assert!(r.row_by_age(0).iter().all(|v| *v == f32::NEG_INFINITY));
}

#[test]
fn smoothed_rows_average_the_frames_before() {
    let mut w = Waterfall::default();
    for seq in 0..200u64 {
        let v = if seq % 2 == 0 { -90.0 } else { -80.0 };
        assert!(w.feed_smoothed(&[v; 64], seq, None, 1.0, 30.0));
    }
    // the same frame again adds nothing
    assert!(!w.feed_smoothed(&[-80.0; 64], 199, None, 1.0, 30.0));
    let row = w.ring.row_by_age(0);
    assert!(row.iter().all(|v| (v + 82.6).abs() < 0.5), "{}", row[0]);
    // off: the rows as they come
    w.feed_smoothed(&[-70.0; 64], 200, None, 0.0, 30.0);
    assert_eq!(w.ring.row_by_age(0)[0], -70.0);
}

#[test]
fn levels_per_row_keep_a_wide_weak_band() {
    // a band 1.5 dB over the noise over 80 % of the row (a wide weak
    // signal, the case that a high percentile blacks out)
    let row: Vec<f32> = (0..1000).map(|i| -100.0 + 0.3 * ((i * 7919 % 13) as f32 / 12.0 - 0.5) + if (100..900).contains(&i) { 1.5 } else { 0.0 }).collect();
    let (lo, hi) = WfLevels::PerRow { below: 3.0, span: 40.0 }.for_row(&row);
    let idx = |v: f32| crate::colormap::level(v, lo, hi) * 255.0;
    assert!(idx(row[500]) - idx(row[50]) >= 8.0, "{} vs {}", idx(row[500]), idx(row[50]));
    assert!(idx(row[50]) > 0.0, "the noise is a dark grain, not black");
}

#[test]
fn a_speed_change_marks_where_the_old_rows_start() {
    let mut w = Waterfall::default();
    // a speed set before any row: nothing old to mark
    w.set_row_rate(2, RowCombine::Peak);
    assert_eq!(w.rows_since_speed_change(), None);
    w.set_row_rate(1, RowCombine::Peak);
    for seq in 0..5 {
        w.feed(&[-90.0; 8], seq, None);
    }
    assert_eq!(w.rows_since_speed_change(), None);
    // the same speed every frame: no change
    w.set_row_rate(1, RowCombine::Mean);
    assert_eq!(w.rows_since_speed_change(), None);
    w.set_row_rate(3, RowCombine::Peak);
    assert_eq!(w.rows_since_speed_change(), Some(0));
    for seq in 5..7 {
        w.feed(&[-90.0; 8], seq, None);
    }
    assert_eq!(w.rows_since_speed_change(), Some(2));
    // once the old rows have scrolled away the mark goes
    for seq in 7..(7 + w.ring.height() as u64) {
        w.feed(&[-90.0; 8], seq, None);
    }
    assert_eq!(w.rows_since_speed_change(), None);
    w.set_row_rate(1, RowCombine::Peak);
    w.clear();
    assert_eq!(w.rows_since_speed_change(), None);
}

#[test]
fn levels_per_row_leave_out_the_filter_edges() {
    // 8 % on each side 45 dB under the noise (more than a tenth of the row in all)
    let edged = |up: f32| -> Vec<f32> { (0..1000).map(|i| if (80..920).contains(&i) { up - 100.0 } else { up - 145.0 }).collect() };
    let per = WfLevels::PerRow { below: 3.0, span: 40.0 };
    let noise = |w: &Waterfall| w.lut[(3.0f32 / 40.0 * 255.0 + 0.5) as usize];
    let mut w = Waterfall::default();
    w.set_inner((0.08, 0.92));
    w.held = (0..1000, 500);
    w.feed(&edged(0.0), 1, None);
    w.render_row(w.ring.head(), per);
    // the noise is the dark grain that it is without edges, and the edges are drawn (black)
    assert_eq!((w.scratch[250], w.scratch[45]), (noise(&w), noise(&w)));
    assert_eq!(w.scratch[10], w.lut[0]);
    // a view of one edge and some of the band, and one of an edge only: its own floor
    w.held = (0..160, 160);
    w.render_row(w.ring.head(), per);
    assert_eq!(w.scratch[100], noise(&w));
    w.held = (0..70, 70);
    w.render_row(w.ring.head(), per);
    assert_eq!(w.scratch[10], noise(&w));
    // a retune moves the old rows with their edges, also when the height changes
    w.follow(0.0, 1000.0);
    w.follow(-300.0, 1000.0);
    w.ring.set_height(40);
    assert_eq!(w.ring.inner(w.ring.head()), (0.38, 1.22));
    w.held = (0..1000, 1000);
    w.render_row(w.ring.head(), per);
    assert_eq!((w.scratch[600], w.scratch[320]), (noise(&w), w.lut[0]));
    // the finer history of a zoomed view knows where its part is in the band
    let mut w = Waterfall::default();
    w.set_inner((0.08, 0.92));
    let db: Vec<f32> = (0..2000).map(|i| if i < 320 { -157.0 } else { -112.0 }).collect();
    w.feed(&edged(0.0), 1, Some(DetailRow { db: &db, span: (0.0, 0.5), fft: 4000, fresh: true, moved: 0.0 }));
    w.fine_on = true;
    w.held = (0..1000, 1000);
    w.render_row(w.active().head(), per);
    assert_eq!((w.scratch[500], w.scratch[100]), (noise(&w), w.lut[0]));
}
