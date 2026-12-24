// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The phone layout: the window of a phone in portrait, or of a narrow
//! window on a small screen (View > Phone layout).
//!
//! The parts are the parts of the desktop layout, one at a time:
//! * at the top, a short top bar (`widgets::phone_bar`): Start/Stop, the
//!   frequency, the mode and the volume;
//! * in the middle, the page of the selected tab;
//! * at the bottom, the tabs: Spectrum (the spectrum and the waterfall),
//!   Radio (the left panel), Modes (the mode list), Results (the right
//!   panel) and More (Transmit, Ham, Scan, the menus, the settings).
//!
//! The menu bar, the status bar and the docking are not on the screen; the
//! More tab has the menus. Only the page on the screen is drawn, so a
//! phone draws less than a desktop window.

use super::RustyAirSdrApp;
use crate::format::format_freq;
use crate::settings::Workspace;
use crate::widgets::mode_picker::{mode_tree, tune_toggle};
use crate::widgets::phone_bar::{PhoneTab, TOUCH_H, phone_bar, phone_tabs};
use crate::widgets::spectrum::Band;
use crate::widgets::toolbar::ToolbarState;
use egui::{Panel, RichText, Ui, vec2};
use std::sync::Arc;

/// Most files in the list.
const MAX_FILES: usize = 200;

/// The state of the phone layout (not saved).
#[derive(Default)]
pub(super) struct MobileUi {
    /// The phone layout is on the screen in this frame.
    pub on: bool,
    pub tab: PhoneTab,
    /// The panels open as sheets (`open_set`): apart from the desktop's windows.
    pub sheets: std::collections::BTreeSet<String>,
    /// The file list is open (Android has no file dialog): its folder and files.
    pub files: Option<(std::path::PathBuf, Vec<std::path::PathBuf>)>,
    /// The file list was opened or read again: show its top.
    pub files_top: bool,
    /// When the copies of the earlier picks go (egui's clock).
    pub discard_at: Option<f64>,
    /// Why the last pick gave no recording, for the file list.
    pub pick_error: String,
    /// A notice for the user (where a file went), and when it came.
    pub notice: Option<(String, f64)>,
    /// When a finger was last on the screen (seconds of egui's clock).
    pub last_touch: f64,
}

/// The state line of the phone layout (`phone_status_line`).
#[derive(Debug, Clone, PartialEq)]
pub(super) enum PhoneStatus {
    /// The source or the engine failed: the error.
    Error(String),
    /// The recording was played to its end.
    EndOfFile,
}

/// The copy of the earlier pick stays this long after a good one, seconds: until the settings with
/// the new file are saved, a stopped app would start with the old one.
const DISCARD_AFTER: f64 = 60.0;

fn copying_text(bytes: u64) -> String {
    format!("Copying the picked files: {:.0} MB…", bytes as f64 / 1e6)
}

/// Time that a notice stays on the screen, seconds.
const NOTICE_TIME: f64 = 20.0;

/// Height of the buttons of the phone's spectrum header, points.
pub(super) const PHONE_HEADER_H: f32 = 34.0;

/// Why a zoom control is off.
pub(super) const ZOOM_OFF: &str = "Start the receiver to zoom (or the view is at the end of the zoom)";

impl RustyAirSdrApp {
    /// True when this frame uses the phone layout.
    pub(crate) fn phone(&self, ctx: &egui::Context) -> bool {
        self.s.prefs.phone.active(ctx.content_rect().size(), cfg!(target_os = "android"))
    }

    /// Shows a tab of the phone layout (also from a test or the command line).
    pub(super) fn show_phone_tab(&mut self, tab: PhoneTab) {
        self.mobile.tab = tab;
        self.s.workspace = Workspace::Rx;
    }

