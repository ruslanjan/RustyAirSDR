// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The right panel: what the mode is, then a tab for each kind of result it gives (`right_tabs`), its reception and
//! its settings. The mode's main tab opens when the mode is picked.

use crate::widgets::rx_state::RxState;
use super::RustyAirSdrApp;
use crate::widgets::band_scan::{self, Action, Input, UiAction};
use crate::widgets::images::finished;
use crate::widgets::outputs::tables_csv;
use crate::widgets::receiver::{self, ReceiverCtx};
use rusty_air_sdr_core::TableOut;
use rusty_air_sdr_core::quality::QUALITY_KEY;
use egui::{RichText, Ui};
use rusty_air_sdr_modes::{outputs::Outputs, registry};
use std::sync::Arc;

#[path = "right_tabs.rs"]
pub(super) mod right_tabs;

/// The tabs of the right panel, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Tab {
    /// The aircraft of the aviation modes: table and map.
    Aircraft,
    /// DAB and DVB-T: step through the channels of a band and list the multiplexes.
    BandScan,
    Calls,
    Decodes,
    Text,
    Images,
    Tables,
    /// How good the reception is, and why.
    Reception,
    /// The settings of the mode.
    #[default]
    Params,
}

/// Settings shown in the Simple view.
pub const SIMPLE_PARAMS: usize = 6;

impl RustyAirSdrApp {
    /// Forget the settings the user changed for the mode and build its
    /// receiver again.
    pub(super) fn reset_mode(&mut self) {
        self.s.params.remove(self.s.mode.0);
        let pictures = self.snap.mode == Some(self.s.mode) && finished(&self.snap.images) > 0;
        crate::notice::show(
            &self.egui_ctx,
            match (pictures, self.keeps_pictures()) {
                (false, _) => "The settings of this mode are back to their defaults.",
                (true, true) => "The settings of this mode are back to their defaults. The Images tab starts empty; the finished pictures are in Data > Images.",
                (true, false) => "The settings of this mode are back to their defaults. The Images tab starts empty.",
            },
        );
        self.sent.mode = None; // sync sends SetMode again: a new receiver
        self.params = Default::default();
        self.text.clear();
    }

