// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The platform panels in the app: their engine taps, their windows, their
//! places in the main window, and what they ask the app to do.

use super::RustyAirSdrApp;
use crate::panels::{EngineHost, PanelCtx, Requests, Slot};
use egui::Ui;
use std::sync::Arc;

impl RustyAirSdrApp {
    /// Give each panel the new engine (its taps and the decode injector).
    pub(super) fn attach_panels(&mut self) {
        if !self.engine.is_ok() {
            return;
        }
        let injector = self.engine.decode_injector();
        let engine = &mut self.engine;
        let mut add = |t| engine.add_tap(t);
        let mut host = EngineHost { add: &mut add, injector };
        for p in &mut self.panels {
            p.attach(&mut host);
        }
    }

    /// The centre of the top bar, for the panels. A recording and the test signal cannot be retuned: their own centre, not
    /// the one kept for the radio, which the frequency on the screen does not use either.
    pub(super) fn panel_center(&self) -> rusty_air_sdr_core::Hz {
        if self.can_retune() { self.s.center } else { self.band().center }
    }

    /// Run the platform panels: `tick` for all, a window for each open one;
    /// then do what they asked for.
    pub(super) fn run_panels(&mut self, ctx: &egui::Context) {
        if self.panels.is_empty() {
            return;
        }
        let snap = Arc::clone(&self.snap);
        let mut req = Requests::default();
        let mut panels = std::mem::take(&mut self.panels);
        let identify = self.identify.take();
        let identify_all = std::mem::take(&mut self.identify_all);
        for (n, p) in panels.iter_mut().enumerate() {
            let mut cx = PanelCtx {
                snapshot: &snap,
                new_decodes: &self.frame_decodes,
                new_text: &self.frame_text,
                mode: self.s.mode,
                center: self.panel_center(),
                offset: self.s.offset,
                station: &self.s.station,
                identify,
                identify_all,
                whole_span: self.s.whole_span,
                follow_calls: self.follow_calls_here(),
                muted: self.s.muted,
                source: self.sent.source.as_ref(),
                new_memories: &self.memories_in,
                requests: &mut req,
            };
            p.main_sound(ctx, self.s.volume, &self.s.audio_device, snap.audio_fallback);
            p.tick(&mut cx);
            let id = p.id().to_owned();
            let mut open = self.open_set().contains(&id);
            // a panel on the page of the workspace tab has no window too
            if !open || !p.in_menu() || self.background || self.page_panels.contains(&p.id()) || self.is_docked(p.id()) {
                continue;
            }
            // with docking on, the window has a handle that docks it
            // (not a sheet of the phone layout: the phone has no dock space)
            let handle = !self.mobile.on && self.s.dock.on && self.s.workspace == crate::settings::Workspace::Rx;
            let window = egui::Window::new(p.title().to_owned())
                .id(egui::Id::unique(("platform-panel", p.id())))
                .open(&mut open)
                .default_size(p.window_size())
                .min_size(p.window_min_size())
                // below the top bar, beside the left panel (not over the Start
                // button); each window a step from the last, so none hides another
                .default_pos([380.0 + 28.0 * (n % 10) as f32, 150.0 + 28.0 * (n % 10) as f32])
                .resizable(true)
                // a window cannot go over the menu bar and the tab row
                .constrain_to(below(ctx.content_rect(), self.extras.panel_top));
            crate::widgets::sheet::sheet(ctx, window)
                .show(ctx, |ui| {
                    if handle {
                        super::docking::float_handle(ui, p.id());
                    }
                    p.ui(ui, &mut cx)
                });
            if !open {
                self.open_set_mut().remove(&id);
            }
        }
        self.panels = panels;
        self.page_panels_last = std::mem::take(&mut self.page_panels);
        self.memories_in = std::mem::take(&mut self.memories_next);
        // the decodes go to the panels once
        self.frame_decodes.clear();
        self.frame_text.clear();
        (self.extras.id_mark, self.extras.sweep) = (req.id_mark, req.sweep);
        self.apply_requests(req);
    }