    /// Closes the windows (the sheets of the phone layout).
    pub(super) fn close_sheets(&mut self) {
        self.about_open = false;
        self.station_open = false;
        self.settings_window.open = false;
        self.codecs_window.open = false;
        self.mobile.sheets.clear();
        self.mobile.files = None;
    }

    /// Takes the answer of the file picker of Android (`crate::picker`).
    pub(super) fn picker_poll(&mut self, ctx: &egui::Context) {
        use crate::picker::PickFor;
        crate::picker::clean_at_start(std::path::Path::new(&self.s.source.file_path));
        if crate::picker::pending() {
            // the copy of the picked file ends without an event of the window
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }
        // not during a pick: its unfinished copy is in the same folder
        if !crate::picker::pending() && self.mobile.discard_at.is_some_and(|t| ctx.input(|i| i.time) > t) {
            self.mobile.discard_at = None;
            crate::picker::discard_others(std::path::Path::new(&self.s.source.file_path));
        }
        let Some((what, answer)) = crate::picker::poll() else {
            return;
        };
        match (what, answer) {
            (_, Ok(files)) if files.is_empty() => {}
            (PickFor::IqFile, Err(why)) => self.pick_failed(format!("The recording was not opened: {why}.")),
            (_, Err(why)) => crate::filedlg::set_notice(format!("The file could not be read: {why}.")),
            (PickFor::IqFile, Ok(files)) => match crate::picker::recording(&files).and_then(|p| crate::picker::check(&p).map(|hint| (p, hint))) {
                Ok((path, hint)) => {
                    self.mobile.files = None;
                    self.use_file(&path);
                    self.mobile.discard_at = Some(ctx.input(|i| i.time) + DISCARD_AFTER);
                    self.show_phone_tab(PhoneTab::Spectrum);
                    crate::filedlg::set_notice(format!("Opened {}.{hint}", path.file_name().unwrap_or_default().to_string_lossy()));
                }
                // the list stays open, to pick again
                Err(why) => {
                    crate::picker::discard(&files);
                    self.pick_failed(format!("The recording was not opened: {why}"));
                }
            },
            (PickFor::Codecs, Ok(files)) => {
                let path = &files[0];
                let mut report = crate::codec_import::Report::default();
                match rusty_air_sdr_codecs::paths::user_codec_dir() {
                    Some(to) => crate::codec_import::import_file(path, &to, &mut report),
                    None => report.refused.push((path.display().to_string(), "no codecs folder".into())),
                }
                // the copy in the files folder is not necessary after the import
                crate::picker::discard(&files);
                self.codecs.rescan();
                crate::filedlg::set_notice(report.text().unwrap_or_else(|| "These codecs are installed already.".to_owned()));
            }
        }
    }

    /// Shows why a pick gave no recording: in the file list, which would cover a notice, when that is open.
    fn pick_failed(&mut self, why: String) {
        if self.mobile.files.is_some() {
            self.mobile.pick_error = why;
        } else {
            crate::filedlg::set_notice(why);
        }
    }

    /// One frame of the phone layout.
    pub(super) fn phone_ui(&mut self, ui: &mut Ui) {
        let snap = Arc::clone(&self.snap);
        let st = ToolbarState {
            running: self.runs(),
            engine_ok: self.engine.is_ok(),
            state: self.rx_state(),
            recording: self.recording(),
            adc_peak_db: snap.adc_peak_db,
            listen: self.readout_hz(),
            cleanup: &snap.cleanup.stats,
            starred: self.starred,
        };
        let s = &mut self.s;
        let top = Panel::top("phone-top").show(ui, |ui| phone_bar(ui, s, &st)).inner;
        self.toolbar_actions(top.bar);
        if top.open_modes {
            self.show_phone_tab(PhoneTab::Modes);
        }
        self.phone_status(ui);
        let on_page = self.s.workspace == Workspace::Rx;
        let picked = Panel::bottom("phone-tabs")
            .show(ui, |ui| {
                self.notice_line(ui);
                // a page of the More tab keeps the More tab lit
                phone_tabs(ui, if on_page { self.mobile.tab } else { PhoneTab::More })
            })
            .inner;
        if let Some(t) = picked {
            self.show_phone_tab(t);
            self.close_sheets();
        }
        self.tx_guard(ui);
        // the windows are sheets over the page (`widgets::sheet`)
        crate::widgets::sheet::set_area(ui.ctx(), Some(ui.available_rect_before_wrap()));
        egui::CentralPanel::default().show(ui, |ui| {
            if self.s.workspace != Workspace::Rx {
                self.workspace_page(ui);
                return;
            }
            match self.mobile.tab {
                PhoneTab::Spectrum => self.central(ui),
                PhoneTab::Radio => self.left_panel(ui),
                PhoneTab::Modes => self.phone_modes(ui),
                PhoneTab::Results => self.right_panel(ui),
                PhoneTab::More => self.phone_more(ui),
            }
        });
        self.file_list(ui.ctx());
    }

