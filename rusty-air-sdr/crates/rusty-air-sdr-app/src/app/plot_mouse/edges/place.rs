// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The places on the screen where an edge of the channel can be taken, and where its handle and its note are.

use super::COLOR;
use super::super::super::plot_touch::marker::GRAB_X;
use crate::channel_edges::Side;
use egui::{Color32, Painter, Pos2, Rect, Stroke, StrokeKind, pos2, vec2};

/// The mouse takes an edge this far from it, points.
const NEAR: f32 = 5.0;
/// This far from the line of the channel the mouse has the channel, whatever edge is there.
const LINE: f32 = 5.0;
/// The same for the middle of the filter, which is beside the line in a sideband.
const MIDDLE: f32 = 4.0;
/// A filter that is narrower on the screen has no edges to take: one point would be a large part of its width.
const MIN_W: f32 = 4.0;
/// The inner cut of a sideband that lies on the line is taken beside the line, in a filter that is this wide: else
/// that place is needed to tune.
const WIDE: f32 = 60.0;
/// There are handles when the setting can bring an edge this far from the line. This does not depend on the width of
/// now, so the handles do not go away at the end of a drag.
pub(super) const REACH: f32 = 16.0;
/// The place that a finger can take: this wide and high, and it begins this far inside the edge.
const TOUCH: f32 = 44.0;
const INSIDE: f32 = 12.0;
/// The handle that is drawn in it.
pub(super) const HANDLE: egui::Vec2 = vec2(12.0, 26.0);
/// It is larger while it is held.
pub(super) const HELD: f32 = 1.25;
/// A spectrum that is lower than this has no handles: they would take the room to move the view.
pub(super) const MIN_H: f32 = 60.0;

/// The part of a plot, in points from the channel line away from the middle of the channel, where a finger takes an
/// edge that is at `edge`. The finger's place of the marker ([`GRAB_X`]) stays free.
fn finger_place(edge: f32) -> (f32, f32) {
    if edge < 0.0 {
        // the inner cut of a sideband: between the line and the edge, when a finger fits there
        let end = (edge - INSIDE + TOUCH).min(-GRAB_X);
        if end - (edge - INSIDE) >= TOUCH / 2.0 {
            return (edge - INSIDE, end);
        }
    }
    let from = (edge - INSIDE).max(GRAB_X);
    (from, from + TOUCH)
}

/// The handles of a channel with its line at `line` and its edges at `lo` and `hi`: for each edge the place of the
/// finger, and the middle of the handle.
pub(super) fn finger_places(rect: Rect, line: f32, (lo, hi): (f32, f32)) -> [Option<(Side, Rect, Pos2)>; 2] {
    let y = rect.center().y;
    let (a, b) = (finger_place(line - lo), finger_place(hi - line));
    let mut low = (line - a.1, line - a.0);
    let mut high = (line + b.0, line + b.1);
    if low.1 > high.0 {
        // a narrow sideband: both are on one side of the line, and the inner cut has the room next to it
        if lo > line {
            high = (low.1, high.1.max(low.1 + TOUCH / 2.0));
        } else {
            low = (low.0.min(high.0 - TOUCH / 2.0), high.0);
        }
    }
    let one = |side, (x0, x1): (f32, f32), edge: f32| {
        // Fit the handle inside the part a finger can reach. Clamping the drawing alone can
        // put it on the channel line, where a drag would tune instead of changing the filter.
        let place = Rect::from_min_max(pos2(x0, y - TOUCH / 2.0), pos2(x1, y + TOUCH / 2.0)).intersect(rect);
        if place.width() < TOUCH / 2.0 {
            return None;
        }
        let out = if side == Side::Low { edge - HANDLE.x } else { edge + HANDLE.x };
        let inset = HANDLE.x * HELD / 2.0;
        let x = out.clamp(place.left() + inset, place.right() - inset);
        Some((side, place, pos2(x, y)))
    };
    [one(Side::Low, low, lo), one(Side::High, high, hi)]
}

/// The edge that the mouse at `x` takes from a channel with its line at `line`: the nearest one, and none on the line
/// or in the middle of the filter.
pub(super) fn mouse_edge(x: f32, line: f32, (lo, hi): (f32, f32), can: [bool; 2]) -> Option<Side> {
    let (mid, half) = ((lo + hi) / 2.0, (hi - lo) / 2.0);
    if 2.0 * half < MIN_W || (x - line).abs() <= LINE {
        return None;
    }
    let (side, edge, other) = if x < mid { (Side::Low, lo, hi) } else { (Side::High, hi, lo) };
    if !can[side as usize] {
        return None;
    }
    let inner = (edge - line) * (other - line) >= 0.0 && (edge - line).abs() < (other - line).abs();
    if inner && (edge - line).abs() <= LINE {
        return (2.0 * half >= WIDE && (x - line) * (other - line) > 0.0 && (x - line).abs() <= LINE + NEAR).then_some(side);
    }
    let far = (x - mid).abs();
    (far <= half + NEAR && far >= MIDDLE.max(half - NEAR)).then_some(side)
}

/// The part of a handle at `c` that the mouse takes: a little more than what is drawn.
pub(super) fn mouse_handle(c: Pos2) -> Rect {
    Rect::from_center_size(c, HANDLE).expand(4.0)
}

