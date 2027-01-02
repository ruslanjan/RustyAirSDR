// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The decode table: a bounded log (oldest rows drop first), a text filter,
//! the detail view of the selected row and the JSON-lines export.
//!
//! The table is the view of the newest decodes only. Every decode also goes
//! to the decode history on disk (Data > History, `rusty_air_sdr_store`),
//! which has no row limit; a row that leaves the table is not lost there.

use crate::format::{iso_utc, time_of_day_utc};
use egui::{Align2, Color32, FontId, Rect, Sense, TextStyle, Ui, pos2, vec2};
use crate::widgets::empty::Empty;
use crate::widgets::phone_bar::is_touch;
use rusty_air_sdr_core::ModeId;
use std::collections::VecDeque;

mod colors;
mod export;
#[cfg(test)]
mod tests;

pub use colors::{group_color, mode_color};

pub use rusty_air_sdr_decodes::{DecodeLog, DecodeRow, MAX_ROWS, ROW_CHOICES};

/// The panel state: the log, the filter and the selection.
pub struct DecodePanel {
    pub log: DecodeLog,
    pub filter: String,
    pub selected: Option<u64>,
    /// Last export result, shown under the buttons.
    pub message: Option<(String, bool)>,
    /// Set when the user asks to open the decode history (the app opens it).
    pub open_history: bool,
    /// The mode whose rows are shown (None: every row).
    pub mode: Option<ModeId>,
    /// The user's switch "All modes": also the rows of the modes before.
    pub all_modes: bool,
}

impl Default for DecodePanel {
    fn default() -> Self {
        DecodePanel {
            log: DecodeLog::new(MAX_ROWS, rusty_air_sdr_modes::registry::name),
            filter: String::new(),
            selected: None,
            message: None,
            open_history: false,
            mode: None,
            all_modes: false,
        }
    }
}

impl DecodePanel {
    /// Complete the search for export, even while earlier rows are still loading.
    fn visible(&mut self) -> &VecDeque<u64> {
        let mode = self.mode.filter(|_| !self.all_modes);
        self.log.search(&self.filter, mode, usize::MAX);
        self.log.ids()
    }

    /// The list is that of `mode` from now on. A row of another mode does not stay open beside it.
    pub fn show_mode(&mut self, mode: ModeId) {
        if self.mode != Some(mode) {
            self.mode = Some(mode);
            if !self.all_modes {
                self.selected = None;
            }
        }
    }

    /// How many rows the tab shows without a filter: the number in its name.
    pub fn count(&self) -> usize {
        match self.mode.filter(|_| !self.all_modes) {
            Some(m) => self.log.count_in(m),
            None => self.log.len(),
        }
    }

    /// Empties the table of every mode ("Clear all").
    pub fn clear_all(&mut self) {
        self.log.clear();
        self.clear();
    }

    /// Empties the list that is shown: the rows of the mode, or every row with "All modes".
    pub fn clear(&mut self) {
        match self.mode.filter(|_| !self.all_modes) {
            Some(m) => self.log.clear_mode(m),
            None => self.log.clear(),
        }
        self.selected = None;
        self.message = None;
    }

