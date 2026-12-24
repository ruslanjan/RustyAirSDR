// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The mode of the last run is not in the mode list: its plugin was deleted, disabled or refused. The app starts in
//! the default mode and says so once; the user closes the note.

use super::RustyAirSdrApp;
use crate::settings::{Settings, known_mode};
use rusty_air_sdr_core::ModeId;

/// The mode of these saved settings when this program does not have it.
pub(super) fn of(saved: Option<&Settings>) -> Option<ModeId> {
    saved.map(|s| s.mode).filter(|m| known_mode(*m).is_none())
}

impl RustyAirSdrApp {
    /// The note, over the page until the user closes it.
    pub(super) fn lost_mode_note(&mut self, ctx: &egui::Context) {
        let Some(lost) = self.extras.lost_mode else { return };
        let (mut close, mut plugins) = (false, false);
        let gap = if self.mobile.on { 100.0 } else { 70.0 };
        egui::Window::new("The last mode is not there")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -gap])
            .show(ctx, |ui| {
                ui.set_max_width((ctx.content_rect().width() - 40.0).min(460.0));
                if self.mobile.on {
                    crate::widgets::phone_bar::touch_sized(ui);
                }
                let now = rusty_air_sdr_modes::registry::name(self.s.mode);
                ui.label(format!(
                    "The mode \"{lost}\" of the last run is not in the mode list, so the receiver is in {now}. If a plugin gave \
                     that mode, the plugin is deleted, disabled or not used: see {}.",
                    super::plugin_stop::plugins_path(self.mobile.on)
                ));
                ui.horizontal_wrapped(|ui| {
                    plugins = ui.button("Plugins…").clicked();
                    close = ui.button("Close").clicked();
                });
            });
        if plugins {
            self.open_panel("toolbox_plugins");
        }
        if plugins || close {
            self.extras.lost_mode = None;
        }
    }
}
