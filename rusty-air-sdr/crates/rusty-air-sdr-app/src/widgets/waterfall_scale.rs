// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The scales on the waterfall, as in the C++ app: the age of the rows at
//! the left ("seconds ago") and the colour bar with its dB range at the
//! right. They are painted over the picture; they take no input.

use super::waterfall::{Waterfall, WfLevels};
use crate::colormap::ColorMap;
use egui::{Align2, Color32, FontId, Painter, Rect, Stroke, pos2, vec2};

/// Least distance between two time labels, in points.
const TICK_GAP: f32 = 44.0;
const STEPS: [f32; 13] = [1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1200.0, 1800.0, 3600.0];

/// The time labels of a waterfall `height` points high whose rows go down
/// by `pt_per_sec` points each second: (distance from the top in points,
/// seconds ago). The newest row (0 s) has no label. `depth_of`: the distance
/// of the row of so many seconds ago (rows are late while the radio tunes).
pub fn time_ticks(height: f32, pt_per_sec: f32, depth_of: impl Fn(f32) -> f32) -> Vec<(f32, f32)> {
    if !(height > 0.0 && pt_per_sec > 0.0 && pt_per_sec.is_finite()) {
        return Vec::new();
    }
    let step = STEPS.iter().copied().find(|s| s * pt_per_sec >= TICK_GAP).unwrap_or(7200.0);
    (1..).map(|i| i as f32 * step).map(|s| (depth_of(s), s)).take_while(|t| t.0 < height - 6.0).take(64).collect()
}

/// "5", "90", "2 min", "2 h" (a slow waterfall holds hours).
pub fn age_text(seconds: f32) -> String {
    if seconds >= 7200.0 && seconds % 3600.0 == 0.0 {
        format!("{:.0} h", seconds / 3600.0)
    } else if seconds >= 120.0 {
        format!("{:.0} min", seconds / 60.0)
    } else {
        format!("{seconds:.0}")
    }
}

/// Paint both scales into the waterfall's `rect`. `rows_per_sec`: spectrum
/// rows the engine makes each second; a row is one physical pixel high.
/// `levels`: the dB range of the colours, or with levels per row the dB
/// over the floor of each row (the bar then reads "dB over floor").
/// `wf`: when its rows came. Below the rows made since the speed changed are
/// older ones of the old speed: the ages stop there, at a marked line.
/// `taken`: a part of the picture (the handle of the marker) that gets no label.
pub fn paint_scales(painter: &Painter, rect: Rect, map: ColorMap, levels: WfLevels, rows_per_sec: f32, wf: &Waterfall, taken: Option<Rect>) {
    if rect.height() < 60.0 || rect.width() < 160.0 {
        return;
    }
    let font = FontId::proportional(11.0);
    let text = Color32::from_gray(215);
    let shade = Color32::from_black_alpha(150);
    let label = |pos, anchor, t: String| {
        let r = painter.text(pos, anchor, &t, font.clone(), Color32::TRANSPARENT);
        if taken.is_some_and(|h| h.intersects(r)) {
            return;
        }
        painter.rect_filled(r.expand2(vec2(2.0, 0.0)), 2.0, shade);
        painter.text(pos, anchor, t, font.clone(), text);
    };

    let earlier = wf.live_fraction();
    if earlier < 1.0 {
        let y = rect.top() + earlier * rect.height();
        painter.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(1.0, text));
        if y + 17.0 < rect.bottom() {
            label(pos2(rect.center().x, y + 2.0), Align2::CENTER_TOP, "Earlier tuning".to_owned());
        }
    }

    // the age of the rows
    let x = rect.left() + 4.0;
    label(pos2(x, rect.top() + 3.0), Align2::LEFT_TOP, "seconds ago".to_owned());
    let ppp = painter.ctx().pixels_per_point().max(0.1);
    let depth = wf.rows_since_speed_change().map_or(rect.height(), |rows| (rows as f32 / ppp).min(rect.height()));
    if depth < rect.height() {
        let y = rect.top() + depth;
        painter.line_segment([pos2(rect.left(), y), pos2(rect.left() + 40.0, y)], Stroke::new(1.0, text));
        label(pos2(x, y + 2.0), Align2::LEFT_TOP, "speed changed".to_owned());
    }
    for (dy, s) in time_ticks(depth, rows_per_sec / ppp, |s| wf.rows_in(s) / ppp) {
        let y = rect.top() + dy;
        painter.line_segment([pos2(rect.left(), y), pos2(rect.left() + 5.0, y)], Stroke::new(1.0, text));
        label(pos2(x + 4.0, y), Align2::LEFT_CENTER, age_text(s));
    }

    // the colour bar: the top of the range at the top
    let h = (rect.height() - 50.0).clamp(30.0, 130.0);
    let bar = Rect::from_min_size(pos2(rect.right() - 16.0, rect.top() + 34.0), vec2(8.0, h));
    painter.rect_filled(bar.expand(1.0), 0.0, Color32::BLACK);
    let steps = h.round().max(1.0) as usize;
    for i in 0..steps {
        let v = 1.0 - i as f32 / (steps - 1).max(1) as f32;
        let y = bar.top() + i as f32 * h / steps as f32;
        painter.rect_filled(Rect::from_min_size(pos2(bar.left(), y), vec2(bar.width(), h / steps as f32 + 0.5)), 0.0, map.color(v));
    }
    let (unit, lo, hi) = scale_labels(levels);
    label(pos2(bar.left() - 3.0, bar.top() - 16.0), Align2::RIGHT_TOP, unit.to_owned());
    label(pos2(bar.left() - 3.0, bar.top()), Align2::RIGHT_TOP, hi);
    label(pos2(bar.left() - 3.0, bar.bottom()), Align2::RIGHT_BOTTOM, lo);
}

