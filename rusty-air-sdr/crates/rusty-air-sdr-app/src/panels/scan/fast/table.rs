// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The channel list of the Sweep range tab: one row per channel, in the
//! order of the frequency, with Name, Tune, Save, Lock, Prio and x. A click
//! selects a row (it does not tune); the selected row's detail is above the
//! list. A narrow window (the phone) gets a compact list of finger-sized rows.

use super::FastPanel;
use super::hitmode::Source;
use super::controls::AMBER;
use super::extras::Naming;
use crate::panels::PanelCtx;
use egui::{Color32, RichText, Ui};
use rusty_air_sdr_scan::fastscan::{ChannelInfo, FastScanCmd};

/// The headers of the list.
pub(in crate::panels::scan) const HEADERS: [&str; 13] =
    ["MHz", "Type", "Mode", "Seen", "BW kHz", "Peak dBFS", "SNR dB", "Best", "First seen", "Last seen", "Hits", "State", ""];

/// Unix seconds as "HH:MM:SS" UTC.
fn hms(t: f64) -> String {
    super::super::clock(t)
}

/// The rows that the list shows, in the order of the frequency. The order
/// does not depend on "active", so a row stays at its place when the sweep
/// stops and a click goes to the row that the user sees.
pub(in crate::panels::scan) fn rows(channels: &[ChannelInfo], reliable_only: bool) -> Vec<&ChannelInfo> {
    let mut v: Vec<&ChannelInfo> = channels.iter().filter(|c| !reliable_only || c.reliable()).collect();
    v.sort_by(|a, b| a.hit.freq_hz.total_cmp(&b.hit.freq_hz).then(a.hit.id.cmp(&b.hit.id)));
    v
}

/// The phone layout (the windows are sheets there).
pub(super) fn phone(ui: &Ui) -> bool {
    crate::widgets::sheet::area(ui.ctx()).is_some()
}

/// What a button of a row asks for.
#[derive(Clone, Copy)]
enum Act {
    Tune,
    Save,
    Lock,
    Prio,
    Remove,
    Name,
}

/// Below this width the list is compact (the phone).
const NARROW: f32 = 600.0;
/// The height of a row of the compact list (a finger).
const ROW_H: f32 = 40.0;

impl FastPanel {
    /// The Type text of a channel: its type, the name the sweep found and
    /// the state of the naming.
    fn type_of(&self, c: &ChannelInfo) -> String {
        let label = self.extras.label(c.hit.id);
        let mut ty = match label.filter(|l| !l.name.is_empty()) {
            Some(l) => format!("{}: {}", c.type_text(), l.name),
            None if label.is_some() => format!("Unknown ({})", c.type_text()),
            None => c.type_text().to_string(),
        };
        match self.extras.naming(c.hit.id) {
            Some(Naming::Waiting) => ty.push_str(" (naming...)"),
            Some(Naming::Again) => ty.push_str(" (to name)"),
            Some(Naming::Missed(_)) => ty.push_str(" (not named)"),
            _ => {}
        }
        ty
    }

    /// Amber: not confirmed, or not named this time.
    fn amber(&self, c: &ChannelInfo) -> bool {
        !c.reliable() || matches!(self.extras.naming(c.hit.id), Some(Naming::Missed(_)))
    }

    /// The one mode of Tune, Save, the hunt list and the log, where it comes from, and why.
    fn mode_text(&self, c: &ChannelInfo) -> (String, String) {
        let m = self.mode_at(Some(c.hit.id), c.hit.freq_hz, &c.hint);
        let name = rusty_air_sdr_modes::registry::lookup(m.id).map_or(m.id, |d| d.info.name);
        let text = match m.source {
            Source::Memory => format!("{name} (memory)"),
            Source::Identified => format!("{name} (identified)"),
            Source::Guess => format!("{name} (guess)"),
        };
        (text, format!("{}\nTune, Save, the hunt list and the Log tab all use this mode. Store a memory on this frequency to choose another.", m.why))
    }

    /// "Name" (name again) is offered for an active channel that was named or missed.
    fn can_name_again(&self, c: &ChannelInfo) -> bool {
        self.snap.running && self.saved.identify && c.hit.active && matches!(self.extras.naming(c.hit.id), Some(Naming::Done(_) | Naming::Missed(_)))
    }

