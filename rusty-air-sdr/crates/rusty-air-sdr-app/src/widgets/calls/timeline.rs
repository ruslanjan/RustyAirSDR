// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! TETRA call timeline, one selectable lane per merged call.
use rusty_air_sdr_calls::activity::{Axis, amplitude};
use super::{
    CallsPanel,
    desk::RowAudio,
    ui::{length_text, start_text},
};
use egui::{Align2, Color32, FontId, Rect, Sense, Ui, pos2, vec2};

const PAGE: usize = 8;

impl CallsPanel {
    fn tetra_view(&self) -> bool {
        self.mode.is_some_and(|m| m.0 == "tetra") && !self.all_modes
    }
    pub(super) fn show_timeline(&self) -> bool {
        self.timeline && self.tetra_view()
    }
    pub(super) fn timeline_button(&mut self, ui: &mut Ui) {
        if self.tetra_view() && self.count() > 0 &&
            ui.add(egui::Button::new("Timeline").selected(self.timeline))
                .on_hover_text("Show when each TETRA call started and how long it lasted. Select a row for details and replay.").clicked() {
            self.timeline = !self.timeline;
            self.timeline_page = 0;
        }
    }
    pub(super) fn draw_timeline(&mut self, ui: &mut Ui, shown: &[u64], phone: bool) {
        if shown.is_empty() {
            ui.weak("No calls match these filters.");
            return;
        }
        let pages = shown.len().div_ceil(PAGE);
        self.timeline_page = self.timeline_page.min(pages - 1);
        if pages > 1 {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(self.timeline_page > 0, egui::Button::new("Previous"))
                    .clicked()
                {
                    self.timeline_page -= 1;
                }
                if ui
                    .add_enabled(self.timeline_page + 1 < pages, egui::Button::new("Next"))
                    .clicked()
                {
                    self.timeline_page += 1;
                }
                ui.weak(format!("{} / {pages}", self.timeline_page + 1));
            });
        }
        let ids =
            &shown[self.timeline_page * PAGE..shown.len().min((self.timeline_page + 1) * PAGE)];
        if !phone && !self.selected.is_some_and(|id| ids.contains(&id)) {
            self.selected = ids.first().copied();
        }
        let rows: Vec<_> = ids.iter().filter_map(|id| self.find(*id)).collect();
        let Some(axis) = Axis::of(&rows) else { return };
        let mut picked = None;
        let width = ui.available_width().max(1.);
        let gutter = (width * 0.42).min(130.);
        let font = FontId::proportional(12.);
        let fg = ui.visuals().text_color();
        let weak = ui.visuals().weak_text_color();
        let wave = if ui.visuals().dark_mode {
            Color32::from_rgb(67, 219, 190)
        } else {
            Color32::from_rgb(0, 108, 94)
        };
        let track = ui.visuals().hyperlink_color;
        let (head, _) = ui.allocate_exact_size(vec2(width, 22.), Sense::hover());
        let left = head.left() + gutter;
        let right = (head.right() - 6.).max(left + 1.);
        let p = ui.painter_at(head);
        p.text(
            head.left_center(),
            Align2::LEFT_CENTER,
            "Call start · UTC",
            font.clone(),
            weak,
        );
        p.text(
            pos2(left, head.center().y),
            Align2::LEFT_CENTER,
            start_text(axis.start)
                .split_whitespace()
                .last()
                .unwrap_or("-"),
            font.clone(),
            fg,
        );
        if right - left > 112. {
            let end = if axis.span < 60. {
                format!("+{:.1} s", axis.span)
            } else {
                format!("+{}", length_text(axis.span))
            };
            p.text(
                pos2(right, head.center().y),
                Align2::RIGHT_CENTER,
                end,
                font.clone(),
                fg,
            );
        }
        for c in &rows {
            let (rect, _) = ui.allocate_exact_size(vec2(width, 48.), Sense::hover());
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let hit = ui.interact(
                rect,
                ui.scope_id().with(("timeline-lane", c.id)),
                Sense::click(),
            );
            let p = ui.painter_at(rect);
            let selected = self.selected == Some(c.id);
            let bg = if selected {
                ui.visuals().selection.bg_fill.gamma_multiply(0.38)
            } else if hit.hovered() || hit.has_focus() {
                ui.visuals().widgets.hovered.weak_bg_fill
            } else {
                ui.visuals().faint_bg_color
            };
            p.rect_filled(rect, 5., bg);
            let clip = self.clip(c);
            let (state, color) = if c.encrypted {
                ("Encrypted", crate::colors::attention(ui.visuals()))
            } else if clip.is_some() {
                ("Replay", wave)
            } else if c.voice
                || c.wide_stream.is_some()
                || c.details.iter().any(|(k, _)| k == "voice_frames")
            {
                ("Voice", track)
            } else {
                ("Signal", weak)
            };
            let slot = match c.slot.as_str() {
                "1" | "2" | "3" | "4" => c.slot.as_str(),
                _ => "?",
            };
            let label = format!("TS {slot}  ·  {state}");
            let detail = if let Some(hz) = c.wide_freq_hz {
                format!("{:.5} MHz", hz / 1e6)
            } else {
                c.name()
            };
            let text =
                p.with_clip_rect(Rect::from_min_max(rect.min, pos2(left - 3., rect.bottom())));
            text.text(
                rect.left_center() + vec2(5., -9.),
                Align2::LEFT_CENTER,
                &label,
                font.clone(),
                color,
            );
            text.text(
                rect.left_center() + vec2(5., 9.),
                Align2::LEFT_CENTER,
                &detail,
                font.clone(),
                fg,
            );
            let centre = rect.center().y;
            let x = |f: f32| left + (right - left) * f;
            for i in 0..=4 {
                p.vline(
                    x(i as f32 / 4.),
                    rect.y_range(),
                    (1., weak.gamma_multiply(0.24)),
                );
            }
            let (a, b) = axis.interval(c);
            let tip = format!(
                "{} · {} UTC · {} · {}",
                c.name(),
                start_text(c.start),
                label,
                detail
            );
            hit.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Timeline call {tip}"))
            });
            if hit.clicked() {
                picked = Some(c.id);
            }
            hit.on_hover_text(tip);
            let start = x(a);
            let end = x(b.unwrap_or(a));
            if end - start < 4. {
                p.circle_filled(pos2(start, centre), 3.5, color);
                continue;
            }
            let bar = Rect::from_min_max(pos2(start, centre - 15.), pos2(end, centre + 15.));
            p.rect_filled(bar, 4., color.gamma_multiply(0.16));
            if let Some(clip) = clip {
                let levels = amplitude(&clip.pcm, (bar.width() / 2.).ceil() as usize);
                let step = bar.width() / levels.len().max(1) as f32;
                for (i, sample) in levels.iter().enumerate() {
                    let h = 1. + sample * 12.;
                    p.vline(
                        start + (i as f32 + 0.5) * step,
                        centre - h..=centre + h,
                        (step.min(3.) * 0.72, color),
                    );
                }
            } else {
                p.hline(start..=end, centre, (2., color));
                p.vline(start, centre - 6.0..=centre + 6., (2., color));
            }
        }
        if let Some(id) = picked {
            self.selected = Some(id);
            self.phone_details = phone;
        }
        if !phone
            && let Some(id) = self.selected
            && let Some(c) = self.find(id)
        {
            let clip = self.clip(c);
            let row = self
                .desk
                .as_ref()
                .map_or(RowAudio::None, |d| d.lock().row(c));
            let name = c.name();
            ui.horizontal_wrapped(|ui| {
                if let Some(clip) = clip {
                    self.play_button(ui, id, clip);
                }
                self.sound_cell(ui, id, &row);
                ui.label(name);
            });
        }
    }
}