    /// Data > Images keeps the finished pictures (its switch).
    fn keeps_pictures(&self) -> bool {
        let saved = self.panels.iter().find(|p| p.id() == "store_gallery").and_then(|p| p.save());
        saved.and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).and_then(|v| v["collect"].as_bool()).unwrap_or(true)
    }

    /// `--show <tab>:<mode>` (for screenshots): open that tab of the right panel in that mode. The tabs: settings,
    /// calls, reception, decodes, text, images, tables, aircraft, bandscan, main (the mode's main tab); and
    /// aircraft-window.
    pub(super) fn show_tab(&mut self, show: Option<&str>) {
        let Some((tab, mode)) = show.and_then(|s| s.split_once(':')) else {
            return;
        };
        self.tab = match tab {
            "settings" => Tab::Params,
            "calls" => Tab::Calls,
            "reception" | "receiver" => Tab::Reception,
            "decodes" => Tab::Decodes,
            "text" => Tab::Text,
            "images" => Tab::Images,
            "tables" => Tab::Tables,
            "main" => registry::lookup(mode).map_or(Tab::Decodes, |d| right_tabs::main_tab(d.info.id)),
            "aircraft" => Tab::Aircraft,
            "bandscan" => Tab::BandScan,
            "aircraft-window" => {
                self.aircraft.popped = true;
                Tab::Aircraft
            }
            _ => return,
        };
        // on a phone the right panel is the Results tab
        self.mobile.tab = crate::widgets::phone_bar::PhoneTab::Results;
        if let Some(def) = registry::lookup(mode) {
            self.s.mode = def.info.id;
            self.s.center = def.info.default_frequency;
            self.s.simple = false;
        }
    }

    /// Save the tables (CSV) to a file.
    fn save_tables(&mut self) {
        let tables: Vec<Arc<TableOut>> = self.snap.tables.iter().filter(|t| t.key != QUALITY_KEY).cloned().collect();
        let Some(path) = crate::filedlg::FileDialog::new()
            .set_title("Save the tables")
            .set_file_name(format!("rusty-air-sdr-{}-tables.csv", self.s.mode))
            .add_filter("CSV", &["csv"])
            .save_file()
        else {
            return;
        };
        self.save_message = Some(match crate::filedlg::written(&path, std::fs::write(&path, tables_csv(&tables))) {
            Ok(()) => (format!("Saved {} tables to {}", tables.len(), path.display()), false),
            Err(e) => (format!("Save failed: {e}"), true),
        });
    }

    /// The Aircraft tab in a window of its own ("Own window").
    pub(super) fn aircraft_window(&mut self, ctx: &egui::Context) {
        if !self.aircraft.popped {
            return;
        }
        let mut open = true;
        let empty = self.empty_text(Tab::Aircraft, self.snap.mode.unwrap_or(self.s.mode));
        let station = self.s.station.position;
        egui::Window::new("Aircraft").open(&mut open).default_size([1000.0, 700.0]).resizable(true).show(ctx, |ui| {
            self.aircraft.ui(ui, &mut self.s.aircraft, station, true, &empty);
        });
        if empty.start.get() {
            self.start_again();
        }
        if std::mem::take(&mut self.aircraft.want_station) {
            self.station_open = true;
        }
        if !open {
            self.aircraft.popped = false;
        }
    }

    pub(super) fn right_panel(&mut self, ui: &mut Ui) {
        let snap = Arc::clone(&self.snap);
        self.stopped_plugin_line(ui);
        // the engine takes a mode that was picked while a radio opens only when it is open
        let mode = snap.mode.filter(|_| !snap.starting).unwrap_or(self.s.mode);
        // a phone on its side has no height for it: the mode is in the top bar
        let low = self.mobile.on && ui.available_height() < 400.0;
        if let Some(info) = registry::info(mode).filter(|_| !low) {
            ui.label(RichText::new(info.name).strong()).on_hover_text(format!("id: {}", info.id));
            ui.add(egui::Label::new(RichText::new(info.blurb).weak().small()).wrap());
        }
        // the quality table belongs to the Reception tab, not to the tables
        let quality = if snap.mode == Some(mode) { receiver::quality_of(&snap.tables) } else { None };
        let tables: Vec<Arc<TableOut>> = snap.tables.iter().filter(|t| t.key != QUALITY_KEY).cloned().collect();
        let voice = receiver::voice_codec(mode).is_some() || quality.is_some();
        if voice {
            self.calls.tick(std::time::SystemTime::now());
            let enc = self.calls.active_encrypted().map(|c| c.name());
            receiver::badges(ui, mode, enc.as_deref());
        }
        ui.separator();

        let here = snap.mode == Some(mode);
        let now = Outputs {
            decodes: self.decodes.log.count_in(mode) > 0,
            calls: self.calls.calls().any(|c| c.heard_in == mode),
            text: !self.text.is_empty(),
            images: here && !snap.images.is_empty(),
            tables: here && !tables.is_empty(),
        };
        let has = self.extras.right_tabs.tabs(mode, now);
        self.decodes.show_mode(mode);
        self.calls.show_mode(mode);
        let scan = band_scan::supports(mode.0);
        let shown = right_tabs::shown(mode, has);
        // a mode that the app itself changed to (a followed call) may not have the user's tab: that tab comes back
        // with the mode that has it
        let mut tab = if shown.contains(&self.tab) { self.tab } else { right_tabs::main_tab(mode) };
        let name = |t: Tab, app: &mut Self| {
            let count = |n: usize| if n > 0 { format!(" ({n})") } else { String::new() };
            match t {
                Tab::Aircraft => format!("Aircraft{}", count(app.aircraft.store.len())),
                Tab::BandScan => {
                    let n = {
                        let source = source_key(&app.s.source);
                        app.extras.band_scan.results(mode.0, &source)
                    }.map_or(0, <[_]>::len);
                    format!("Band scan{}{}", count(n), if app.extras.band_scan.running() { " *" } else { "" })
                }
                Tab::Calls => format!("Calls{}", count(app.calls.count())),
                Tab::Decodes => format!("Decodes{}", count(app.decodes.count())),
                Tab::Text => "Text".to_owned(),
                Tab::Images => format!("Images{}", count(if here { snap.images.len() } else { 0 })),
                Tab::Tables => format!("Tables{}", count(if here { tables.len() } else { 0 })),
                Tab::Reception => "Reception".to_owned(),
                Tab::Params => "Settings".to_owned(),
            }
        };
        ui.horizontal_wrapped(|ui| {
            for t in shown {
                let on = tab == t;
                if ui.selectable_label(on, name(t, self)).on_hover_text(t.tip()).clicked() {
                    (self.tab, tab) = (t, t);
                }
            }
            let old = match tab {
                Tab::Tables => now.tables,
                Tab::Images => here && finished(&snap.images) < snap.images.len(),
                Tab::Aircraft => !self.aircraft.store.is_empty(),
                _ => false,
            };
            if old {
                self.empty_text(tab, mode).show_old_short(ui);
            }
        });
        if tab == Tab::Tables
            && let Some((m, err)) = &self.save_message
        {
            ui.colored_label(if *err { ui.visuals().error_fg_color } else { ui.visuals().weak_text_color() }, m);
        }
        if tab != Tab::Tables {
            self.save_message = None;
        }
        ui.separator();
        let empty = self.empty_text(tab, mode);
        match tab {
            Tab::Decodes => {
                if self.mobile.on {
                    crate::widgets::phone_bar::touch_sized(ui);
                }
                self.decodes.ui(ui, &empty);
                if std::mem::take(&mut self.decodes.open_history) {
                    self.open_panel("store_history");
                }
            }
            Tab::Params => {
                let params: &[_] = if snap.mode.is_none_or(|m| m == mode) { &snap.params } else { &[] };
                // On phones the spectrum is on a different tab. Keep the
                // filter edges and width visible beside the tuning controls.
                if self.mobile.on && params.iter().any(|p| crate::format::filter_control(&p.key)) {
                    let (lo, hi) = self.channel_band();
                    ui.monospace(format!("Filter {:.0} Hz   {lo:+.0} to {hi:+.0} Hz", hi - lo));
                }
                if scan
                    && ui
                        .add(egui::Button::new("Band scan: find multiplexes…").min_size(egui::vec2(0.0, if self.mobile.on { 44.0 } else { 0.0 })))
                        .on_hover_text("Open the Band scan tab")
                        .clicked()
                {
                    self.tab = Tab::BandScan;
                }
                ui.horizontal_wrapped(|ui| {
                    // Simple / Advanced: only where the choice changes what is shown
                    if params.len() > SIMPLE_PARAMS {
                        if ui.selectable_label(self.s.simple, "Simple").on_hover_text("Show only the main settings").clicked() {
                            self.s.simple = true;
                        }
                        if ui.selectable_label(!self.s.simple, "Advanced").on_hover_text("Show all the settings of the mode").clicked() {
                            self.s.simple = false;
                        }
                    }
                    if ui
                        .button("Reset this mode")
                        .on_hover_text("Put the settings of this mode back to their defaults and start its receiver again")
                        .clicked()
                    {
                        // pictures that are kept nowhere else cannot come back
                        if here && finished(&snap.images) > 0 && !self.keeps_pictures() {
                            self.extras.ask_reset = Some(mode);
                        } else {
                            self.reset_mode();
                        }
                    }
                });
                if self.extras.ask_reset == Some(mode) {
                    ui.horizontal_wrapped(|ui| {
                        let pictures = match finished(&snap.images) {
                            1 => "picture of its Images tab? It is".to_owned(),
                            n => format!("{n} pictures of its Images tab? They are"),
                        };
                        ui.label(format!("Reset {} and delete the {pictures} not kept in Data > Images.", registry::name(mode)));
                        if ui.button("Cancel").clicked() {
                            self.extras.ask_reset = None;
                        }
                        if ui.button("Reset").clicked() {
                            self.extras.ask_reset = None;
                            self.reset_mode();
                        }
                    });
                }
                let limit = self.s.simple.then_some(SIMPLE_PARAMS);
                let known = here && snap.running && !snap.starting && !snap.failed;
                if params.is_empty() && !known {
                    // the engine reports the settings of a receiver it has built
                    empty.show(ui);
                } else if empty.rx == RxState::Error {
                    empty.show_why(ui);
                }
                for (k, v) in self.params.ui(ui, mode, params, known, limit) {
                    self.set_param(k, v);
                }
            }
            Tab::Text => self.text.ui(ui, &empty),
            Tab::Images => {
                if self.mobile.on {
                    crate::widgets::phone_bar::touch_sized(ui);
                }
                let kept = self.keeps_pictures();
                self.images.ui(ui, if here { &snap.images } else { &[] }, kept, &empty);
                if std::mem::take(&mut self.images.open_kept) {
                    self.open_panel("store_gallery");
                }
            }
            Tab::Tables => {
                if self.tables.ui(ui, if here { &tables } else { &[] }, &empty) {
                    self.save_tables();
                }
            }
            Tab::Aircraft => {
                let station = self.s.station.position;
                self.aircraft.phone = self.mobile.on;
                self.aircraft.ui(ui, &mut self.s.aircraft, station, false, &empty);
                if std::mem::take(&mut self.aircraft.want_station) {
                    self.station_open = true;
                }
            }
            Tab::BandScan => {
                self.extras.band_scan.phone = self.mobile.on;
                let can = (!self.can_retune()).then_some("A file or the test signal cannot be retuned: open a radio");
                let source = source_key(&self.s.source);
                if let Some(a) = self.extras.band_scan.ui(ui, mode.0, &source, can) {
                    self.band_scan_action(a);
                }
            }
            Tab::Calls => {
                let caps = crate::widgets::calls::ListenCaps::from_params(snap.mode.filter(|_| snap.running), &snap.params);
                if self.mobile.on {
                    crate::widgets::phone_bar::touch_sized(ui);
                }
                self.calls.ui(ui, &caps, &empty);
            }
            Tab::Reception => {
                if matches!(empty.rx, RxState::Stopped | RxState::Starting | RxState::EndOfFile | RxState::Error) {
                    empty.show_why(ui);
                    ui.separator();
                } else {
                    crate::widgets::margin::section(ui, crate::widgets::margin::shown(&snap), mode);
                }
                let band = self.band();
                let (lo, hi) = self.channel_band();
                // the dial of a sideband mode belongs to its channel: the edge of the signal is there
                let (from, to) = (lo.min(0.0), hi.max(0.0));
                let cx = ReceiverCtx {
                    spectrum: &snap.spectrum,
                    seq: snap.spectrum_seq,
                    center: band.center,
                    rate: band.rate,
                    channel: band.center + self.s.offset + 0.5 * (from + to),
                    channel_width: to - from,
                    running: snap.running && !snap.starting && !snap.failed,
                    state: empty.rx,
                    status: &snap.receiver_status,
                    decodes: self.decodes_shown(),
                    quality,
                };
                if let Some(f) = self.receiver.ui(ui, &cx) {
                    // the carrier comes into the middle of the channel: on a sideband that is beside the dial
                    self.set_offset(f - band.center - 0.5 * (lo + hi));
                }
            }
        }
        if empty.start.get() {
            self.start_again();
        }
        // the Calls tab's Listen / Hold picks (and the end of a Listen, which comes on any tab)
        for p in self.calls.take_params() {
            if p.save {
                self.set_param(p.key, p.value);
            } else {
                self.send(rusty_air_sdr_engine::Command::SetParam { key: p.key, value: p.value });
            }
        }
    }
}

