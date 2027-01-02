// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The Calls tab on a phone: the list has the whole tab. Each call is a row of two lines; a tap opens its details in
//! place of the list, with a button back. The search, the order and the export are folded under "Filter".

use super::desk::RowAudio;
use super::ui::{length_of, start_text, state_color};
use super::{CallsPanel, ListenCaps, Listen};
use crate::widgets::empty::Empty;
use egui::{Align2, Rect, Sense, TextStyle, Ui, vec2};

/// Height of the two lines of a call.
const ROW_H: f32 = 52.0;

impl CallsPanel {
    pub(super) fn phone_ui(&mut self, ui: &mut Ui, caps: &ListenCaps, empty: &Empty) {
        if let Some(id) = self.selected.filter(|_| self.phone_details)
            && self.find(id).is_some()
        {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Back to the calls").clicked() {
                    self.phone_details = false;
                }
                if let Some(clip) = self.find(id).and_then(|c| self.clip(c)) {
                    self.play_button(ui, id, clip);
                }
                // Record / Save of this call: on the desktop it is in the row
                let row = self.desk.as_ref().zip(self.find(id)).map_or(RowAudio::None, |(d, c)| d.lock().row(c));
                if !matches!(row, RowAudio::None) {
                    self.sound_cell(ui, id, &row);
                }
            });
            self.details(ui, id, caps);
            return;
        }
        self.phone_details = false;
        egui::ScrollArea::vertical().id_salt("calls-phone").auto_shrink([false, false]).show(ui, |ui| {
            let filtered = self.only_active || self.only_kept || !self.search.is_empty();
            ui.horizontal_wrapped(|ui| {
                if ui.add(egui::Button::new("Filter").selected(self.phone_tools)).on_hover_text("Search, order, export and clear the calls").clicked() {
                    self.phone_tools = !self.phone_tools;
                }
                self.timeline_button(ui);
                if filtered && !self.phone_tools {
                    ui.weak("on");
                }
                if self.phone_tools {
                    self.tools(ui);
                }
            });
            // what plays matters once there is a call to pick, or while the user's pick holds
            if caps.any() && !self.replay.active() && (self.count() > 0 || self.held(caps) != Listen::Auto) {
                self.listen_row(ui, caps);
            }
            let timeline = self.show_timeline();
            let shown = self.history.displayed_ids(timeline);
            self.list_note(ui, shown.len());
            if self.count() == 0 {
                empty.show(ui);
                return;
            }
            if self.show_timeline() {
                self.draw_timeline(ui, &shown, true);
                return;
            }
            // only the rows on the screen are drawn: the list can hold thousands
            let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H * shown.len() as f32), Sense::hover());
            let clip = ui.clip_rect();
            let first = ((clip.top() - all.top()) / ROW_H).max(0.0) as usize;
            for (i, id) in shown.iter().enumerate().skip(first) {
                let rect = Rect::from_min_size(all.min + vec2(0.0, ROW_H * i as f32), vec2(all.width(), ROW_H));
                if rect.top() > clip.bottom() {
                    break;
                }
                self.phone_row(ui, *id, rect);
            }
        });
    }

    /// "DMR 2145 -> 4601    active" over "12-23 07:43:07, 0:06, playing".
    fn phone_row(&mut self, ui: &mut Ui, id: u64, rect: Rect) {
        let Some(c) = self.find(id) else { return };
        let clip = self.clip(c);
        let mut row = rect;
        row.max.x -= 64.0;
        let hit = if clip.is_some() { row } else { rect };
        let r = ui.interact(hit, ui.scope_id().with(("call", id)), Sense::click());
        let rect = row;
        let mut second = format!("{} UTC", start_text(c.start));
        if c.length_s().is_some() {
            second += &format!(", {}", length_of(c));
        }
        if c.playing && c.active && !self.replay.active() {
            second.push_str(", playing");
        }
        if c.keep {
            second.push_str(", kept");
        }
        match self.desk.as_ref().map(|d| d.lock().row(c)) {
            Some(RowAudio::Recording) => second.push_str(", recording"),
            Some(RowAudio::Saved(_)) => second.push_str(", saved"),
            _ => {}
        }
        let (name, state, color) = (c.name(), c.state(), state_color(ui, c));
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{name}, {state}, {second}")));
        let v = ui.style().interact_selectable(&r, false);
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        if r.hovered() || r.has_focus() {
            p.rect_filled(rect, 4.0, v.weak_bg_fill);
        }
        let (body, small) = (TextStyle::Body.resolve(ui.style()), TextStyle::Small.resolve(ui.style()));
        let state_w = p.text(rect.right_top() + vec2(-6.0, 7.0), Align2::RIGHT_TOP, state, body.clone(), color).width();
        let mut left = rect;
        left.max.x -= state_w + 14.0;
        ui.painter().with_clip_rect(left.intersect(ui.clip_rect())).text(rect.left_top() + vec2(6.0, 7.0), Align2::LEFT_TOP, name, body, v.text_color());
        p.text(rect.left_bottom() + vec2(6.0, -7.0), Align2::LEFT_BOTTOM, second, small, ui.visuals().weak_text_color());
        p.hline(rect.x_range(), rect.bottom(), ui.visuals().widgets.noninteractive.bg_stroke);
        if r.clicked() {
            (self.selected, self.phone_details) = (Some(id), true);
        }
        if let Some(clip) = clip {
            let button = Rect::from_min_size(rect.right_top() + vec2(4.0, 3.0), vec2(60.0, 46.0));
            ui.scope_builder(egui::UiBuilder::new().id_salt(("replay", id)).max_rect(button), |ui| {
                self.play_button(ui, id, clip);
            });
        }
    }
}
