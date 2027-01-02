// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The edges of the channel marker under the mouse and under a finger: a drag makes the filter of the receiver wider
//! or narrower while one listens. Which setting an edge moves is in `channel_edges`; the value goes the way of the
//! slider in the Settings tab (`set_param`). The channel and the view stay where they are.
//!
//! The mouse takes an edge itself, on both plots, but never on the line of the channel. A finger takes the handle beside
//! it, on the spectrum only (the phone layout); the mouse takes a handle too. A click or a tap there still tunes: only a drag moves the edge.

use super::super::RustyAirSdrApp;
use super::super::central::{Axis, hz_text};
use super::super::plot_touch::marker::Grab;
use crate::channel_edges::{Side, reach, setting, value_at};
use crate::channel_width::is_live;
use crate::widgets::param_edit::{ANSWER_TIME, same};
use crate::widgets::spectrum::Band;
use egui::{Align2, Color32, CursorIcon, FontId, Id, Key, Modifiers, Painter, PointerButton, Pos2, Rect, Response, Stroke, StrokeKind, Ui, vec2};
use rusty_air_sdr_core::{ModeId, Param};
use std::borrow::Cow;
use std::time::{Duration, Instant};

mod place;
use place::{HANDLE, HELD, MIN_H, REACH, draw_handle, finger_places, mouse_edge, mouse_handle, note_left};

const COLOR: Color32 = Color32::from_rgb(120, 170, 255);

/// An edge that a pointer has.
struct Held {
    side: Side,
    mode: ModeId,
    plot: Id,
    finger: bool,
    /// Where the pointer came down (x), and how far from the edge: that distance stays.
    from: f32,
    grip: f32,
    /// The setting before; Escape brings it back.
    before: (String, String),
    moved: bool,
    /// Let go before the button came up: the rest of the drag does nothing.
    dropped: bool,
}

/// A value on its way to the receiver: the marker shows it already.
struct OnTheWay {
    mode: ModeId,
    key: String,
    value: String,
    until: Instant,
}

#[derive(Default)]
pub(in crate::app) struct Edges {
    held: Option<Held>,
    /// The edge that the mouse is on, and the plot.
    hover: Option<(Id, Side)>,
    sent: Vec<OnTheWay>,
    /// The spectrum: the handles are there.
    spectrum: Option<Id>,
    /// Where the note with the width was drawn last.
    #[cfg(test)]
    pub(in crate::app) note: std::cell::Cell<Option<Rect>>,
}

impl Edges {
    /// A setting went to the engine.
    pub(in crate::app) fn sent(&mut self, mode: ModeId, key: &str, value: &str) {
        if is_live(mode, key) || (matches!(mode.0, "usb" | "lsb") && key == "detector") {
            // A voice preset changes both cuts in the same frame. Keep both
            // until the receiver acknowledges them, superseding old edits.
            self.sent.retain(|w| w.mode == mode && w.key != key);
            self.sent.push(OnTheWay { mode, key: key.into(), value: value.into(), until: Instant::now() + Duration::from_secs_f64(ANSWER_TIME) });
        }
    }

    pub(in crate::app) fn forget_width(&mut self) {
        self.sent.clear();
    }

    /// The engine can answer while the phone shows Results and no plot is drawn.
    pub(in crate::app) fn follow(&mut self, mode: ModeId, params: &[Param]) {
        self.sent.retain(|w| {
            w.mode == mode && Instant::now() < w.until && !params.iter().any(|p| p.key == w.key && same(&p.value, &w.value))
        });
    }

    /// Look up a single detector without copying other pending filter settings.
    pub(in crate::app) fn detector<'a>(&'a self, mode: ModeId, params: &'a [Param]) -> Option<&'a str> {
        let current = params.iter().find(|p| p.key == "detector")?;
        let pending = self.sent.iter().find(|w| w.mode == mode && w.key == "detector" && Instant::now() < w.until);
        Some(pending.map_or(current.value.as_str(), |w| w.value.as_str()))
    }

    /// The setting of the edge that is dragged now.
    pub(in crate::app) fn dragged(&self) -> Option<&str> {
        self.held.as_ref().filter(|h| h.moved && !h.dropped).map(|h| h.before.0.as_str())
    }

    #[cfg(test)]
    pub(in crate::app) fn held(&self) -> Option<Side> {
        self.held.as_ref().filter(|h| !h.dropped).map(|h| h.side)
    }

    #[cfg(test)]
    pub(in crate::app) fn hovered(&self) -> Option<Side> {
        self.hover.map(|h| h.1)
    }
}