impl RustyAirSdrApp {
    /// A tap in the Band scan tab.
    fn band_scan_action(&mut self, a: UiAction) {
        match a {
            UiAction::Start => {
                let mode = self.s.mode.0;
                let scan = &mut self.extras.band_scan;
                let pick = scan.band;
                let width = scan.bands(mode).get(pick).map_or(0.0, |b| b.width_hz);
                if mode == "dvb" && [6e6, 7e6, 8e6].contains(&width) {
                    // the DVB receiver takes the channel width from its setting
                    self.set_param("bandwidth".into(), format!("{} MHz", (width / 1e6).round()));
                }
                let (source, tuning) = (source_key(&self.s.source), (self.s.center, self.s.offset));
                let a = self.extras.band_scan.start(mode, &source, tuning, band_scan::clock());
                if !self.runs() {
                    self.start();
                }
                self.band_scan_tune(a);
            }
            UiAction::Stop => {
                let a = self.extras.band_scan.stop("Stopped.");
                self.band_scan_tune(a);
            }
            UiAction::Tune(hz) => self.band_scan_tune(Some(Action::Tune(hz))),
            UiAction::Play(hz, id) => {
                self.band_scan_tune(Some(Action::Tune(hz)));
                self.set_param("service".into(), id);
            }
        }
    }