    /// Let each panel draw its compact controls of `slot` (the left panel).
    /// Returns true when a panel drew something.
    pub(super) fn panel_slot(&mut self, ui: &mut Ui, slot: Slot) -> bool {
        let snap = Arc::clone(&self.snap);
        let mut req = Requests::default();
        let mut panels = std::mem::take(&mut self.panels);
        let mut drew = false;
        for p in &mut panels {
            let mut cx = PanelCtx {
                snapshot: &snap,
                new_decodes: &[],
                new_text: &[],
                mode: self.s.mode,
                center: self.panel_center(),
                offset: self.s.offset,
                station: &self.s.station,
                identify: None,
                identify_all: None,
                whole_span: self.s.whole_span,
                follow_calls: self.follow_calls_here(),
                muted: self.s.muted,
                source: self.sent.source.as_ref(),
                new_memories: &[],
                requests: &mut req,
            };
            drew |= p.slot_ui(slot, ui, &mut cx);
        }
        self.panels = panels;
        self.apply_requests(req);
        drew
    }

    /// Draw a panel (by id) on the page of a workspace tab: its part
    /// `section` when it has one, else its whole window contents. False
    /// when there is no such panel.
    pub(super) fn panel_page(&mut self, ui: &mut Ui, id: &'static str, section: Option<&str>) -> bool {
        let Some(i) = self.panels.iter().position(|p| p.id() == id) else {
            return false;
        };
        let snap = Arc::clone(&self.snap);
        let mut req = Requests::default();
        let mut panels = std::mem::take(&mut self.panels);
        {
            let p = &mut panels[i];
            let mut cx = PanelCtx {
                snapshot: &snap,
                new_decodes: &[],
                new_text: &[],
                mode: self.s.mode,
                center: self.panel_center(),
                offset: self.s.offset,
                station: &self.s.station,
                identify: None,
                source: self.sent.source.as_ref(),
                new_memories: &[],
                identify_all: None,
                whole_span: self.s.whole_span,
                follow_calls: self.follow_calls_here(),
                muted: self.s.muted,
                requests: &mut req,
            };
            ui.push_id(("page-panel", id, section), |ui| {
                if !section.is_some_and(|s| p.section_ui(s, ui, &mut cx)) {
                    p.ui(ui, &mut cx);
                }
            });
        }
        self.panels = panels;
        if !self.page_panels.contains(&id) {
            self.page_panels.push(id);
        }
        self.apply_requests(req);
        true
    }

    /// True while a panel records.
    pub(super) fn recording(&self) -> bool {
        self.panels.iter().any(|p| p.recording())
    }

    /// Open a platform panel's window (by id).
    pub(super) fn open_panel(&mut self, id: &str) {
        if self.panels.iter().any(|p| p.id() == id) {
            self.open_set_mut().insert(id.to_owned());
        }
    }

