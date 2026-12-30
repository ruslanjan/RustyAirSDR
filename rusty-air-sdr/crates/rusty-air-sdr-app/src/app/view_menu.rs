// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Menu items of the C++ app that are not about the spectrum: File > Start
//! receiver, View > Text, Time, Power, Reset view and Full screen, the
//! Help links, "Clear all", and the keys of these commands.

use super::RustyAirSdrApp;
use super::palette::PaletteUi;
use egui::{Key, KeyboardShortcut, Modifiers, RichText, Ui, ViewportCommand};

/// The sizes of View > Text.
pub(super) const TEXT_SIZES: &[(&str, f32)] = &[("Small", 0.85), ("Normal", 1.0), ("Large", 1.2), ("Larger", 1.4), ("Largest", 1.7)];

const KEY_FULL_SCREEN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F11);
const KEY_PALETTE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::K);
const KEY_START_STOP: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F5);
const KEY_MUTE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::M);
const KEY_RECORD: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::R);
const KEY_BOOKMARK: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::D);
const KEY_IDENTIFY: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::I);

/// State of these commands that is not saved.
#[derive(Default)]
pub(super) struct Extras {
    pub palette: PaletteUi,
    pub full_screen: bool,
    /// The top of the area where the panel windows can be (below the tabs).
    pub panel_top: f32,
    /// "Ask before RustyAirSDR closes": the question is open / the answer was yes.
    pub ask_quit: bool,
    /// "Reset this mode" asks: it would delete pictures of this mode.
    pub ask_reset: Option<rusty_air_sdr_core::ModeId>,
    /// The mode of the last run that is not in the mode list (`lost_mode`).
    pub lost_mode: Option<rusty_air_sdr_core::ModeId>,
    pub quit_ok: bool,
    pub lessons: super::lessons::LessonsUi,
    pub touch_applied: Option<(bool, bool)>,
    /// Last running radio's sample rate and filter-edge preference.
    pub seen_band: Option<(f64, bool)>,
    /// The Real | SimTX switch (`simtx`).
    pub simtx: super::simtx::SimTxState,
    /// The Band scan tab of DAB and DVB-T (`right.rs`).
    pub band_scan: crate::widgets::band_scan::BandScan,
    /// The signal selected in the identifier's results (RF Hz), marked on the spectrum.
    pub id_mark: Option<(f64, f64)>,
    /// The sweep of the Scan page while it retunes the radio.
    pub sweep: Option<crate::panels::SweepState>,
    /// The tabs of the right panel that each mode has shown (`right_tabs`).
    pub right_tabs: super::right::right_tabs::SeenOutputs,
    /// The edges of the channel that a pointer moves on the spectrum.
    pub edges: super::plot_mouse::edges::Edges,
}

/// A command that a menu, a key or the command palette can run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Cmd {
    StartStop,
    OpenFile,
    Settings,
    Station,
    FullScreen,
    ResetView,
    ClearAll,
    LeftPanel,
    RightPanel,
    Mute,
    Record,
    Bookmark,
    Identify,
    About,
    Quit,
}

impl Cmd {
    pub const ALL: [Cmd; 15] = [
        Cmd::StartStop,
        Cmd::OpenFile,
        Cmd::Settings,
        Cmd::Station,
        Cmd::FullScreen,
        Cmd::ResetView,
        Cmd::ClearAll,
        Cmd::LeftPanel,
        Cmd::RightPanel,
        Cmd::Mute,
        Cmd::Record,
        Cmd::Bookmark,
        Cmd::Identify,
        Cmd::About,
        Cmd::Quit,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Cmd::StartStop => "Start or stop the receiver",
            Cmd::OpenFile => "Open IQ file",
            Cmd::Settings => "Settings",
            Cmd::Station => "Station",
            Cmd::FullScreen => "Full screen",
            Cmd::ResetView => "Reset view",
            Cmd::ClearAll => "Clear all",
            Cmd::LeftPanel => "Show or hide the left panel",
            Cmd::RightPanel => "Show or hide the right panel",
            Cmd::Mute => "Mute or unmute",
            Cmd::Record => "Record audio or stop the recording",
            Cmd::Bookmark => "Keep this frequency (memory star)",
            Cmd::Identify => "Identify the tuned signal",
            Cmd::About => "About RustyAirSDR",
            Cmd::Quit => "Quit",
        }
    }

    /// The key of the command, if it has one (Settings > Keyboard and mouse lists them).
    pub fn key(self) -> Option<KeyboardShortcut> {
        match self {
            Cmd::StartStop => Some(KEY_START_STOP),
            Cmd::FullScreen => Some(KEY_FULL_SCREEN),
            Cmd::Mute => Some(KEY_MUTE),
            Cmd::Record => Some(KEY_RECORD),
            Cmd::Bookmark => Some(KEY_BOOKMARK),
            Cmd::Identify => Some(KEY_IDENTIFY),
            _ => None,
        }
    }
}