    /// The radio goes to the channel (centre on it, no offset), or back to the tuning of before the scan.
    fn band_scan_tune(&mut self, a: Option<Action>) {
        let (center, offset) = match a {
            Some(Action::Tune(hz) | Action::Done(hz)) => (hz, 0.0),
            Some(Action::Restore { center, offset }) => (center, offset),
            None => return,
        };
        if center.is_finite() && center > 0.0 && offset.is_finite() && self.can_retune() {
            self.s.center = center;
            self.s.offset = offset;
        }
    }

    /// One frame of a running band scan (from `poll`, on any tab).
    pub(super) fn band_scan_tick(&mut self, decodes: &[rusty_air_sdr_core::Decode]) {
        if !self.extras.band_scan.running() {
            return;
        }
        let snap = Arc::clone(&self.snap);
        let source = source_key(&self.s.source);
        let inp = Input {
            mode: snap.mode.map_or("", |m| m.0),
            source: &source,
            running: snap.running,
            center: snap.center,
            offset: snap.offset,
            want_center: self.s.center,
            want_offset: self.s.offset,
            status: &snap.receiver_status,
            decodes,
            now: band_scan::clock(),
        };
        let a = self.extras.band_scan.step(&inp);
        self.band_scan_tune(a);
        // the next frame comes without a mouse move
        self.poke();
    }
}

/// The radio of the source form, for the Band scan's [`band_scan::Scope`]: its kind and the fields that pick the
/// device (not the driver of the same dongle, nor the saved servers).
fn source_key(f: &crate::settings::SourceForm) -> String {
    format!(
        "{:?}|{}:{}|{}|{}|{}",
        f.kind, f.rtl_host, f.rtl_port, f.rtl_usb_index, f.device_driver, f.device_args
    )
}
