// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The channel list of the Sweep tab: one row per channel, in the order of
//! the frequency, with Tune, Save, Lock, Prio and x. A click selects a row
//! (it does not tune); the selected row's detail is above the list. A narrow
//! window (the phone) gets a compact list of finger-sized rows.

use super::FastPanel;
use super::controls::AMBER;
use crate::panels::PanelCtx;
use egui::{Color32, RichText, Ui};
use rusty_air_sdr_scan::fastscan::{ChannelInfo, FastScanCmd};

/// The headers of the list.
pub(in crate::panels::scan) const HEADERS: [&str; 12] =
    ["MHz", "Type", "Seen", "BW kHz", "Peak dBFS", "SNR dB", "Best", "First seen", "Last seen", "Hits", "State", ""];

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

/// The mode that Tune selects (an id or a name of the registry). FM
/// broadcast is only for its band; a digital channel gets the automatic
/// digital voice mode; the airband gets AM; all others get narrow FM.
pub(super) fn tune_mode(hz: f64, hint: &str) -> &'static str {
    let h = hint.to_ascii_lowercase();
    if (64e6..=108e6).contains(&hz) && !h.contains("nfm") {
        "fm"
    } else if h.starts_with("am") || (h.is_empty() && rusty_air_sdr_scan::fastscan::guess_mode(hz) == "am") {
        "am"
    } else if h.contains("digital") && !h.contains("wide") {
        "Digital voice (auto)"
    } else {
        "nfm"
    }
}

/// What a button of a row asks for.
#[derive(Clone, Copy)]
enum Act {
    Tune,
    Save,
    Lock,
    Prio,
    Remove,
}

/// Below this width the list is compact (the phone).
const NARROW: f32 = 600.0;
/// The height of a row of the compact list (a finger).
const ROW_H: f32 = 40.0;

impl FastPanel {
    /// The name that "name new signals" found for a channel, after its type.
    fn type_of(&self, c: &ChannelInfo) -> String {
        let label = self.extras.label_at(c.hit.freq_hz);
        match label.filter(|l| !l.name.is_empty()) {
            Some(l) => format!("{}: {}", c.type_text(), l.name),
            None if label.is_some() => format!("Unknown ({})", c.type_text()),
            None => c.type_text().to_string(),
        }
    }

    pub(super) fn table_ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        let channels = self.snap.channels.clone();
        let rows = rows(&channels, self.saved.reliable_only);
        let hidden = if self.saved.reliable_only { channels.len() - rows.len() } else { 0 };
        let narrow = ui.available_width() < NARROW;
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
            // the phone: no sideways scrolling, the rows fit the width
            egui::ScrollArea::vertical().id_salt("fs-list").auto_shrink([false, false]).show(ui, |ui| {
                self.compact_rows(ui, &rows);
                if rows.is_empty() {
                    ui.label(RichText::new(empty).weak());
                }
            });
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
            Act::Tune => self.tune(cx, h.freq_hz, &c.hint),
            Act::Save => self.save_hit(cx, &h),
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
                let ty = RichText::new(self.type_of(c));
                let ty = if c.reliable() { ty } else { ty.color(AMBER) };
                let r = ui.selectable_label(sel, ty);
                let r = match self.extras.label_at(h.freq_hz) {
                    Some(l) => r.on_hover_text(&l.headline),
                    None => r.on_hover_text(hint),
                };
                if r.clicked() {
                    self.selected = Some(h.id);
                }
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
    /// channel with its frequency, type and SNR; a tap selects it.
    fn compact_rows(&mut self, ui: &mut Ui, rows: &[&ChannelInfo]) {
        let w = ui.available_width();
        for c in rows {
            let h = &c.hit;
            let text = RichText::new(format!("{:.4}  {}  {:.0} dB{}", h.freq_hz / 1e6, self.type_of(c), h.snr_db, if h.active { "  active" } else { "" }));
            let text = if c.reliable() { text } else { text.color(AMBER) };
            let b = egui::Button::selectable(self.selected == Some(h.id), text).min_size(egui::vec2(w, ROW_H));
            if ui.add(b).on_hover_text("Tap: the detail and its buttons are above").clicked() {
                self.selected = Some(h.id);
            }
        }
    }

    /// The selected channel: what it is, its numbers and its buttons.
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
            ui.label(if c.reliable() { ty } else { ty.color(AMBER) });
            if ui.small_button("x").on_hover_text("Close the detail").clicked() {
                self.selected = None;
            }
        });
        if let Some(l) = self.extras.label_at(h.freq_hz) {
            ui.label(RichText::new(&l.headline).weak());
        }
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
        )).weak());
        ui.horizontal_wrapped(|ui| {
            if let Some(a) = row_buttons(ui, h.priority, false) {
                act = Some(a);
            }
        });
        act
    }
}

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
    b("Save", "Add to the memories (group Fast scan) with the identified or guessed mode", Act::Save);
    b("Lock", "Lockout: ignore this frequency from now on", Act::Lock);
    b(if priority { "Prio *" } else { "Prio" }, "Priority: its step is visited more often", Act::Prio);
    b(if small { "x" } else { "Remove" }, "Remove the row (it comes back if the signal does)", Act::Remove);
    act
}
