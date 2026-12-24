// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The parts of the window.

pub mod about;
pub mod aircraft;
pub mod band_scan;
pub mod calls;
pub mod receiver;
pub mod rx_state;
pub mod cleanup_popup;
pub mod codecs;
pub mod plugins;
pub mod decodes;
pub mod display_settings;
pub mod empty;
pub mod faint_marks;
pub mod freq_entry;
pub mod gain_stages;
pub mod hexview;
pub mod icons;
pub mod long_menu;
pub mod margin;
pub mod mode_picker;
pub mod outputs;
pub mod sound_output;
pub mod radio_settings;
pub mod region;
pub mod sheet;
pub mod source;
pub mod spectrum;
pub mod spectrum_avg;
pub mod tile_map;
pub mod tone;
pub mod touch_scroll;
pub mod phone_bar;
pub mod toolbar;
pub mod tuner;
pub mod view;
pub mod waterfall;
pub mod waterfall_detail;
pub mod waterfall_look;
pub mod waterfall_rate;
#[cfg(test)]
mod waterfall_probe;
pub mod waterfall_scale;
#[cfg(test)]
mod more_tests;
#[cfg(test)]
mod ui_tests;
#[cfg(test)]
mod cleanup_tests;
#[cfg(test)]
mod source_tests;

/// A button that acts on what a list or a state holds ("Clear", "Stop",
/// "Send"): off while there is nothing to act on, and the hover text says
/// why, so a click never does nothing without a word.
pub fn act_button(ui: &mut egui::Ui, text: &str, can: bool, why_not: &str) -> egui::Response {
    ui.add_enabled(can, egui::Button::new(text)).on_disabled_hover_text(why_not)
}

/// [`act_button`], small.
pub fn act_small_button(ui: &mut egui::Ui, text: &str, can: bool, why_not: &str) -> egui::Response {
    ui.add_enabled(can, egui::Button::new(text).small()).on_disabled_hover_text(why_not)
}

/// The hover text of a list button while the list is empty.
pub const NOTHING_YET: &str = "Nothing here yet";

/// A check box without visible text (the text is beside it, in a grid or a
/// row), named for screen readers and tests.
/// Says beside a locator field when its text is not a Maidenhead locator, so a typo is
/// not dropped without a word. Empty text is fine (the field is optional).
pub fn locator_note(ui: &mut egui::Ui, text: &str) {
    if !text.trim().is_empty() && rusty_air_sdr_geo::locator::from_locator(text.trim()).is_none() {
        ui.colored_label(egui::Color32::from_rgb(180, 60, 0), "Not a locator (like LO71ab)");
    }
}

pub fn named_checkbox(ui: &mut egui::Ui, on: &mut bool, name: &str) -> egui::Response {
    let r = ui.checkbox(on, "");
    let (enabled, value) = (r.enabled(), *on);
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, value, name));
    r
}
