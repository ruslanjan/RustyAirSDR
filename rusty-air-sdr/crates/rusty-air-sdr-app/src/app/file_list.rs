// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The list of IQ files of the phone layout: Android has no file dialog for a native app.

use super::RustyAirSdrApp;
use super::mobile::copying_text;
use crate::widgets::phone_bar::PhoneTab;
use egui::vec2;

/// Most files in the list.
const MAX_FILES: usize = 200;

impl RustyAirSdrApp {
    /// Opens the file list of the phone layout on `dir` (Android: the files folder of the app),
    /// with the IQ recordings of the app (the `Recordings` folders) first.
    pub(super) fn open_file_list(&mut self, dir: std::path::PathBuf) {
        let mut files = Vec::new();
        for d in crate::filedlg::shared_dir().iter().chain([&dir]) {
            for d in [&d.join("Recordings"), d] {
                files.extend(crate::filedlg::list_iq_files(d, MAX_FILES.saturating_sub(files.len())));
            }
        }
        self.mobile.files = Some((dir, files));
        self.mobile.pick_error.clear();
        self.mobile.no_access = crate::filedlg::shared_problem().is_some();
        self.mobile.files_top = true;
    }

    /// The file list: the recordings of the files folder.
    pub(super) fn file_list(&mut self, ctx: &egui::Context) {
        let Some((dir, files)) = &self.mobile.files else {
            return;
        };
        let (mut open, mut picked, mut again, mut pick, mut allow) = (true, None, false, false, false);
        let (error, no_access) = (&self.mobile.pick_error, self.mobile.no_access);
        let window = egui::Window::new("Open IQ file").open(&mut open).collapsible(false);
        let area = crate::widgets::sheet::area(ctx);
        let window = if area.is_some() { crate::widgets::sheet::sheet(ctx, window) } else { window.anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0)) };
        let to_top = std::mem::take(&mut self.mobile.files_top);
        window.scroll([false, false]).show(ctx, |ui| {
            // all in one scroll area: a low screen has no room for the text above a list
            let h = if area.is_some() { ui.available_height() } else { (ctx.content_rect().height() - 90.0).clamp(120.0, 640.0) };
            let mut scroll = egui::ScrollArea::vertical().auto_shrink([false, area.is_none()]).max_height(h).min_scrolled_height(h);
            if to_top {
                scroll = scroll.vertical_scroll_offset(0.0);
            }
            scroll.show(ui, |ui| {
                // first: a low screen shows only a few lines
                if cfg!(target_os = "android") {
                    pick = ui
                        .add_enabled(!crate::picker::pending(), egui::Button::new("Pick a file on the phone…"))
                        .on_hover_text("Opens the file picker of Android. The files are copied into the folder of the app.")
                        .clicked();
                }
                if let Some(n) = crate::picker::copied() {
                    ui.label(copying_text(n));
                } else if !error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                if no_access {
                    ui.label("Recordings in Download/RustyAirSDR are not in this list: the app needs the storage access to read them.");
                    allow = ui.button("Allow the storage access…").clicked();
                }
                let shared = crate::filedlg::shared_dir();
                ui.label(format!("Recordings in {}", shared.as_ref().unwrap_or(dir).display()));
                ui.weak(if shared.is_some() { crate::filedlg::EARLIER } else { "Copy recordings to this folder with a file manager or from a computer." });
                again = ui.button("Read the folder again").clicked();
                if cfg!(target_os = "android") {
                    ui.weak(crate::picker::PICK_BOTH);
                }
                ui.separator();
                if files.is_empty() {
                    ui.label("No recordings in this folder.");
                }
                for p in files {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    if ui.add(egui::Button::new(name).min_size(vec2(ui.available_width(), 38.0))).clicked() {
                        picked = Some(p.clone());
                    }
                }
            });
        });
        if pick {
            self.mobile.pick_error.clear();
            if let Err(why) = crate::picker::start(crate::picker::PickFor::IqFile) {
                self.mobile.pick_error = format!("The file picker did not open: {why}.");
            }
        }
        if allow {
            // the list is read again when the user has allowed it (`look_for_access`)
            crate::filedlg::ask_access();
        }
        if again {
            let dir = dir.clone();
            self.open_file_list(dir);
            let n = self.mobile.files.as_ref().map_or(0, |f| f.1.len());
            crate::notice::show(&self.egui_ctx, format!("{n} recordings in the folder"));
        }
        if let Some(p) = picked {
            // also the Library, whose button can open this list
            self.close_sheets();
            self.use_file(&p);
            self.show_phone_tab(PhoneTab::Spectrum);
        } else if !open {
            self.mobile.files = None;
        }
    }
}