/// The left end of a note that is `size` large, `gap` beside the edge at `x`, with its upper side at `top`: outside the
/// channel, else on its other side. It is in `rect` and not over `keep` (the held handle); None when there is no such
/// place.
pub(super) fn note_left(rect: Rect, size: egui::Vec2, (side, x, gap): (Side, f32, f32), top: f32, keep: Option<Rect>) -> Option<f32> {
    let keep = keep.map(|k| k.expand(3.0));
    let beside = |x0: f32, x1: f32| if side == Side::Low { [x0 - size.x, x1] } else { [x1, x0 - size.x] };
    let [out, inside] = beside(x - gap, x + gap);
    let [k_out, k_in] = keep.map_or([out, inside], |k| beside(k.left(), k.right()));
    [out, k_out, inside, k_in].into_iter().find(|l| {
        let plate = Rect::from_min_size(pos2(*l, top), size);
        plate.left() >= rect.left() && plate.right() <= rect.right() && !keep.is_some_and(|k| k.intersect(plate).is_positive())
    })
}

/// A handle at `c` for the edge at `x`.
pub(super) fn draw_handle(painter: &Painter, c: Pos2, x: f32, held: bool) {
    painter.hline(egui::Rangef::new(x.min(c.x), x.max(c.x)), c.y, Stroke::new(1.0, COLOR));
    let r = Rect::from_center_size(c, if held { HANDLE * HELD } else { HANDLE });
    let (fill, ink) = if held { (Color32::WHITE, Color32::BLACK) } else { (COLOR, Color32::BLACK) };
    painter.rect(r, HANDLE.x / 2.0, fill, Stroke::new(1.0, if held { Color32::WHITE } else { COLOR }), StrokeKind::Inside);
    for dx in [-2.0, 2.0] {
        painter.vline(c.x + dx, egui::Rangef::new(c.y - 5.0, c.y + 5.0), Stroke::new(1.0, ink));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mouse_takes_the_nearest_edge_and_not_the_middle() {
        let can = [true, true];
        for (x, edges, want) in [
            (100.0, (100.0, 200.0), Some(Side::Low)),
            (95.5, (100.0, 200.0), Some(Side::Low)),
            (104.5, (100.0, 200.0), Some(Side::Low)),
            (94.0, (100.0, 200.0), None),
            (106.0, (100.0, 200.0), None),
            (203.0, (100.0, 200.0), Some(Side::High)),
            // 6 points wide: 5 points to each side of the line stay the channel's
            (100.0, (97.0, 103.0), None),
            (103.0, (97.0, 103.0), None),
            (105.5, (97.0, 103.0), Some(Side::High)),
            (105.0, (97.0, 103.0), None),
            (94.5, (97.0, 103.0), Some(Side::Low)),
            // narrower: only the channel
            (103.0, (99.0, 101.0), None),
        ] {
            assert_eq!(mouse_edge(x, (edges.0 + edges.1) / 2.0, edges, can), want, "{x} {edges:?}");
        }
        assert_eq!(mouse_edge(100.0, 150.0, (100.0, 200.0), [false, true]), None);
    }

    /// The line at 100: a low cut of USB, and its mirror in LSB.
    #[test]
    fn the_line_of_a_sideband_is_free_for_the_mouse() {
        let can = [true, true];
        for (x, edges, want) in [
            // the low cut 1.5 points from the line, the filter 21 points wide
            (100.0, (101.5, 123.0), None),
            (104.0, (101.5, 123.0), None),
            (106.0, (101.5, 123.0), None),
            (96.0, (101.5, 123.0), None),
            (123.0, (101.5, 123.0), Some(Side::High)),
            // the low cut at the line in a wide view: from the side of the filter
            (104.0, (100.0, 180.0), None),
            (107.0, (100.0, 180.0), Some(Side::Low)),
            (93.0, (100.0, 180.0), None),
            (111.0, (100.0, 180.0), None),
            // zoomed in: clear of the line
            (108.0, (108.0, 220.0), Some(Side::Low)),
            (104.5, (108.0, 220.0), None),
        ] {
            assert_eq!(mouse_edge(x, 100.0, edges, can), want, "{x} {edges:?}");
            let mirror = (200.0 - edges.1, 200.0 - edges.0);
            let want = want.map(|s| if s == Side::Low { Side::High } else { Side::Low });
            assert_eq!(mouse_edge(200.0 - x, 100.0, mirror, can), want, "LSB {x} {edges:?}");
        }
    }

    #[test]
    fn the_places_of_a_finger_leave_the_marker_free_and_do_not_overlap() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 165.0));
        for (lo, hi) in [(200.0, 200.5), (199.0, 200.0), (201.0, 201.5), (260.0, 261.0), (139.0, 140.0), (195.0, 205.0), (150.0, 250.0), (80.0, 320.0), (203.0, 230.0), (170.0, 197.0), (260.0, 380.0), (20.0, 140.0), (240.0, 260.0), (140.0, 160.0)] {
            let [(_, a, ca), (_, b, cb)] = finger_places(rect, 200.0, (lo, hi)).map(Option::unwrap);
            let marker = Rect::from_x_y_ranges(200.0 - GRAB_X..=200.0 + GRAB_X, rect.y_range());
            let over = |r: Rect, s: Rect| r.intersect(s).width() > 0.01;
            assert!(!over(a, marker) && !over(b, marker) && !over(a, b), "{lo} {hi}: {a:?} {b:?}");
            assert!(a.width() >= 22.0 && b.width() >= 22.0 && a.height() == TOUCH, "{lo} {hi}: {a:?} {b:?}");
            assert!(a.contains(ca) && b.contains(cb) && ca.x < cb.x, "{lo} {hi}: {ca:?} {cb:?}");
        }
    }
}
