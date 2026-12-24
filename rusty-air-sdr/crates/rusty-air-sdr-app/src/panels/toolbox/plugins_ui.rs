// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The window of Tools > Plugins (`plugins.rs` has the list and the actions).

use super::plugins::{Next, Now, PluginsPanel, Row};
use crate::panels::{Panel, PanelCtx, PanelGroup};
use crate::widgets::phone_bar::{TOUCH_H, is_touch, touch_sized};
use crate::widgets::tone::Tone;
use egui::{RichText, Ui, vec2};
use rusty_air_sdr_plugin::State;
use std::path::Path;

/// The guide for the authors of plugins.
pub(super) const GUIDE: &str = "https://github.com/ruslanjan/RustyAirSDR/blob/main/rusty-air-sdr/docs/PLUGINS.md";

/// The link to the guide, as high as a finger needs on the phone.
fn guide_link(ui: &mut Ui) {
    let text = "How to make a plugin";
    if !is_touch(ui) {
        ui.hyperlink_to(text, GUIDE);
        return;
    }
    let text = RichText::new(text).color(ui.visuals().hyperlink_color).underline();
    if ui.add(egui::Button::new(text).frame(false).min_size(vec2(0.0, TOUCH_H))).clicked() {
        ui.ctx().open_url(egui::OpenUrl::new_tab(GUIDE));
    }
}

impl PluginsPanel {
    fn row_ui(&mut self, ui: &mut Ui, r: &Row) {
        ui.scope(|ui| {
            // text only: not as high as a row of buttons for a finger
            ui.spacing_mut().interact_size.y = 0.0;
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(r.title()).strong());
                if !r.id.is_empty() && r.id != r.name {
                    ui.weak(&r.id);
                }
            });
        });
        let (text, tone) = r.state_text(&self.state);
        tone.label(ui, text);
        for p in &r.problems {
            Tone::Attention.label(ui, p);
        }
        if !r.detail.is_empty() {
            ui.label(&r.detail);
        }
        ui.weak(r.dir.display().to_string());
        if !r.removable && !r.id.is_empty() && r.next != Next::Gone {
            ui.weak("It is not in your plugins folder: to delete it, delete this folder.");
        }
        if r.can_load() || r.removable {
            ui.horizontal_wrapped(|ui| self.row_buttons(ui, r));
        }
        ui.separator();
    }

    fn row_buttons(&mut self, ui: &mut Ui, r: &Row) {
        if self.confirm.as_deref() == Some(&r.dir) {
            ui.label(format!("Delete {}?", r.name));
            if ui.button("Delete").clicked() {
                self.remove(&r.dir);
            }
            if ui.button("Cancel").clicked() {
                self.confirm = None;
            }
            return;
        }
        if r.can_load() {
            let mut on = !self.state.is_disabled(&r.id);
            let b = ui.checkbox(&mut on, "Load at the start");
            let (enabled, name) = (b.enabled(), format!("Load {} at the start", r.id));
            b.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, on, &name));
            if b.changed() {
                self.set_enabled(&r.id, on);
            }
        }
        if r.removable && ui.button("Delete…").on_hover_text("Delete the folder of this plugin").clicked() {
            self.confirm = Some(r.dir.clone());
        }
    }

    /// The buttons above the list.
    fn actions(&mut self, ui: &mut Ui, user: &Path) {
        if let Some(dir) = &self.copy_to {
            ui.label(format!(
                "To add a plugin, connect the phone to a computer with USB and copy the plugin folder (plugin.toml and the \
                 .wasm file) into {}. Then close the app and start it again. The file managers of Android 11 and later \
                 cannot open this folder.",
                dir.display()
            ));
        }
        ui.horizontal_wrapped(|ui| {
            if self.copy_to.is_none()
                && ui.button("Install from a folder…").clicked()
                && let Some(src) = crate::filedlg::FileDialog::new().pick_folder()
            {
                self.install(&src);
            }
            if ui.button("Open plugins folder").clicked() {
                crate::widgets::codecs::reveal(ui.ctx(), self.copy_to.as_deref().unwrap_or(user));
            }
            if ui.button("Refresh").clicked() {
                self.stale = true;
                crate::notice::show(ui.ctx(), "Read the plugins folder again");
            }
            let mut safe = self.state.safe_mode;
            if ui.checkbox(&mut safe, "Safe mode: load no plugins").changed() {
                self.set_safe_mode(safe);
            }
            if !self.list.is_empty() {
                guide_link(ui);
            }
        });
    }

    fn body(&mut self, ui: &mut Ui) {
        ui.label("A plugin adds modes, voice codecs and signals for Identify. Plugins are loaded when the program starts.");
        let Some(user) = self.user.clone() else {
            Tone::Error.label(ui, "This computer has no folder for plugins: the home folder is not known. Set the environment variable RUSTYAIRSDR_DATA_DIR to a folder.");
            guide_link(ui);
            return;
        };
        if !self.state.damaged.is_empty() {
            Tone::Error.label(
                ui,
                format!(
                    "Safe mode is on, because {}. The file says which plugins are disabled, so that is not known now. \
                     Refresh reads it again. A change here replaces a damaged file. Then every plugin \
                     loads that you do not disable.",
                    self.state.damaged
                ),
            );
        }
        for n in &self.notes {
            Tone::Attention.label(ui, n);
        }
        self.actions(ui, &user);
        if !self.note.is_empty() {
            if self.failed {
                Tone::Error.label(ui, &self.note);
            } else {
                ui.label(&self.note);
            }
        }
        ui.separator();
        if self.list.iter().all(|r| matches!(r.now, Now::NoPlugin(_))) {
            ui.label("Each plugin appears here with its state and what it adds. No plugin is installed.");
            ui.label(if self.copy_to.is_some() {
                "Copy the folder of a plugin as described above, or make a plugin of your own:"
            } else {
                "Install one from its folder with the button above, or make a plugin of your own:"
            });
            if self.list.is_empty() {
                guide_link(ui);
            } else {
                ui.separator();
            }
        }
        for r in self.list.clone() {
            self.row_ui(ui, &r);
        }
    }
}

impl Panel for PluginsPanel {
    fn id(&self) -> &'static str {
        "toolbox_plugins"
    }
    fn title(&self) -> &str {
        "Plugins"
    }
    fn group(&self) -> PanelGroup {
        PanelGroup::Tools
    }
    fn window_size(&self) -> [f32; 2] {
        [560.0, 460.0]
    }
    fn tick(&mut self, _cx: &mut PanelCtx<'_>) {
        // the window was closed: the folders can have changed when it opens again
        self.stale |= !std::mem::take(&mut self.shown);
    }
    fn ui(&mut self, ui: &mut Ui, _cx: &mut PanelCtx<'_>) {
        self.shown = true;
        if self.stale || self.stops != rusty_air_sdr_plugin::stop_count() {
            self.state = self.user.as_deref().map(State::load).unwrap_or_default();
            let set = rusty_air_sdr_plugin::installed();
            self.refresh(set.as_deref(), rusty_air_sdr_modes::registry::refused_modes());
        }
        if crate::widgets::sheet::area(ui.ctx()).is_some() {
            // the sheet of the phone layout scrolls
            ui.set_max_width(ui.available_width());
            touch_sized(ui);
            self.body(ui);
        } else {
            egui::ScrollArea::vertical().id_salt("plugins_list").auto_shrink([false, false]).show(ui, |ui| self.body(ui));
        }
    }
}