/// The unit and the bottom and top labels of the colour bar.
pub fn scale_labels(levels: WfLevels) -> (&'static str, String, String) {
    match levels {
        WfLevels::Fixed(lo, hi) => ("dB", format!("{lo:.0}"), format!("{hi:.0}")),
        WfLevels::PerRow { below, span } => ("dB over floor", format!("{:+.0}", -below), format!("{:+.0}", span - below)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_are_far_enough_apart_and_inside() {
        // 30 rows per second at one pixel per point: 5 s is 150 points
        let t = time_ticks(400.0, 30.0, |s| s * 30.0);
        assert_eq!(t.iter().map(|x| x.1).collect::<Vec<_>>(), [2.0, 4.0, 6.0, 8.0, 10.0, 12.0]);
        assert!(t.windows(2).all(|w| w[1].0 - w[0].0 >= TICK_GAP));
        assert!(t.iter().all(|x| x.0 < 400.0));
        // fewer rows came: the marks are nearer to the top
        assert_eq!(time_ticks(400.0, 30.0, |s| s * 15.0)[0], (30.0, 2.0));
        // a slow waterfall gets wider steps
        assert_eq!(time_ticks(400.0, 2.0, |s| s * 2.0).first().map(|x| x.1), Some(30.0));
        assert!([(0.0, 30.0), (400.0, 0.0), (400.0, f32::NAN)].iter().all(|&(h, v)| time_ticks(h, v, |s| s * v).is_empty()));
        assert_eq!(age_text(5.0), "5");
        assert_eq!(age_text(180.0), "3 min");
        assert_eq!(age_text(7200.0), "2 h");
        // one row in 30 s at one pixel per point: half an hour a step
        assert_eq!(time_ticks(400.0, 1.0 / 30.0, |s| s / 30.0).first().map(|x| x.1), Some(1800.0));
    }

    #[test]
    fn colour_bar_labels() {
        assert_eq!(scale_labels(WfLevels::Fixed(-103.0, -63.0)), ("dB", "-103".to_owned(), "-63".to_owned()));
        assert_eq!(scale_labels(WfLevels::PerRow { below: 3.0, span: 40.0 }), ("dB over floor", "-3".to_owned(), "+37".to_owned()));
    }
}