    /// What the status bar of the desktop says and the top bar of the phone
    /// does not: an error (of the source, the radio, the audio or the
    /// engine), and the end of the file. A file can end with an error too.
    pub(super) fn phone_status_line(&self) -> Vec<PhoneStatus> {
        let err = self.reception_error();
        let mut v: Vec<PhoneStatus> = err.into_iter().map(PhoneStatus::Error).collect();
        if self.snap.finished {
            v.push(PhoneStatus::EndOfFile);
        }
        v
    }

    /// The status lines under the phone's top bar, with what to do next.
    fn phone_status(&mut self, ui: &mut Ui) {
        let lines = self.phone_status_line();
        if lines.is_empty() {
            return;
        }
        let (mut again, mut radio) = (false, false);
        Panel::top("phone-status").show(ui, |ui| {
            for line in &lines {
                match line {
                    PhoneStatus::Error(e) => {
                        crate::widgets::tone::Tone::Error.label(ui, e);
                    }
                    PhoneStatus::EndOfFile => {
                        ui.label(RichText::new("End of file").strong());
                    }
                }
            }
            ui.horizontal(|ui| {
                let b = |ui: &mut Ui, text: &str, tip: &str| ui.add(egui::Button::new(text).min_size(vec2(72.0, PHONE_HEADER_H))).on_hover_text(tip).clicked();
                again = if lines.contains(&PhoneStatus::EndOfFile) {
                    b(ui, "Play again", "Play the recording again from its start")
                } else {
                    b(ui, "Retry", "Open the source again")
                };
                radio = b(ui, "Source", "The Radio tab: choose another source or file");
            });
            ui.add_space(2.0);
        });
        if again {
            self.start_again();
        }
        if radio {
            self.show_phone_tab(PhoneTab::Radio);
            self.close_sheets();
        }
    }

