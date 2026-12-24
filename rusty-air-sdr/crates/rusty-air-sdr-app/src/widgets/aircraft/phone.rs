// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The Aircraft tab on a phone: one row of controls (Map / List, the
//! search, Options), the options folded away until asked for, then the map
//! or the list over all the height that is left. A picked aircraft's card
//! sits above the map, in a short scroll area, so the map keeps most of the
//! screen.

use super::{AcView, AircraftPanel, AircraftSettings, Col};
use egui::Ui;

/// The columns of the list on a phone.
pub const PHONE_COLS: [Col; 5] = [Col::Name, Col::Alt, Col::Speed, Col::Dist, Col::Seen];

impl AircraftPanel {
    pub(super) fn phone_ui(&mut self, ui: &mut Ui, s: &mut AircraftSettings, station: Option<(f64, f64)>, now: f64, empty: &crate::widgets::empty::Empty) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.phone_view, AcView::Map, "Map");
            ui.selectable_value(&mut self.phone_view, AcView::Table, format!("List ({})", self.store.len()));
            let room = (ui.available_width() - 90.0).max(80.0);
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Search").desired_width(room));
            ui.toggle_value(&mut self.phone_options, "Options");
        });
        if self.phone_options {
            self.options_row(ui, s, station);
        }
        self.count_row(ui, station);
        if self.store.is_empty() {
            empty.show(ui);
        }
        if self.selected.is_some() {
            egui::ScrollArea::vertical().id_salt("ac_phone_card").max_height(150.0).show(ui, |ui| {
                self.detail(ui, s, station, now);
            });
        }
        let avail = ui.available_size();
        match self.phone_view {
            AcView::Table => self.table(ui, s, station, now, &PHONE_COLS),
            _ => self.map_ui(ui, s, station, avail),
        }
        self.save_view(s);
    }
}
