// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! A transmitter that is armed or on the air is shown on every page, with the button that stops it: it goes on while
//! its own page is not on the screen. At the bottom, so that nothing above it moves (a held push-to-talk button).

use super::RustyAirSdrApp;
use crate::settings::Workspace;
use crate::widgets::phone_bar::TOUCH_H;
use egui::{Color32, Panel, RichText, Ui, vec2};

impl RustyAirSdrApp {
    /// What is armed or on the air ("ARMED: FT8 to dummy load").
    pub(crate) fn transmitting(&self) -> Option<String> {
        self.panels.iter().find_map(|p| p.transmit_state())
    }

    pub(super) fn tx_guard(&mut self, ui: &mut Ui) {
        // the Ham page has its own row, always on the screen
        let own = if self.s.workspace == Workspace::Ham { "ham_operate" } else { "" };
        self.tx_guard_bar(ui, own, "");
    }

    /// The same for a receiver that is not on the screen: its station goes on there too.
    pub(crate) fn tx_guard_hidden(&mut self, ui: &mut Ui) {
        let name = format!("RX {}: ", self.rx_id);
        self.tx_guard_bar(ui, "", &name);
    }

    fn tx_guard_bar(&mut self, ui: &mut Ui, own: &str, name: &str) {
        let list: Vec<(usize, String)> =
            self.panels.iter().enumerate().filter(|(_, p)| p.id() != own).filter_map(|(i, p)| Some((i, p.transmit_state()?))).collect();
        if list.is_empty() {
            // the widgets below keep their ids when the bar comes: a new id lets go of a held button
            ui.skip_ahead_auto_ids(1);
            return;
        }
        // the end of a transmission must show without a touch
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        let height = if self.phone(ui.ctx()) { TOUCH_H } else { 24.0 };
        let mut halt = None;
        Panel::bottom(egui::Id::unique(("tx-guard", self.rx_id))).show(ui, |ui| {
            for (i, text) in &list {
                ui.horizontal_wrapped(|ui| {
                    let b = egui::Button::new(RichText::new("Halt TX").strong().color(Color32::WHITE)).fill(Color32::from_rgb(190, 25, 25));
                    if ui.add(b.min_size(vec2(72.0, height))).on_hover_text("Stops at once and disarms").clicked() {
                        halt = Some(*i);
                    }
                    ui.label(RichText::new(format!("{name}{text}")).strong().color(ui.visuals().error_fg_color));
                });
            }
        });
        if let Some(i) = halt {
            self.panels[i].transmit_halt();
        }
    }
}
