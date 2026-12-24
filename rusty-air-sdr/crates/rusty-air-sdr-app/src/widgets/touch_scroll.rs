// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! A finger that scrolls a page must not change the value that it happens to start on.
//!
//! egui gives a drag to the value button or slider under the finger, whatever its direction: a scroll through the
//! recorder changed "1.5 s hang" to 27.7 s, unseen. Here the page under the control gets the finger first. Only when
//! the finger moves sideways does the control get it; a tap works as before. Without a page to scroll (it fits on the
//! screen) a finger that moves up or down does nothing. A mouse does not come here.

use egui::{Context, Event, Id, Plugin, Pos2, RawInput, TouchPhase, Ui};
use std::collections::BTreeSet;

/// The heights of a control in a row of a page: lower is a line that is moved, higher is a picture or a map.
const CONTROL_H: std::ops::RangeInclusive<f32> = 12.0..=72.0;

/// A narrower one is the corner of a window that is resized.
const CONTROL_W: f32 = 30.0;

/// A finger that moves less than this is a tap (points; egui has the same for a click).
const TAP: f32 = 6.0;

/// Controls that keep the finger in every direction (push-to-talk, a tab that is moved).
#[derive(Clone, Default)]
struct Keep(BTreeSet<u64>);

/// The control `id` keeps the finger that touches it: it is held or moved, not scrolled over.
pub fn keep_finger(ui: &Ui, id: Id) {
    ui.data_mut(|d| d.get_temp_mut_or_default::<Keep>(Id::NULL).0.insert(id.value()));
}

/// A finger that is down on a control in a page.
#[derive(Clone, Copy)]
struct Held {
    control: Id,
    /// The control takes drags only (a slider): egui has no tap for it.
    no_click: bool,
    start: Pos2,
}

#[derive(Default)]
pub struct TouchScroll {
    held: Option<Held>,
}

impl TouchScroll {
    /// The control under `pos` and what gets the finger before it: the scrolled page that it is in, or nothing.
    fn find(ctx: &Context, pos: Pos2) -> Option<(Held, Id)> {
        let layer = ctx.layer_id_at(pos)?;
        let window = layer.id.with("move");
        let keep = ctx.data(|d| d.get_temp::<Keep>(Id::NULL)).unwrap_or_default();
        let reach = ctx.global_style().interaction.interact_radius;
        ctx.viewport(|v| {
            let under = v.prev_pass.widgets.get_layer(layer).filter(|w| w.enabled && (w.sense.senses_click() || w.sense.senses_drag()));
            // the nearest control, as egui does it: a finger just beside it takes it too
            let mut near: Option<(f32, &egui::WidgetRect, Option<Id>)> = None;
            let mut pages = Vec::new();
            for w in under {
                if w.rect.height() > *CONTROL_H.end() {
                    if !w.sense.senses_click() && w.id != window && w.interact_rect.contains(pos) {
                        pages.push(w.id);
                    }
                    continue;
                }
                let far = w.interact_rect.distance_to_pos(pos);
                if far <= reach && near.is_none_or(|(d, ..)| far <= d) {
                    near = Some((far, w, pages.last().copied()));
                }
            }
            let (_, control, page) = near?;
            let size = control.rect.size();
            if control.id == window || !control.sense.senses_drag() || size.y < *CONTROL_H.start() || size.y > 1.5 * size.x || size.x < CONTROL_W || keep.0.contains(&control.id.value()) {
                return None;
            }
            Some((Held { control: control.id, no_click: !control.sense.senses_click(), start: pos }, page.unwrap_or(Id::unique("touch-scroll-nothing"))))
        })
    }
}