    /// Sharing can continue on a background receiver and with local audio muted.
    pub(crate) fn audio_stream_bar(&mut self, ui: &mut egui::Ui) {
        let phone = self.phone(ui.ctx());
        let Some((panel, count)) = self.panels.iter_mut().find_map(|p| p.audio_listeners().map(|n| (p, n))) else { return };
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        egui::Panel::bottom(egui::Id::unique(("audio-share", self.rx_id))).show(ui, |ui| {
            if phone {
                crate::widgets::phone_bar::touch_sized(ui);
            }
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("RX {} · Sharing audio", self.rx_id));
                ui.label(format!("{count} listening"));
                if ui.button("Stop sharing").clicked() {
                    panel.stop_all();
                }
            });
        });
    }

    /// The open panel windows of the layout on the screen. The phone has
    /// its own set (its sheets): a phone tab closes them, and that does not
    /// close the windows of the desktop layout (`Settings::open_panels`).
    pub(super) fn open_set(&self) -> &std::collections::BTreeSet<String> {
        if self.mobile.on { &self.mobile.sheets } else { &self.s.open_panels }
    }

    pub(super) fn open_set_mut(&mut self) -> &mut std::collections::BTreeSet<String> {
        if self.mobile.on { &mut self.mobile.sheets } else { &mut self.s.open_panels }
    }

    /// The star of the top bar: store the tuned frequency and mode in the
    /// memories, or remove them when they are there (the Memory panel does
    /// it in the next frame).
    pub(super) fn toggle_star(&mut self) {
        let (freq, mode) = (self.panel_center() + self.s.offset, self.s.mode);
        if !freq.is_finite() || freq <= 0.0 {
            return;
        }
        let info = rusty_air_sdr_modes::registry::info(mode);
        self.memories_next.push(crate::panels::NewMemory {
            freq_hz: freq,
            mode: mode.0.to_owned(),
            name: format!("{} {:.4} MHz", info.map_or(mode.0, |i| i.name), freq / 1e6),
            group: String::new(),
            bandwidth_hz: info.map_or(0.0, |i| i.bandwidth),
            toggle: true,
        });
        // lit at once; the panel confirms it in the next frame
        self.starred = !self.starred;
        self.egui_ctx.request_repaint();
    }

    /// Do what the panels asked for.
    pub(super) fn apply_requests(&mut self, req: Requests) {
        crate::panels::iq_request::post(req.record_iq);
        if let Some(on) = req.search_on {
            self.search_on = on;
        }
        for id in req.open {
            self.open_panel(id);
        }
        self.memories_next.extend(req.memories);
        if let Some(b) = req.starred {
            self.starred = b;
        }
        if req.pick_file {
            self.open_file();
        }
        if let Some(p) = req.open_file {
            // the same path as File > Open IQ file: rate and centre come from the
            // file (SigMF, WAV header or name) and the engine gets the file now
            self.use_file(std::path::Path::new(&p));
            if self.mobile.on {
                // the sheets cover what the file gives
                self.close_sheets();
                self.show_phone_tab(crate::widgets::phone_bar::PhoneTab::Spectrum);
            }
        }
        if req.start && !self.runs() {
            self.start();
        }
        if let Some(m) = req.mode
            && rusty_air_sdr_modes::registry::info(m).is_some()
            && m != self.s.mode
        {
            self.s.mode = m;
            self.mode_changed();
        }
        if let Some(c) = req.center {
            self.s.center = c;
        }
        if let Some(o) = req.offset {
            if req.follow && crate::panels::wide::follows_analogue(self.s.mode) {
                self.tune_to(self.panel_center() + o, false);
            } else {
                self.set_offset(o);
            }
        }
        if req.follow {
            let freq = self.panel_center() + self.s.offset;
            self.panels.iter_mut().for_each(|p| p.follower_moved(freq));
        }
        if let Some(st) = req.station {
            self.s.station = st;
        }
        if let Some(c) = req.converter {
            // the settings follow; sync sends the radio settings
            self.s.radio.converter = c;
        }
        for c in req.commands {
            use rusty_air_sdr_engine::Command;
            // the settings follow and sync sends the command (at most 5 a
            // second for the device), so the left panel shows what a panel set
            match c {
                Command::SetMute(m) => {
                    self.s.muted = m;
                    continue;
                }
                Command::SetSampleRate(r) => {
                    self.s.sample_rate = r.filter(|r| r.is_finite() && *r > 0.0);
                    continue;
                }
                Command::SetGainStage { key, value } => {
                    match value.filter(|v| v.is_finite()) {
                        Some(v) => {
                            // the first stage by hand keeps the others where they are
                            for st in self.snap.gain_stages.iter().filter(|st| !st.auto) {
                                self.s.stage_gains.entry(st.key.clone()).or_insert(st.value);
                            }
                            self.s.stage_gains.insert(key, v);
                        }
                        None => {
                            self.s.stage_gains.remove(&key);
                        }
                    }
                    continue;
                }
                _ => {}
            }
            self.send(c);
        }
    }
}

/// `rect` without the part above `top` (when that leaves a usable area).
pub(super) fn below(rect: egui::Rect, top: f32) -> egui::Rect {
    let mut r = rect;
    if top > r.top() && top < r.bottom() - 200.0 {
        r.min.y = top;
    }
    r
}