    /// The notice of a file dialog of Android ("Saved to ..."), for some seconds.
    fn notice_line(&mut self, ui: &mut Ui) {
        let now = ui.input(|i| i.time);
        // before the notice: the frame that this asks for shows the notice of the end
        if let Some(text) = crate::filedlg::moving() {
            ui.weak(text);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        }
        self.mobile.notice.take_if(|n| crate::filedlg::notice_is_over(&n.0));
        if let Some(n) = crate::picker::copied() {
            ui.weak(copying_text(n));
        }
        if let Some(text) = crate::filedlg::take_notice() {
            self.mobile.notice = Some((text, now));
        }
        let Some((text, at)) = &self.mobile.notice else {
            return;
        };
        if now - at > NOTICE_TIME {
            self.mobile.notice = None;
            return;
        }
        let mut close = false;
        ui.horizontal_top(|ui| {
            let w = ui.available_width() - TOUCH_H - ui.spacing().item_spacing.x;
            ui.vertical(|ui| {
                ui.set_width(w);
                // on a phone on its side a long note would cover the page
                let screen = ui.ctx().content_rect().size();
                let h = if screen.x > screen.y { TOUCH_H } else { screen.y * 0.25 };
                egui::ScrollArea::vertical().id_salt("phone-note").max_height(h).min_scrolled_height(h).show(ui, |ui| ui.add(egui::Label::new(text).wrap()));
            });
            close = ui.add_sized(vec2(TOUCH_H, TOUCH_H), egui::Button::new("OK")).clicked();
        });
        if close {
            self.mobile.notice = None;
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    }

    /// The Modes tab: the mode tree over the whole page.
    fn phone_modes(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical().id_salt("phone-modes").auto_shrink([false, false]).show(ui, |ui| {
            tune_toggle(ui, &mut self.s.mode_tunes);
            if mode_tree(ui, &mut self.s.mode, &mut self.mode_search) {
                self.mode_picked_now(ui.ctx());
                self.show_phone_tab(PhoneTab::Spectrum);
            }
        });
    }

    /// The More tab: the other pages, the windows and the menus.
    fn phone_more(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical().id_salt("phone-more").auto_shrink([false, false]).show(ui, |ui| {
            let w = ui.available_width();
            let big = |ui: &mut Ui, text: &str, tip: &str| ui.add_sized(vec2(w, TOUCH_H), egui::Button::new(RichText::new(text).size(16.0))).on_hover_text(tip).clicked();
            ui.label(RichText::new("Pages").strong());
            for (ws, text, tip) in [
                (Workspace::Tx, "Transmit", "Transmit"),
                (Workspace::Ham, "Ham", "Amateur radio: operate, logbook, awards, spots"),
                (Workspace::Scan, "Scan", "Sweep a frequency range, a panorama wider than the radio, hunt a channel list, the hit log"),
            ] {
                if big(ui, text, tip) {
                    self.s.workspace = ws;
                }
            }
            // the Android app has no SimTX (rusty_air_sdr_sdr::ANDROID_LEFT_OUT); the phone layout on a desktop has
            if !rusty_air_sdr_sdr::left_out("simtx") {
                ui.add_space(8.0);
                ui.label(RichText::new("SimTX game world").strong());
                self.simtx_phone(ui);
            }
            ui.add_space(8.0);
            ui.label(RichText::new("Windows").strong());
            // two to a row, so the Layout button stays on a short screen
            let half = |ui: &mut Ui, text: &str, tip: &str| ui.add_sized(vec2((w - 8.0) / 2.0, TOUCH_H), egui::Button::new(RichText::new(text).size(16.0))).on_hover_text(tip).clicked();
            ui.horizontal(|ui| {
                if half(ui, "Memory", "The memories (stored frequencies)") {
                    self.open_panel("store_memories");
                }
                if half(ui, "Satellite passes", "Pass schedule: arm passes, the receiver starts by itself at the rise") {
                    self.open_panel("geo_passes");
                }
            });
            if big(ui, "Open IQ file", "Play a recording") {
                self.open_file();
            }
            if big(ui, "Settings", "All the settings, with a search") {
                self.settings_window.open = true;
            }
            if big(ui, "About", "Version, licence and credits") {
                self.about_open = true;
            }
            ui.add_space(8.0);
            ui.label(RichText::new("Menus").strong());
            egui::ScrollArea::horizontal().id_salt("phone-menus").show(ui, |ui| self.menu(ui));
            ui.add_space(8.0);
            ui.label(RichText::new("Layout").strong());
            if big(ui, "Use the desktop layout", "The layout of a large screen. View > Phone layout brings this layout back.") {
                self.s.prefs.phone = crate::prefs::PhoneLayout::Off;
            }
            ui.add_space(8.0);
            ui.weak(rusty_air_sdr_core::ATTRIBUTION);
        });
    }

    /// The header of the spectrum in the phone layout: the centre, the
    /// tuning step buttons, the zoom buttons and the width of the view, and
    /// under them the switches of the desktop header (Identify all, Identify, Pick,
    /// the settings of the picture with Labels, Whole span, Follow calls),
    /// wrapped to the width of the screen.
    pub(super) fn phone_spectrum_header(&mut self, ui: &mut Ui, band: Band, vis: Band) {
        self.phone_header_steps(ui, band, vis);
        ui.horizontal_wrapped(|ui| {
            // finger-sized buttons: 34 points high, as the buttons of the row above
            ui.spacing_mut().button_padding = vec2(8.0, 8.0);
            ui.spacing_mut().interact_size.y = PHONE_HEADER_H;
            // Labels is in Display (a row less, so the spectrum keeps its height)
            self.scan_identify_buttons(ui);
            self.spectrum_settings_button(ui, "Display");
            self.whole_span_buttons(ui);
            if self.extras.sweep.is_some() {
                self.run_state_label(ui);
            }
        });
    }

    /// The first row of the phone header.
    fn phone_header_steps(&mut self, ui: &mut Ui, band: Band, vis: Band) {
        ui.horizontal(|ui| {
            let b = |ui: &mut Ui, text: &str, tip: &str| ui.add(egui::Button::new(text).min_size(vec2(40.0, 34.0))).on_hover_text(tip).clicked();
            if b(ui, "<", "One tuning step down") {
                self.tune_steps(-1);
            }
            if b(ui, ">", "One tuning step up") {
                self.tune_steps(1);
            }
            ui.separator();
            // no spectrum yet (stopped): nothing to zoom into
            let max = self.max_zoom();
            let z = |ui: &mut Ui, on: bool, text: &str, tip: &str| {
                ui.add_enabled(on, egui::Button::new(text).min_size(vec2(40.0, 34.0))).on_hover_text(tip).on_disabled_hover_text(ZOOM_OFF).clicked()
            };
            if z(ui, self.s.zoom > 1.0, "\u{2212}", "Zoom out") {
                self.s.zoom = (self.s.zoom / 2.0).max(1.0);
            }
            if z(ui, self.s.zoom < max, "+", "Zoom in") {
                self.s.zoom = (self.s.zoom * 2.0).min(max);
            }
            if ui.add_enabled(self.s.zoom > 1.0, egui::Button::new("All").min_size(vec2(40.0, 34.0))).on_hover_text("Show the whole band").clicked() {
                self.s.zoom = 1.0;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.weak(format!("BW {}", super::central::hz_text(vis.rate))).on_hover_text(format!("The radio's centre frequency is {}", format_freq(band.center)));
            });
        });
    }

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
        self.mobile.files_top = true;
    }

    /// The file list: the recordings of the files folder.
    fn file_list(&mut self, ctx: &egui::Context) {
        let Some((dir, files)) = &self.mobile.files else {
            return;
        };
        let (mut open, mut picked, mut again, mut pick) = (true, None, false, false);
        let error = &self.mobile.pick_error;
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
                let shared = crate::filedlg::shared_dir();
                ui.label(format!("Recordings in {}", shared.as_ref().unwrap_or(dir).display()));
                // Android shows an app only its own files in the shared folder, and after a reinstall none of the old ones
                ui.weak(if shared.is_some() { "Recordings from before a reinstall, from another app or from a computer are not in this list: pick them on the phone." } else { "Copy recordings to this folder with a file manager or from a computer." });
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
        if again {
            let dir = dir.clone();
            self.open_file_list(dir);
            let n = self.mobile.files.as_ref().map_or(0, |f| f.1.len());
            crate::notice::show(&self.egui_ctx, format!("{n} recordings in the folder"));
        }
        if let Some(p) = picked {
            self.mobile.files = None;
            self.use_file(&p);
            self.show_phone_tab(PhoneTab::Spectrum);
        } else if !open {
            self.mobile.files = None;
        }
    }
}
