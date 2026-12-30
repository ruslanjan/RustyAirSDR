// SPDX-License-Identifier: GPL-3.0-or-later

//! Favourites live in the Memory bank. Place the name just above the
//! frequency scale, with a gold tick at the exact saved frequency.
use super::{RustyAirSdrApp, central::Axis};
use crate::format::format_freq;
use egui::{Button, Color32, Rect, RichText, Ui, pos2, vec2};
use rusty_air_sdr_store::memory::Memory;

fn name(m: &Memory) -> String {
    if m.name.trim().is_empty() { format_freq(m.freq_hz as f64) } else { m.name.clone() }
}

fn description(m: &Memory) -> String {
    format!("{} · {} · {}", name(m), m.mode.to_uppercase(), format_freq(m.freq_hz as f64))
}

impl RustyAirSdrApp {
    fn visible_favourites(&self, view: crate::widgets::spectrum::Band) -> impl Iterator<Item = &Memory> {
        let range = view.lo()..=view.hi();
        self.panels.iter().find(|p| p.id() == "store_memories")
            .into_iter().flat_map(|p| p.spectrum_memories())
            .filter(move |m| m.favourite && range.contains(&(m.freq_hz as f64)))
    }

    pub(super) fn has_favourites(&self, view: crate::widgets::spectrum::Band) -> bool {
        self.s.show_labels && !self.identify_tool && self.visible_favourites(view).next().is_some()
    }

    pub(super) fn spectrum_favourites(&mut self, ui: &mut Ui, rect: Rect, axis: Axis) {
        if !self.s.show_labels || self.identify_tool { return; }
        let mut marks: Vec<_> = self.visible_favourites(axis.view).collect();
        if marks.is_empty() { return; }
        marks.sort_by_key(|m| m.freq_hz);
        let gold = Color32::from_rgb(255, 205, 92);
        let height = if self.mobile.on { 44.0 } else { 21.0 };
        let width = (axis.x1 - axis.x0).min(122.0);
        if width < 44.0 { return; }
        let mut picked = None;
        let mut rest = marks.as_slice();
        while let Some(&first) = rest.first() {
            let x = |m: &Memory| axis.x(m.freq_hz as f64);
            let left = (x(first) - width * 0.5).clamp(axis.x0, axis.x1 - width);
            // Group labels that would overlap. The list retains every name,
            // including different modes stored at the very same frequency.
            let n = rest.partition_point(|m| (x(m) - width * 0.5).min(axis.x1 - width) < left + width);
            let (group, tail) = rest.split_at(n);
            rest = tail;
            let area = Rect::from_min_size(pos2(left, rect.bottom() - height - 7.0), vec2(width - 2.0, height));
            for m in group {
                ui.painter().vline(x(m), area.bottom()..=rect.bottom(), (2.0, gold));
            }
            let text = if n == 1 { name(first) } else { format!("{n} memories") };
            let button = Button::new(RichText::new(text).color(gold)).truncate()
                .fill(Color32::from_rgb(58, 47, 27)).stroke((1.0, Color32::from_rgb(157, 122, 54)));
            let r = ui.place(area, button);
            if n == 1 {
                if r.clicked() { picked = Some(first); }
                r.on_hover_text(format!("Tune to {}", description(first)));
            } else {
                egui::Popup::from_toggle_button_response(&r).id(r.id.with(first.id)).show(|ui| {
                    ui.set_max_width(290.0);
                    if self.mobile.on { ui.spacing_mut().interact_size.y = 44.0; }
                    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                        for m in group {
                            if ui.button(description(m)).clicked() {
                                picked = Some(*m);
                                ui.close();
                            }
                        }
                    });
                });
            }
        }
        if let Some(m) = picked {
            let hz = m.freq_hz as f64;
            let mode = rusty_air_sdr_modes::registry::lookup(&m.mode).map(|d| d.info.id);
            // A manual recall should stay put, even if another call starts.
            self.s.follow_calls = false;
            if let Some(mode) = mode && mode != self.s.mode {
                self.s.mode = mode;
                self.mode_changed();
            }
            self.tune_to(hz, false);
        }
    }
}