impl Plugin for TouchScroll {
    fn debug_name(&self) -> &'static str {
        "touch scroll"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        let down = input.events.iter().find_map(|e| match e {
            Event::Touch { phase: TouchPhase::Start, pos, .. } => Some(*pos),
            _ => None,
        });
        // a second finger changes nothing
        if let Some(pos) = down.filter(|_| !ctx.input(|i| i.any_touches())) {
            self.held = None;
            if let Some((held, page)) = Self::find(ctx, pos) {
                self.held = Some(held);
                ctx.set_dragged_id(page);
            }
        }
    }

    fn on_begin_pass(&mut self, ui: &mut Ui) {
        let Some(held) = self.held else { return };
        let (down, pos) = ui.input(|i| (i.pointer.any_down(), i.pointer.interact_pos()));
        let moved = pos.map_or(egui::Vec2::ZERO, |p| p - held.start);
        let moving = moved.length() > TAP;
        if down && ui.dragged_id().is_none() {
            // a long press: egui made it a right-click and gives the finger to nothing
            self.held = None;
            return;
        }
        if !down {
            self.held = None;
            if held.no_click && !moving {
                // the tap of a slider: it takes the place of the finger when its drag ends
                ui.set_dragged_id(held.control);
                ui.stop_dragging();
            }
        } else if moving {
            self.held = None;
            if moved.x.abs() > moved.y.abs() {
                ui.set_dragged_id(held.control);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Modifiers, PointerButton, TouchDeviceId, TouchId, Vec2, vec2};
    use egui_kittest::{Harness, kittest::Queryable};

    #[derive(Default)]
    struct Page {
        value: f64,
        slider: f64,
        offset: f32,
        talk: bool,
    }

    fn page() -> Harness<'static, Page> {
        let mut h = page_of(900.0);
        // egui scrolls with a finger from the second touch on: the first one tells it that there is a touch screen
        drag(&mut h, egui::pos2(150.0, 100.0), Vec2::ZERO);
        h
    }

    /// The page with `below` points under its controls.
    fn page_of(below: f32) -> Harness<'static, Page> {
        let mut h = Harness::builder().with_size(vec2(300.0, 400.0)).with_max_steps(40).with_accessibility_check(false).build_ui_state(
            move |ui, p: &mut Page| {
                let out = egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    ui.spacing_mut().interact_size.y = 46.0;
                    ui.add_space(200.0);
                    ui.add(egui::DragValue::new(&mut p.value).prefix("hang "));
                    ui.add(egui::Slider::new(&mut p.slider, 0.0..=100.0).show_value(false));
                    let r = ui.add(egui::Button::new("talk").sense(egui::Sense::click_and_drag()));
                    keep_finger(ui, r.id);
                    p.talk = r.is_pointer_button_down_on();
                    ui.add_space(below);
                });
                p.offset = out.state.clamped_offset().y;
            },
            Page { value: 1.5, slider: 50.0, ..Page::default() },
        );
        h.ctx.add_plugin(TouchScroll::default());
        h.run();
        h
    }

    fn touch(h: &mut Harness<'static, Page>, phase: TouchPhase, pos: Pos2) {
        let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        // in one frame, as the window gives them
        let events = &mut h.input_mut().events;
        events.push(Event::Touch { device_id: TouchDeviceId(1), id: TouchId(1), phase, pos, force: None });
        match phase {
            TouchPhase::Start => events.extend([Event::PointerMoved(pos), button(true)]),
            TouchPhase::Move => events.push(Event::PointerMoved(pos)),
            _ => events.extend([button(false), Event::PointerGone]),
        }
        h.step();
    }

    /// A finger from `from` over `by` in ten steps; a short tap without `by`.
    fn drag(h: &mut Harness<'static, Page>, from: Pos2, by: Vec2) {
        touch(h, TouchPhase::Start, from);
        for i in 1..=if by == Vec2::ZERO { 0 } else { 10 } {
            touch(h, TouchPhase::Move, from + by * (i as f32 / 10.0));
        }
        touch(h, TouchPhase::End, from + by);
        h.run();
    }

    fn value(h: &Harness<'static, Page>) -> Pos2 {
        h.get_by_role(egui::accesskit::Role::SpinButton).rect().center()
    }

    #[test]
    fn a_scroll_that_starts_on_a_value_leaves_the_value() {
        let mut h = page();
        let at = value(&h);
        drag(&mut h, at, vec2(4.0, -90.0));
        assert_eq!((h.state().value, h.state().slider), (1.5, 50.0));
        assert!(h.state().offset > 60.0, "the page scrolls: {}", h.state().offset);
        let at = h.get_by_role(egui::accesskit::Role::Slider).rect().center() + vec2(20.0, 0.0);
        let before = h.state().offset;
        drag(&mut h, at, vec2(4.0, 60.0));
        assert_eq!((h.state().value, h.state().slider), (1.5, 50.0));
        assert!(h.state().offset < before - 30.0, "the page scrolls back: {}", h.state().offset);
    }

    #[test]
    fn a_scroll_just_beside_a_value_and_a_long_press_leave_it() {
        let mut h = page();
        let at = h.get_by_role(egui::accesskit::Role::SpinButton).rect().center_top() - vec2(0.0, 3.0);
        drag(&mut h, at, vec2(4.0, -90.0));
        assert_eq!(h.state().value, 1.5);
        assert!(h.state().offset > 60.0, "the page scrolls: {}", h.state().offset);
        let at = value(&h);
        touch(&mut h, TouchPhase::Start, at);
        h.run_steps(8);
        for x in [20.0, 50.0, 80.0] {
            touch(&mut h, TouchPhase::Move, at + vec2(x, 0.0));
        }
        assert_eq!(h.state().value, 1.5);
    }

    /// The page fits on the screen, or it is the first touch after the start: there is nothing to scroll.
    #[test]
    fn a_swipe_on_a_page_that_does_not_scroll_leaves_the_value() {
        for below in [0.0, 900.0] {
            let mut h = page_of(below);
            for by in [vec2(4.0, -90.0), vec2(-4.0, 90.0)] {
                let at = value(&h);
                drag(&mut h, at, by);
                let at = h.get_by_role(egui::accesskit::Role::Slider).rect().center() + vec2(20.0, 0.0);
                drag(&mut h, at, by);
                assert_eq!((h.state().value, h.state().slider), (1.5, 50.0), "{below} {by:?}");
            }
        }
        sideways(page_of(0.0));
    }

    #[test]
    fn a_finger_sideways_changes_the_value() {
        sideways(page());
    }

    fn sideways(mut h: Harness<'static, Page>) {
        let at = value(&h);
        drag(&mut h, at, vec2(80.0, 3.0));
        assert!(h.state().value > 10.0, "{}", h.state().value);
        let at = h.get_by_role(egui::accesskit::Role::Slider).rect().center();
        drag(&mut h, at, vec2(40.0, 3.0));
        assert!(h.state().slider > 60.0, "{}", h.state().slider);
        assert_eq!(h.state().offset, 0.0);
    }

    #[test]
    fn a_tap_types_a_value_and_sets_a_slider() {
        let mut h = page();
        let slider = h.get_by_role(egui::accesskit::Role::Slider).rect();
        drag(&mut h, slider.center() + vec2(slider.width() / 4.0, 0.0), Vec2::ZERO);
        assert!((70.0..95.0).contains(&h.state().slider), "{}", h.state().slider);
        let at = value(&h);
        drag(&mut h, at, Vec2::ZERO);
        assert!(h.ctx.memory(|m| m.focused().is_some()), "a tap opens the value to type");
        assert_eq!(h.state().value, 1.5);
    }

    #[test]
    fn push_to_talk_holds_while_the_finger_moves() {
        let mut h = page();
        let at = h.get_by_label("talk").rect().center();
        touch(&mut h, TouchPhase::Start, at);
        touch(&mut h, TouchPhase::Move, at + vec2(0.0, -40.0));
        touch(&mut h, TouchPhase::Move, at + vec2(0.0, -60.0));
        assert!(h.state().talk);
        assert_eq!(h.state().offset, 0.0);
        touch(&mut h, TouchPhase::End, at);
        h.run();
        assert!(!h.state().talk);
    }
}