    /// Draw the tab. `empty`: what to say while there is no row.
    pub fn ui(&mut self, ui: &mut Ui, empty: &Empty) {
        let rows = self.count();
        // on a phone the message takes the place of the list: under it neither could be read
        if is_touch(ui)
            && let Some(row) = self.selected.and_then(|id| self.log.find(id))
        {
            let back = ui.button("Back to the messages").clicked();
            details(ui, row);
            if back {
                self.selected = None;
            }
            return;
        }
        let others = self.log.len() - self.mode.map_or(self.log.len(), |m| self.log.count_in(m));
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.filter).id_salt("decode-filter").hint_text("Filter").desired_width(140.0))
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Filter decodes"));
            if ui.add_enabled(rows > 0, egui::Button::new("Clear")).on_hover_text("Empty this list: the rows shown, not those of other modes. History keeps every decode.").clicked() {
                self.clear();
            }
            ui.add_enabled_ui(rows > 0, |ui| {
                ui.menu_button("Export…", |ui| {
                    ui.weak("All matching rows, as JSON lines");
                    for (text, raw) in [("Decodes", false), ("Decodes with their raw bytes (hex)", true)] {
                        if ui.button(text).clicked() {
                            ui.close();
                            self.export(raw);
                        }
                    }
                });
            });
            if ui.button("History…").on_hover_text("Every decode of every mode, kept on disk: search, sessions and export").clicked() {
                self.open_history = true;
            }
            if (others > 0 || self.all_modes)
                && ui.checkbox(&mut self.all_modes, "All modes").on_hover_text(format!("Also show the {others} decodes that came in other modes")).changed()
            {
                // the picked row may not be in the list any more
                self.selected = None;
            }
        });
        if self.log.dropped > 0 {
            ui.weak(format!("The newest {} rows. Older ones are in History.", self.log.cap()));
        }
        if let Some((m, err)) = &self.message {
            let c = if *err {
                ui.visuals().error_fg_color
            } else {
                ui.visuals().weak_text_color()
            };
            ui.colored_label(c, m);
        }
        if rows == 0 {
            empty.show(ui);
            return;
        }
        ui.separator();

        let detail_h = if self.selected.is_some() {
            (ui.available_height() * 0.4).max(120.0)
        } else {
            0.0
        };
        let table_h = (ui.available_height() - detail_h).max(60.0);
        let (selected, modes) = (self.selected, self.all_modes);
        let mut clicked = None;
        {
            let mode = self.mode.filter(|_| !self.all_modes);
            // Leave room for live arrivals during a search (1,000 per frame).
            let budget = if self.filter.is_empty() { 32_768 } else { 2048 };
            let pending = self.log.search(&self.filter, mode, budget);
            if pending {
                ui.ctx().request_repaint();
            }
            ui.allocate_ui(vec2(ui.available_width(), table_h), |ui| {
                if pending {
                    ui.weak("Searching older messages…");
                    if self.log.ids().is_empty() {
                        return;
                    }
                }
                table(ui, &self.log, self.log.ids(), modes, selected, &mut clicked)
            });
        }
        if let Some(id) = clicked {
            self.selected = if self.selected == Some(id) {
                None
            } else {
                Some(id)
            };
        }

        if let Some(id) = self.selected {
            ui.separator();
            match self.log.find(id) {
                Some(row) => details(ui, row),
                None => {
                    ui.weak("The selected row has dropped off the log.");
                }
            }
        }
    }
}

/// Under this width a row is two lines: the message has the first one to itself.
const NARROW: f32 = 600.0;
const COL_TIME: f32 = 72.0;
const COL_MODE: f32 = 100.0;