impl RustyAirSdrApp {
    /// The settings of the receiver, with a filter width that is on its way to it.
    pub(in crate::app) fn channel_params(&self) -> Cow<'_, [Param]> {
        if self.snap.mode != Some(self.s.mode) {
            return Cow::Borrowed(&[]);
        }
        let mut all = Cow::Borrowed(self.snap.params.as_slice());
        // A shortwave decoder can shift the audio by its pitch. Only the drawn
        // and draggable edges use that offset. Keep the user's setting intact.
        if let Some(hz) = self.snap.listening_offset
            && let Some(i) = all.iter().position(|p| p.key == "channel")
        {
            all.to_mut()[i].value = hz.to_string();
        }
        for w in self.extras.edges.sent.iter().filter(|w| w.mode == self.s.mode && Instant::now() < w.until) {
            if let Some(i) = all.iter().position(|p| p.key == w.key) {
                all.to_mut()[i].value.clone_from(&w.value);
            }
        }
        all
    }

    /// The channel line and the edges on the screen.
    fn edges_x(&self, band: Band, axis: Axis) -> (f32, (f32, f32)) {
        let line = band.center + self.s.offset;
        let (lo, hi) = self.channel_band();
        (axis.x(line), (axis.x(line + lo), axis.x(line + hi)))
    }

    fn edges_can(&self) -> [bool; 2] {
        let params = self.channel_params();
        [Side::Low, Side::High].map(|s| !self.identify_tool && setting(self.s.mode, &params, s).is_some())
    }

    /// The handles on the spectrum in `rect`: the place of the finger, and the middle of what is drawn.
    pub(in crate::app) fn edge_handles(&self, rect: Rect, band: Band, axis: Axis) -> Vec<(Side, Rect, Pos2)> {
        let (line, edges) = self.edges_x(band, axis);
        let far = reach(self.s.mode, &self.channel_params()).unwrap_or(0.0);
        if rect.height() < MIN_H || far < f64::from(REACH) * axis.hz_per_px() {
            return Vec::new();
        }
        let can = self.edges_can();
        let seen = |s: Side| (axis.x0..=axis.x1).contains(&if s == Side::Low { edges.0 } else { edges.1 });
        let plot = rect.intersect(Rect::from_x_y_ranges(axis.x0..=axis.x1, rect.y_range()));
        finger_places(plot, line, edges).into_iter().flatten().filter(|(s, ..)| can[*s as usize] && seen(*s)).collect()
    }

    /// The edge that the mouse takes at `p` on the plot `plot`. The cursor and the mark follow it too.
    fn mouse_takes(&self, p: Pos2, plot: &Response, band: Band, axis: Axis) -> Option<Side> {
        let (line, edges) = self.edges_x(band, axis);
        let side = mouse_edge(p.x, line, edges, self.edges_can());
        if side.is_some() || self.extras.edges.spectrum != Some(plot.id) {
            return side;
        }
        self.edge_handles(plot.rect, band, axis).into_iter().find(|(_, _, c)| mouse_handle(*c).contains(p)).map(|h| h.0)
    }

    fn take_edge(&mut self, side: Side, plot: Id, x: f32, finger: bool, band: Band, axis: Axis) {
        let (_, (lo, hi)) = self.edges_x(band, axis);
        let before = setting(self.s.mode, &self.channel_params(), side).map(|p| (p.key.clone(), p.value.clone()));
        let Some(before) = before else { return };
        let grip = x - if side == Side::Low { lo } else { hi };
        self.extras.edges.held = Some(Held { side, mode: self.s.mode, plot, finger, from: x, grip, before, moved: false, dropped: false });
    }

    /// The pointer that has an edge. True when it is a drag: nothing else must take it.
    fn drag_edge(&mut self, ui: &Ui, resp: &Response, band: Band, axis: Axis) -> bool {
        let Some(mut h) = self.extras.edges.held.take() else { return false };
        if h.plot != resp.id {
            self.extras.edges.held = Some(h);
            return true;
        }
        // egui can skip the dragged state when motion shares a frame with
        // the press or release. We already own this edge, so use the same
        // click threshold and count that motion, including the final point.
        let (down, released, past_click, gone) = ui.input(|i| {
            (i.pointer.primary_down(), i.pointer.primary_released(), !i.pointer.could_any_button_be_click(), !i.focused || !i.pointer.has_pointer())
        });
        let stopped = resp.drag_stopped_by(PointerButton::Primary) || (released && past_click);
        if !down && !stopped {
            return false; // a click, or a release that was not seen
        }
        if !h.dropped {
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                h.dropped = true;
                if h.moved && h.mode == self.s.mode {
                    self.set_param(h.before.0.clone(), h.before.1.clone());
                }
            } else if (gone && !stopped) || h.mode != self.s.mode || self.identify_tool {
                h.dropped = true;
            }
        }
        let drag = stopped || resp.dragged_by(PointerButton::Primary) || (down && past_click);
        if drag
            && !h.dropped
            && let Some(p) = resp.interact_pointer_pos().or_else(|| ui.input(|i| i.pointer.interact_pos()))
            && (h.moved || (p.x - h.from).abs() >= 0.5)
        {
            h.moved = true;
            let (line, _) = self.edges_x(band, axis);
            let at = f64::from(p.x - h.grip - line) * axis.hz_per_px();
            let params = self.channel_params();
            let now = setting(h.mode, &params, h.side).map(|p| p.value.clone());
            let want = value_at(h.mode, &params, h.side, at);
            if let (Some(now), Some((key, value))) = (now, want)
                && !same(&now, &value)
            {
                self.set_param(key, value);
            }
        }
        if h.dropped {
            self.extras.edges.hover = None;
        }
        if !stopped {
            if drag && !h.dropped && !h.finger {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            self.extras.edges.held = Some(h);
        }
        drag
    }

    /// The mouse on the edges. True when it drags one.
    pub(super) fn edge_mouse(&mut self, ui: &Ui, resp: &Response, band: Band, axis: Axis) -> bool {
        let (pressed, fingers) = ui.input(|i| (i.pointer.primary_pressed(), i.any_touches() || self.touched_lately(i.time)));
        if fingers {
            self.extras.edges.hover = None;
            return false;
        }
        if pressed && resp.is_pointer_button_down_on() {
            self.extras.edges.held = None; // the end of the last one was not seen
            if let Some(p) = ui.input(|i| i.pointer.press_origin())
                && let Some(side) = self.mouse_takes(p, resp, band, axis)
            {
                self.take_edge(side, resp.id, p.x, false, band, axis);
                if self.drag_edge(ui, resp, band, axis) {
                    return true;
                }
            }
        } else if self.extras.edges.held.is_some() {
            return self.drag_edge(ui, resp, band, axis);
        }
        let held = self.extras.edges.held.is_some();
        // a button that is down without an edge does something else
        let free = held || (resp.hovered() && !ui.input(|i| i.pointer.any_down()));
        let at = if free { resp.hover_pos().or(resp.interact_pointer_pos()) } else { None };
        let hover = at.and_then(|p| self.mouse_takes(p, resp, band, axis));
        if hover.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if hover.is_some() || self.extras.edges.hover.is_some_and(|h| h.0 == resp.id) {
            let new = hover.map(|s| (resp.id, s));
            if new != self.extras.edges.hover {
                self.extras.edges.hover = new;
                ui.ctx().request_repaint(); // the other plot shows it too
            }
        }
        false
    }

    /// A finger on a handle. True when it drags the edge.
    pub(in crate::app) fn edge_touch(&mut self, ui: &Ui, resp: &Response, band: Band, axis: Axis) -> bool {
        let (touching, more, from) = ui.input(|i| (i.any_touches(), i.multi_touch().is_some(), i.pointer.press_origin()));
        if self.extras.edges.held.as_ref().is_some_and(|h| h.finger) {
            if more || resp.long_touched() || (!touching && !ui.input(|i| i.pointer.primary_released()) && self.extras.edges.held.as_ref().is_some_and(|h| h.plot == resp.id)) {
                // a pinch, or the menu of a long press: the width stays as it is now
                self.extras.edges.held = None;
                return false;
            }
            let drag = self.drag_edge(ui, resp, band, axis);
            if !touching {
                self.mobile.grab = Grab::None;
            }
            return drag;
        }
        if touching
            && !more
            && self.mobile.grab == Grab::None
            && self.extras.edges.spectrum == Some(resp.id)
            && resp.is_pointer_button_down_on()
            && let Some(p) = from
        {
            let all = self.edge_handles(resp.rect, band, axis);
            if let Some((side, ..)) = all.into_iter().find(|(_, place, _)| place.contains(p)) {
                self.take_edge(side, resp.id, p.x, true, band, axis);
                self.mobile.grab = Grab::Edge;
                return self.drag_edge(ui, resp, band, axis);
            }
        }
        false
    }

    /// The edge under the pointer, the handles for a finger, and the width while an edge is held.
    pub(in crate::app) fn edge_marks(&mut self, ui: &Ui, (plot, rect): (Id, Rect), band: Band, axis: Axis, spectrum: bool) {
        let painter = ui.painter_at(rect);
        if spectrum {
            self.extras.edges.spectrum = Some(plot);
        }
        let any = self.extras.edges.held.as_ref();
        let held = any.filter(|h| !h.dropped && h.mode == self.s.mode);
        // after an edge was let go with the button still down, no edge is marked until it is up
        let hover = if any.is_some() && held.is_none() { None } else { self.extras.edges.hover };
        let hot = held.filter(|h| h.moved || h.finger).map(|h| h.side).or(hover.map(|h| h.1));
        let (_, (lo, hi)) = self.edges_x(band, axis);
        let x_of = |s: Side| if s == Side::Low { lo } else { hi };
        if let Some(side) = hot {
            painter.vline(x_of(side), rect.y_range(), Stroke::new(2.0, COLOR));
        }
        let mut keep = None;
        if spectrum {
            for (side, _, c) in self.edge_handles(rect, band, axis) {
                let on = held.is_some_and(|h| h.side == side);
                draw_handle(&painter, c, x_of(side), on);
                if on {
                    keep = Some(Rect::from_center_size(c, HANDLE * HELD));
                }
            }
        }
        if let Some(h) = held.filter(|h| h.plot == plot && (h.moved || h.finger)) {
            let at = ui.input(|i| i.pointer.interact_pos()).unwrap_or(rect.center());
            self.width_note(&painter, rect, h, x_of(h.side), at, keep);
        }
    }

    /// The width by the held edge: outside the channel, below the mouse; over a handle at the top of the plot, and not
    /// on it. In a small plot it is shorter.
    fn width_note(&self, painter: &Painter, rect: Rect, h: &Held, x: f32, at: Pos2, keep: Option<Rect>) {
        let (lo, hi) = self.channel_band();
        let value = setting(h.mode, &self.channel_params(), h.side).map_or_else(String::new, |p| format!("{} Hz", p.value));
        let width = format!("Width {}", hz_text(hi - lo));
        let big = if h.finger { 16.0 } else { 14.0 };
        let texts = match h.before.0.as_str() {
            "low_cut_hz" => vec![(format!("Low cut {value}\n{width}"), big), (format!("Low cut {value}"), 13.0), (value, 13.0)],
            "high_cut_hz" => vec![(format!("High cut {value}\n{width}"), big), (format!("High cut {value}"), 13.0), (value, 13.0)],
            _ => vec![(width, big), (hz_text(hi - lo), 13.0)],
        };
        let ink = Color32::WHITE;
        let gap = if keep.is_some() { 30.0 } else { 12.0 };
        let last = texts.len() - 1;
        for (i, (text, font)) in texts.into_iter().enumerate() {
            let galley = painter.layout_no_wrap(text, FontId::proportional(font), ink);
            let size = galley.size() + vec2(12.0, 8.0);
            // at the top it hides the name of the mode, and little of the signal
            let top = if keep.is_some() { rect.top() + 2.0 } else { at.y + 14.0 };
            let top = top.clamp(rect.top(), (rect.bottom() - size.y).max(rect.top()));
            let left = match note_left(rect, size, (h.side, x, gap), top, keep) {
                Some(l) => l,
                None if i < last => continue,
                None => (x + gap).clamp(rect.left(), (rect.right() - size.x).max(rect.left())),
            };
            let plate = Align2::LEFT_TOP.anchor_size(egui::pos2(left, top), size);
            #[cfg(test)]
            self.extras.edges.note.set(Some(plate));
            painter.rect(plate, 4.0, Color32::from_black_alpha(215), Stroke::new(1.0, COLOR), StrokeKind::Inside);
            painter.galley(plate.min + vec2(6.0, 4.0), galley, ink);
            break;
        }
    }
}

#[test]
fn borrowed_detector_observes_only_matching_unexpired_edits() {
    let usb = ModeId("usb");
    let mut edges = Edges::default();
    let params = [Param::new("detector", "Detector", "SSB", rusty_air_sdr_core::ParamKind::Bool)];
    assert_eq!(edges.detector(usb, &params), Some("SSB"));
    edges.sent(usb, "detector", "CW");
    assert_eq!(edges.detector(usb, &params), Some("CW"));
    assert_eq!(edges.detector(ModeId("lsb"), &params), Some("SSB"));
    assert_eq!(edges.detector(usb, &[]), None);
    edges.sent[0].until = Instant::now();
    assert_eq!(edges.detector(usb, &params), Some("SSB"));
}
