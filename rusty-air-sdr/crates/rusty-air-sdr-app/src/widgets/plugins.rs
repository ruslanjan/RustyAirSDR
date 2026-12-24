// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The "Plugins" part of Help > Voice codecs. A plugin can give a voice codec too, so this part says which ones
//! do and leads to Tools > Plugins, the one place with the list of the plugins.

use egui::RichText;

/// Where the click on "Plugins…" is kept until the app opens the window.
fn open_id() -> egui::Id {
    egui::Id::unique("open-plugins-window")
}

/// True, one time, after a click on "Plugins…": the app then opens Tools > Plugins.
pub fn take_open(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(open_id())).unwrap_or(false)
}

pub fn section(ui: &mut egui::Ui) {
    ui.label(RichText::new("Plugins").strong());
    let ids = rusty_air_sdr_plugin::installed().map(|s| s.codec_ids().join(", ")).unwrap_or_default();
    ui.label(if ids.is_empty() {
        "A plugin can add a voice codec too. No loaded plugin has one.".to_owned()
    } else {
        format!("Voice codecs of the loaded plugins: {ids}.")
    });
    if ui.button("Plugins…").clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(open_id(), true));
    }
}