/// The rows. `modes`: also the mode of each one (it is the same in all of them without "All modes").
fn table(ui: &mut Ui, log: &DecodeLog, idx: &VecDeque<u64>, modes: bool, selected: Option<u64>, clicked: &mut Option<u64>) {
    let font = TextStyle::Monospace.resolve(ui.style());
    let line_h = ui.text_style_height(&TextStyle::Monospace) + 4.0;
    let char_w = ui.painter().layout_no_wrap("0".into(), font.clone(), Color32::WHITE).size().x.max(1.0);
    let two = is_touch(ui) && ui.available_width() < NARROW;
    let row_h = if is_touch(ui) { (2.0 * line_h).max(44.0) } else { line_h };
    let (header, text, weak) = (ui.visuals().strong_text_color(), ui.visuals().text_color(), ui.visuals().weak_text_color());
    let dark = ui.visuals().dark_mode;
    let summary_x = COL_TIME + if modes { COL_MODE } else { 0.0 };

    if !two {
        let (hrect, _) = ui.allocate_exact_size(vec2(ui.available_width(), line_h), Sense::hover());
        let p = ui.painter().clone();
        cell(&p, hrect, 0.0, COL_TIME, "UTC", &font, header);
        if modes {
            cell(&p, hrect, COL_TIME, COL_MODE, "mode", &font, header);
        }
        cell(&p, hrect, summary_x, hrect.width() - summary_x, "message", &font, header);
    }

    if idx.is_empty() {
        ui.weak("No row matches the filter.");
        return;
    }
    let n = idx.len();
    let spacing = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical().id_salt("decode-table").auto_shrink([false, false]).show_rows(ui, row_h, n, |ui, range| {
        for k in range {
            // newest first
            let Some(row) = log.find(idx[n - 1 - k]) else {
                continue;
            };
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
            let resp = ui.interact(rect, ui.make_persistent_id(("decode-row", row.id)), Sense::click());
            let p = ui.painter_at(rect);
            if selected == Some(row.id) {
                p.rect_filled(rect, 2.0, ui.visuals().selection.bg_fill);
            } else if resp.hovered() {
                p.rect_filled(rect, 2.0, ui.visuals().widgets.hovered.weak_bg_fill);
            } else if k % 2 == 1 {
                p.rect_filled(rect, 0.0, ui.visuals().faint_bg_color);
            }
            let mode = row.mode_name;
            // without the hundredths, which the details show
            let stamp = time_of_day_utc(row.decode.time);
            let time = stamp.split('.').next().unwrap_or(&stamp);
            let (first, second) = if two { rect.split_top_bottom_at_fraction(0.5) } else { (rect, rect) };
            // on two lines a long message goes on in the second one, beside the time
            let fits = if two { ((rect.width() - 8.0) / char_w) as usize } else { usize::MAX };
            let (message, rest) = split_line(&row.decode.summary, fits);
            cell(&p, second, 0.0, COL_TIME, time, &font, weak);
            if two {
                cell(&p, second, summary_x, rect.width() - summary_x, rest.trim_start(), &font, text);
            }
            if modes {
                cell(&p, second, COL_TIME, COL_MODE, mode, &font, mode_color(row.decode.mode, dark));
            }
            let x = if two { 0.0 } else { summary_x };
            cell(&p, first, x, rect.width() - x, message, &font, text);
            if resp.clicked() {
                *clicked = Some(row.id);
            }
        }
    });
    ui.spacing_mut().item_spacing.y = spacing;
}

/// The start of `t` that fits in `columns`, cut at a space when there is one, and the rest. A Chinese, Japanese or
/// Korean sign takes two columns.
fn split_line(t: &str, columns: usize) -> (&str, &str) {
    if columns == usize::MAX {
        return (t, "");
    }
    let mut used = 0;
    let cut = t.char_indices().find(|(_, c)| {
        used += if *c >= '\u{1100}' { 2 } else { 1 };
        used > columns
    });
    match cut {
        Some((i, _)) => t.split_at(t[..i].rfind(' ').filter(|&s| s > 0).unwrap_or(i)),
        None => (t, ""),
    }
}

fn cell(p: &egui::Painter, row: Rect, x: f32, w: f32, t: &str, font: &FontId, c: Color32) {
    let r = Rect::from_min_size(pos2(row.left() + x, row.top()), vec2(w - 4.0, row.height()));
    p.with_clip_rect(r).text(
        pos2(r.left() + 2.0, r.center().y),
        Align2::LEFT_CENTER,
        t,
        font.clone(),
        c,
    );
}

fn details(ui: &mut Ui, row: &DecodeRow) {
    let d = &row.decode;
    egui::ScrollArea::vertical()
        .id_salt("decode-details")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.label(egui::RichText::new(&d.summary).strong());
            egui::Grid::new(("decode-fields", row.id)).num_columns(2).striped(true)
                .show(ui, |ui| {
                    ui.weak("time");
                    ui.monospace(iso_utc(d.time));
                    ui.end_row();
                    ui.weak("mode");
                    ui.label(rusty_air_sdr_modes::registry::name(d.mode));
                    ui.end_row();
                    if let Some((lat, lon)) = d.position {
                        ui.weak("position");
                        ui.monospace(format!("{lat:.5}, {lon:.5}"));
                        ui.end_row();
                    }
                    for (k, v) in &d.fields {
                        ui.weak(k);
                        ui.add(egui::Label::new(egui::RichText::new(v).monospace()).wrap());
                        ui.end_row();
                    }
                });
            if let Some(raw) = d.raw_bytes() {
                crate::widgets::hexview::show(ui, "decodes", &raw);
            }
        });
}