impl RustyAirSdrApp {
    pub(super) fn run_cmd(&mut self, ctx: &egui::Context, cmd: Cmd) {
        match cmd {
            Cmd::StartStop if self.runs() => self.stop(),
            Cmd::StartStop => self.start(),
            Cmd::OpenFile => self.open_file(),
            Cmd::Settings => self.settings_window.open = true,
            Cmd::Station => self.station_open = true,
            Cmd::FullScreen => {
                self.extras.full_screen = !self.extras.full_screen;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.extras.full_screen));
            }
            Cmd::ResetView => self.reset_view(),
            Cmd::ClearAll => self.clear_all(),
            Cmd::LeftPanel => self.s.show_left = !self.s.show_left,
            Cmd::RightPanel => self.s.show_decodes = !self.s.show_decodes,
            Cmd::Mute => self.s.muted = !self.s.muted,
            Cmd::Record => crate::panels::iq_request::post_audio_toggle(),
            Cmd::Bookmark => self.toggle_star(),
            // the identifier needs the samples of a running receiver
            Cmd::Identify if self.snap.running => self.ask_identify(crate::panels::IdentifyAsk::Tuned),
            Cmd::Identify => {}
            Cmd::About => self.about_open = true,
            Cmd::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }

    /// The default view: the two panels, the whole band, automatic levels.
    /// The radio, the mode and the frequency do not change.
    pub(super) fn reset_view(&mut self) {
        let d = crate::settings::Settings::default();
        let s = &mut self.s;
        (s.show_left, s.show_decodes, s.zoom, s.spec_frac) = (d.show_left, d.show_decodes, d.zoom, d.spec_frac);
        (s.auto_range, s.spec_min_db, s.spec_max_db, s.wf_min_db, s.wf_max_db) = (d.auto_range, d.spec_min_db, d.spec_max_db, d.wf_min_db, d.wf_max_db);
        (s.show_labels, s.ui_scale) = (d.show_labels, d.ui_scale);
        self.view_pan = 0.0;
        self.spectrum.reset_peak();
    }

    /// "Clear all" of the C++ top bar: the decodes, the text, the peak hold
    /// and the waterfall. Files and memories are not touched.
    pub(super) fn clear_all(&mut self) {
        self.decodes.clear_all();
        self.text.clear();
        self.decode_count.1 = 0;
        self.spectrum.reset_peak();
        self.waterfall.clear();
    }

    /// The keys of the commands (not while a text box has the keyboard for
    /// the plain keys).
    pub(super) fn shortcuts(&mut self, ctx: &egui::Context) {
        // on the air or armed, Escape stops the transmitter; the bar of the first does not show a held push-to-talk
        if self.transmitting().is_none() && self.panels.iter().all(|p| p.transmitting().is_none()) {
            crate::widgets::inline_list::escape(ctx);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&KEY_PALETTE)) {
            self.extras.palette.toggle();
        }
        for cmd in Cmd::ALL {
            if let Some(k) = cmd.key()
                && ctx.input_mut(|i| i.consume_shortcut(&k))
            {
                self.run_cmd(ctx, cmd);
            }
        }
        self.confirm_quit(ctx);
    }

    /// Settings > General > "Ask before RustyAirSDR closes"; always when something would be lost.
    fn confirm_quit(&mut self, ctx: &egui::Context) {
        let e = &mut self.extras;
        let close = ctx.input(|i| i.viewport().close_requested());
        let asked = !e.quit_ok && (e.ask_quit || close);
        let lost: Vec<String> = if asked { self.panels.iter().filter_map(|p| p.unsaved()).collect() } else { Vec::new() };
        if asked && (e.ask_quit || self.s.prefs.confirm_quit || !lost.is_empty()) {
            // also at each further press of the X: only the buttons answer
            if close {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
            e.ask_quit = true;
        }
        if !e.ask_quit {
            return;
        }
        egui::Window::new("Close RustyAirSDR?").id(egui::Id::unique("confirm-quit")).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_max_width((ctx.content_rect().width() - 40.0).min(420.0));
            for l in &lost {
                ui.label(l);
            }
            ui.label(if self.snap.running { "The receiver is running. Recordings stop when RustyAirSDR closes." } else { "Close the program?" });
            ui.horizontal(|ui| {
                if ui.button("Close RustyAirSDR").clicked() {
                    (e.quit_ok, e.ask_quit) = (true, false);
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                if ui.button("Cancel").clicked() {
                    e.ask_quit = false;
                }
            });
        });
    }

    /// Settings > Profiles.
    pub(super) fn open_profiles(&mut self) {
        self.settings_window.open = true;
        self.settings_window.search.clear();
        self.settings_window.cat = super::settings_window::Category::Profiles;
    }

    /// File > Start receiver / Stop receiver.
    pub(super) fn file_start_item(&mut self, ui: &mut Ui) {
        let label = if self.runs() { "Stop receiver" } else { "Start receiver" };
        if ui.add(egui::Button::new(label).shortcut_text(ui.ctx().format_shortcut(&KEY_START_STOP))).clicked() {
            ui.close();
            self.run_cmd(ui.ctx(), Cmd::StartStop);
        }
        ui.separator();
        // a page and not a submenu: a menu closes at the click into the name field
        if ui.button("Profiles…").on_hover_text("All the settings under a name: save, load, delete").clicked() {
            ui.close();
            self.open_profiles();
        }
        ui.checkbox(&mut self.s.prefs.streamer, "Streamer mode").on_hover_text("Hide the call sign, the position and file paths on the screen");
        ui.separator();
    }

    /// The items of the View menu after the theme.
    pub(super) fn view_items(&mut self, ui: &mut Ui) {
        ui.checkbox(&mut self.s.prefs.touch, "Touch interface").on_hover_text("Larger buttons, sliders and scroll bars, for a touch screen or a small screen");
        ui.menu_button("Phone layout", |ui| {
            for p in crate::prefs::PhoneLayout::ALL {
                ui.radio_value(&mut self.s.prefs.phone, p, p.name());
            }
        })
        .response
        .on_hover_text("One column with tabs at the bottom. Automatic: on a phone and in a narrow window.");
        ui.menu_button("Text", |ui| {
            for (name, scale) in TEXT_SIZES {
                ui.radio_value(&mut self.s.ui_scale, *scale, *name);
            }
        });
        ui.menu_button("Time", |ui| {
            let p = &mut self.s.prefs;
            ui.radio_value(&mut p.local_time, false, "UTC");
            ui.radio_value(&mut p.local_time, true, "Local time");
            ui.add_enabled_ui(p.local_time, |ui| {
                ui.horizontal(|ui| {
                    ui.label("UTC");
                    let mut hours = p.utc_offset_min as f32 / 60.0;
                    if ui.add(egui::DragValue::new(&mut hours).range(-14.0..=14.0).speed(0.25).fixed_decimals(2).suffix(" h")).changed() {
                        p.utc_offset_min = (hours * 4.0).round() as i32 * 15;
                    }
                });
            });
        });
        ui.menu_button("Power and system", |ui| {
            let p = &mut self.s.prefs;
            ui.checkbox(&mut p.low_power, "Low power").on_hover_text("The screen is drawn 10 times per second. The receiver does not change.");
            ui.checkbox(&mut p.save_power_hidden, "Reduce CPU when hidden").on_hover_text("The screen is drawn 2 times per second while the window is minimized or not in front.");
        });
        if ui.button("Reset view").on_hover_text("The two panels, the whole band and automatic levels").clicked() {
            ui.close();
            self.reset_view();
        }
        if ui.button("Clear all").on_hover_text("Clear the decodes, the text, the peak hold and the waterfall").clicked() {
            ui.close();
            self.clear_all();
        }
        if ui.button("Controls (keys and mouse)…").clicked() {
            ui.close();
            self.settings_window.open = true;
            self.settings_window.search.clear();
            self.settings_window.cat = super::settings_window::Category::Keyboard;
        }
        let mut full = self.extras.full_screen;
        if ui.add(egui::Button::selectable(full, "Full screen").shortcut_text(ui.ctx().format_shortcut(&KEY_FULL_SCREEN))).clicked() {
            ui.close();
            full = !full;
            self.run_cmd(ui.ctx(), Cmd::FullScreen);
        }
        let _ = full;
        ui.separator();
    }

    /// The items of the Help menu before About.
    pub(super) fn help_items(&mut self, ui: &mut Ui) {
        self.lessons_items(ui);
        if ui.add(egui::Button::new("Command palette…").shortcut_text(ui.ctx().format_shortcut(&KEY_PALETTE))).clicked() {
            ui.close();
            self.extras.palette.toggle();
        }
        ui.separator();
        ui.label(RichText::new(rusty_air_sdr_core::FORK_NAME).weak());
        ui.hyperlink_to("Documentation", format!("{}#readme", rusty_air_sdr_core::FORK_URL));
        ui.hyperlink_to("Troubleshooting", format!("{}/blob/main/rusty-air-sdr/docs/TROUBLESHOOTING.md", rusty_air_sdr_core::FORK_URL));
        ui.hyperlink_to("Report a problem", rusty_air_sdr_core::ISSUES_URL);
        ui.hyperlink_to("Discord", rusty_air_sdr_core::DISCORD_URL);
        ui.hyperlink_to("Releases", rusty_air_sdr_core::RELEASES_URL);
        ui.separator();
    }
}

impl RustyAirSdrApp {
    /// The spectrum and waterfall in the View menu: the way to their one
    /// place, Settings > Spectrum and waterfall.
    pub(super) fn display_items(&mut self, ui: &mut Ui) {
        if ui.button("Spectrum and waterfall…").on_hover_text("FFT size, colours, levels, averaging, waterfall speed: Settings > Spectrum and waterfall").clicked() {
            ui.close();
            self.open_display_settings();
        }
    }
}