    pub(super) fn table_ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        let channels = self.snap.channels.clone();
        let rows = rows(&channels, self.saved.reliable_only);
        let hidden = if self.saved.reliable_only { channels.len() - rows.len() } else { 0 };
        let narrow = phone(ui) || ui.available_width() < NARROW;
        let mut unlock = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Channels ({})", rows.len()));
            if hidden > 0 {
                ui.label(RichText::new(format!("{hidden} hidden: not confirmed, spurs or images")).color(AMBER));
                if ui.small_button("Show all").on_hover_text("Untick \"confirmed channels only\": every raw hit, flagged").clicked() {
                    self.saved.reliable_only = false;
                }
            } else if !self.saved.reliable_only
                && channels.iter().any(|c| !c.reliable())
                && ui.small_button("Confirmed only").on_hover_text("Hide the hits seen in one sweep only, spurs and images").clicked()
            {
                self.saved.reliable_only = true;
            }
            ui.label(RichText::new("locked:").weak());
            if self.snap.locked.is_empty() {
                ui.label(RichText::new("-").weak());
            }
            for f in &self.snap.locked {
                if ui.small_button(format!("{:.4} x", f / 1e6)).on_hover_text("Unlock").clicked() {
                    unlock = Some(*f);
                }
            }
            if !self.snap.priority.is_empty() {
                ui.label(RichText::new(format!("priority: {}", self.snap.priority.iter().map(|f| format!("{:.4}", f / 1e6)).collect::<Vec<_>>().join(", "))).weak());
            }
        });
        if let Some(f) = unlock {
            self.command(FastScanCmd::Unlock(f));
        }
        let (waiting, dropped) = (self.extras.waiting(), self.extras.dropped);
        if waiting > 0 || dropped > 0 {
            let mut t = format!("Naming signals: {waiting} waiting");
            if dropped > 0 {
                t.push_str(&format!(", {dropped} dropped (queue full): \"Name\" tries again"));
            }
            ui.label(RichText::new(t).weak());
        }
        let mut act: Option<(Act, u64)> = None;
        // the detail of the selected row, then the list (the phone: the detail is in reach)
        let sel = self.selected.and_then(|id| channels.iter().find(|c| c.hit.id == id));
        if let Some(c) = sel {
            if let Some(a) = self.detail_ui(ui, c, narrow) {
                act = Some((a, c.hit.id));
            }
            ui.separator();
        }
        let empty = if hidden > 0 { "No confirmed channels yet." } else { "No channels yet." };
        if narrow {
            // the phone: the page scrolls; no sideways scrolling, the rows fit the width
            if let Some(a) = self.compact_rows(ui, &rows) {
                act = Some(a);
            }
            if rows.is_empty() {
                ui.label(RichText::new(empty).weak());
            }
        } else {
            egui::ScrollArea::both().id_salt("fs-table").auto_shrink([false, false]).show(ui, |ui| {
                act = self.grid_rows(ui, &rows);
                if rows.is_empty() {
                    ui.label(RichText::new(empty).weak());
                }
            });
        }
        let Some((a, id)) = act else { return };
        let Some(c) = channels.iter().find(|c| c.hit.id == id) else { return };
        let h = c.hit;
        match a {
            Act::Tune => self.tune(cx, h.freq_hz, &c.hint, Some(h.id)),
            Act::Save => self.save_hit(cx, &h, &c.hint),
            Act::Lock => self.command(FastScanCmd::Lock(h.id)),
            Act::Prio if h.priority => {
                let f = self.snap.priority.iter().copied().min_by(|a, b| (a - h.freq_hz).abs().total_cmp(&(b - h.freq_hz).abs())).unwrap_or(h.freq_hz);
                self.command(FastScanCmd::Unprio(f));
            }
            Act::Prio => self.command(FastScanCmd::Prio(h.id)),
            Act::Remove => {
                if self.selected == Some(h.id) {
                    self.selected = None;
                }
                self.command(FastScanCmd::Remove(h.id))
            }
            Act::Name => {
                self.extras.again(h.id);
                self.command(FastScanCmd::Identify(h.id));
            }
        }
    }

    /// The list of a wide window: every column, a click on the frequency
    /// or the type selects the row (it does not tune), Tune tunes.
    fn grid_rows(&mut self, ui: &mut Ui, rows: &[&ChannelInfo]) -> Option<(Act, u64)> {
        let mut act = None;
        egui::Grid::new("fs-channels").striped(true).num_columns(HEADERS.len()).spacing([14.0, 3.0]).show(ui, |ui| {
            for h in HEADERS {
                ui.label(RichText::new(h).strong());
            }
            ui.end_row();
            for c in rows {
                let h = &c.hit;
                let sel = self.selected == Some(h.id);
                let hint = "Select: the detail is above (it does not tune)";
                if ui.selectable_label(sel, format!("{:.4}", h.freq_hz / 1e6)).on_hover_text(hint).clicked() {
                    self.selected = Some(h.id);
                }
                // "Name" sits beside the type
                ui.horizontal(|ui| {
                    let ty = RichText::new(self.type_of(c));
                    let ty = if self.amber(c) { ty.color(AMBER) } else { ty };
                    let r = ui.selectable_label(sel, ty);
                    let r = match self.extras.naming(h.id) {
                        Some(Naming::Done(l)) => r.on_hover_text(&l.headline),
                        Some(Naming::Missed(why)) => r.on_hover_text(why),
                        _ => r.on_hover_text(hint),
                    };
                    if r.clicked() {
                        self.selected = Some(h.id);
                    }
                    if self.can_name_again(c) && ui.small_button("Name").on_hover_text(NAME_HELP).clicked() {
                        act = Some((Act::Name, h.id));
                    }
                });
                let (mode, why) = self.mode_text(c);
                ui.label(mode).on_hover_text(why);
                ui.label(format!("{} sweeps, {:.0}%", c.sweeps, c.presence * 100.0));
                ui.label(format!("{:.1}", h.bw_hz / 1e3));
                ui.label(format!("{:.1}", h.peak_db));
                ui.label(format!("{:.1}", h.snr_db));
                ui.label(format!("{:.1}", h.max_snr_db));
                ui.label(hms(h.first_seen));
                ui.label(hms(h.last_seen));
                ui.label(h.count.to_string());
                if h.active {
                    ui.colored_label(Color32::from_rgb(90, 220, 110), "active");
                } else {
                    ui.label(RichText::new("idle").weak());
                }
                ui.horizontal(|ui| {
                    if let Some(a) = row_buttons(ui, h.priority, true) {
                        act = Some((a, h.id));
                    }
                });
                ui.end_row();
            }
        });
        act
    }

    /// The list of a narrow window (the phone): one finger-sized row per
    /// channel with its frequency, type and SNR; a tap selects it. "Name"
    /// is beside its row, finger sized.
    fn compact_rows(&mut self, ui: &mut Ui, rows: &[&ChannelInfo]) -> Option<(Act, u64)> {
        let mut act = None;
        let full = ui.available_width();
        for c in rows {
            let h = &c.hit;
            let name = self.can_name_again(c);
            // room for "Name" beside the row
            let w = if name { full - 80.0 } else { full };
            let text = RichText::new(format!("{:.4}  {}  {:.0} dB{}", h.freq_hz / 1e6, self.type_of(c), h.snr_db, if h.active { "  active" } else { "" }));
            let text = if self.amber(c) { text.color(AMBER) } else { text };
            ui.horizontal(|ui| {
                let b = egui::Button::selectable(self.selected == Some(h.id), text).min_size(egui::vec2(w.max(120.0), ROW_H));
                if ui.add(b).on_hover_text("Tap: the detail and its buttons are above").clicked() {
                    self.selected = Some(h.id);
                }
                if name && ui.add(egui::Button::new("Name").min_size(egui::vec2(64.0, crate::widgets::phone_bar::TOUCH_H))).on_hover_text(NAME_HELP).clicked() {
                    act = Some((Act::Name, h.id));
                }
            });
        }
        act
    }

    /// The selected channel: what it is, its mode, its numbers and its buttons.
    fn detail_ui(&mut self, ui: &mut Ui, c: &ChannelInfo, narrow: bool) -> Option<Act> {
        let h = &c.hit;
        if narrow {
            ui.spacing_mut().button_padding = egui::vec2(10.0, 8.0);
            ui.spacing_mut().interact_size.y = 34.0;
        }
        let mut act = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{:.4} MHz", h.freq_hz / 1e6));
            let ty = RichText::new(self.type_of(c));
            ui.label(if self.amber(c) { ty.color(AMBER) } else { ty });
            if ui.small_button("x").on_hover_text("Close the detail").clicked() {
                self.selected = None;
            }
        });
        match self.extras.naming(h.id) {
            Some(Naming::Done(l)) => {
                ui.label(RichText::new(&l.headline).weak());
            }
            Some(Naming::Missed(why)) => {
                ui.label(RichText::new(format!("Not named: {why}")).color(AMBER));
            }
            _ => {}
        }
        let (mode, why) = self.mode_text(c);
        ui.label(format!("Mode: {mode}")).on_hover_text(why);
        ui.label(RichText::new(format!(
            "{:.1} kHz wide, peak {:.1} dBFS, SNR {:.1} dB (best {:.1}), seen in {} sweeps ({:.0}%), {} hits, {} to {}{}",
            h.bw_hz / 1e3,
            h.peak_db,
            h.snr_db,
            h.max_snr_db,
            c.sweeps,
            c.presence * 100.0,
            h.count,
            hms(h.first_seen),
            hms(h.last_seen),
            if h.active { ", active now" } else { "" }
        ))
        .weak());
        ui.horizontal_wrapped(|ui| {
            if let Some(a) = row_buttons(ui, h.priority, false) {
                act = Some(a);
            }
            if self.can_name_again(c) && ui.button("Name").on_hover_text(NAME_HELP).clicked() {
                act = Some(Act::Name);
            }
        });
        act
    }
}

const NAME_HELP: &str = "Name the signal again: the sweep stays on it the next time it is on the air";

/// Tune, Save, Lock, Prio and Remove. `small`: the buttons of a row.
fn row_buttons(ui: &mut Ui, priority: bool, small: bool) -> Option<Act> {
    let mut act = None;
    let mut b = |text: &str, tip: &str, a: Act| {
        let r = if small { ui.small_button(text) } else { ui.button(text) };
        if r.on_hover_text(tip).clicked() {
            act = Some(a);
        }
    };
    b("Tune", "Stop the sweep and tune the receiver here to listen", Act::Tune);
    b("Save", "Add to the memories (group Fast scan) in the mode of the Mode column", Act::Save);
    b("Lock", "Lockout: ignore this frequency from now on", Act::Lock);
    b(if priority { "Prio *" } else { "Prio" }, "Priority: its step is visited more often", Act::Prio);
    b(if small { "x" } else { "Remove" }, "Remove the row (it comes back if the signal does)", Act::Remove);
    act
}
