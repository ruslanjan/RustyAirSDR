// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The Calls tab: the tool row, the list and the details pane.

use super::desk::RowAudio;
use rusty_air_sdr_calls::activity::Reception;
use super::{Call, CallHistory, CallsPanel, Listen, ListenCaps, Sort, known};
use crate::format::iso_utc;
use crate::widgets::empty::Empty;
use crate::widgets::phone_bar::{is_touch, small_button};
use egui::{Color32, RichText, Ui};
use std::time::SystemTime;

const TIP_AUTO: &str = "Save every call that is heard, as its own WAV or MP3 file (the format of Record audio) with a JSON \
                        file of its details, in Calls/<date> of the recordings folder. Calls on the air at the same time \
                        (the two DMR time slots) each get their own file. Encrypted calls are not decoded, so not saved.";

/// The folder of the saved calls.
fn calls_dir(dir: &str) -> std::path::PathBuf {
    std::path::Path::new(dir).join("Calls")
}

/// "12-10 12:47:35" (UTC) of a time.
pub fn start_text(t: SystemTime) -> String {
    let s = iso_utc(t);
    match (s.get(5..10), s.get(11..19)) {
        (Some(d), Some(h)) => format!("{d} {h}"),
        _ => s,
    }
}

/// "0:06" or "1:02:03" of a length in seconds.
pub fn length_text(secs: f64) -> String {
    let s = if secs.is_finite() { secs.max(0.0).round() as u64 } else { 0 };
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// The length of a call, "-" when it is not known.
pub(super) fn length_of(c: &Call) -> String {
    c.length_s().map_or("-".into(), length_text)
}

pub(super) fn state_color(ui: &Ui, c: &Call) -> Color32 {
    match c.state() {
        "encrypted" => Color32::from_rgb(230, 170, 60),
        "emergency" => ui.visuals().error_fg_color,
        "active" => Color32::from_rgb(110, 200, 120),
        _ => ui.visuals().weak_text_color(),
    }
}

impl CallsPanel {
    fn export(&mut self, ctx: &egui::Context) {
        let rows = self.report_rows();
        if rows.is_empty() {
            self.message = Some(("No calls match these filters.".into(), false));
            return;
        }
        let Some(path) =
            crate::filedlg::FileDialog::new().set_title("Export the calls").set_file_name("rusty-air-sdr-calls.csv").add_filter("CSV", &["csv"]).save_file()
        else {
            return;
        };
        self.message = self.export_job.start(ctx, path, format!("Exported {} calls", rows.len()),
            move || rusty_air_sdr_reports::export_calls(&rows));
    }

    /// Show the tab. `caps`: the listen settings of the running receiver; the picks go out through `take_params`.
    pub fn ui(&mut self, ui: &mut Ui, caps: &ListenCaps, empty: &Empty) {
        if let Some(result) = self.export_job.poll() {
            self.message = Some(result);
        }
        self.tick(SystemTime::now());
        self.replay_status(ui);
        if is_touch(ui) {
            return self.phone_ui(ui, caps, empty);
        }
        let count = self.count();
        ui.horizontal_wrapped(|ui| {
            self.timeline_button(ui);
            self.tools(ui);
        });
        if caps.any() && !self.replay.active() {
            self.listen_row(ui, caps);
        }
        let timeline = self.show_timeline();
        let shown = self.history.displayed_ids(timeline);
        self.list_note(ui, shown.len());
        if count == 0 {
            empty.show(ui);
            return;
        }
        if self.selected.is_none_or(|id| !shown.contains(&id)) {
            self.selected = shown.first().copied();
        }
        let details_h = if self.selected.is_some() {
            if self.show_timeline() { (ui.available_height() * 0.45).min(230.0) } else { 230.0 }
        } else { 0.0 };
        let list_h = (ui.available_height() - details_h).max(80.0);
        if self.show_timeline() {
            egui::ScrollArea::vertical().id_salt("calls-timeline").max_height(list_h).show(ui, |ui| {
                self.draw_timeline(ui, &shown, false);
            });
            if let Some(id) = self.selected.filter(|id| shown.contains(id)) {
                ui.separator();
                self.details(ui, id, caps);
            }
            return;
        }
        let row_h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
        let compact = ui.available_width() < 490.0;
        let mut listen = None;
        egui::ScrollArea::both().id_salt("calls-list").max_height(list_h).auto_shrink([false, false]).show_rows(
            ui,
            row_h,
            shown.len() + 1,
            |ui, range| {
                egui::Grid::new(("calls-grid", compact)).num_columns(7).striped(true).min_row_height(row_h - 4.0).show(ui, |ui| {
                    for r in range {
                        if r == 0 {
                            // Keep the call name and playback in view even with both side panels open.
                            let headings = if compact {
                                ["Length", "Listen", "Name", "State", "Sound", "Start (UTC)", "Events"]
                            } else {
                                ["Start (UTC)", "State", "Length", "Name", "Listen", "Sound", "Events"]
                            };
                            for h in headings {
                                ui.label(RichText::new(h).strong());
                            }
                            ui.end_row();
                            continue;
                        }
                        let Some(c) = shown.get(r - 1).and_then(|id| self.find(*id)) else {
                            continue;
                        };
                        let (id, events) = (c.id, c.events);
                        let sel = self.selected == Some(id);
                        let mut name = c.name();
                        if c.keep {
                            name.push_str("  [kept]");
                        }
                        let (state, color, length) = (c.state(), state_color(ui, c), length_of(c));
                        let start = start_text(c.start);
                        let mut clicked = false;
                        if compact {
                            ui.monospace(&length);
                        } else {
                            clicked = ui.selectable_label(sel, RichText::new(&start).monospace()).clicked();
                            ui.colored_label(color, state);
                            ui.monospace(&length);
                            clicked |= ui.selectable_label(sel, &name).clicked();
                        }
                        let row = self.desk.as_ref().map_or(RowAudio::None, |d| d.lock().row(c));
                        if let Some(clip) = self.clip(c) {
                            self.play_button(ui, id, clip);
                        } else if c.playing && c.active && !self.replay.active() {
                            ui.colored_label(Color32::from_rgb(110, 200, 120), "playing").on_hover_text("The receiver plays this call now");
                        } else if listenable(c, caps) {
                            if ui.small_button("Listen").on_hover_text(LISTEN_TIP).clicked() {
                                listen = Some(id);
                            }
                        } else {
                            ui.label("");
                        }
                        if compact {
                            clicked |= ui.selectable_label(sel, name).clicked();
                            ui.colored_label(color, state);
                        }
                        self.sound_cell(ui, id, &row);
                        if compact {
                            clicked |= ui.selectable_label(sel, RichText::new(start).monospace()).clicked();
                        }
                        ui.monospace(events.to_string());
                        ui.end_row();
                        if clicked {
                            self.selected = Some(id);
                        }
                    }
                });
            },
        );
        if let Some(id) = listen {
            self.replay.stop();
            self.listen_to(id, caps);
            self.selected = Some(id);
        }
        if let Some(id) = self.selected {
            ui.separator();
            self.details(ui, id, caps);
        }
    }

    /// Search, filters, order, export, clear and the recorder.
    pub(super) fn tools(&mut self, ui: &mut Ui) {
        let count = self.count();
        let others = self.len() - self.mode.map_or(self.len(), |m| self.calls().filter(|c| c.heard_in == m).count());
        ui.add(egui::TextEdit::singleline(&mut self.search).id_salt("calls-search").hint_text("Search").desired_width(160.0))
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Search calls"));
        ui.checkbox(&mut self.only_active, "Active").on_hover_text("Show only the calls that are on the air now");
        ui.checkbox(&mut self.only_kept, "Kept").on_hover_text("Show only the calls marked Keep");
        let name = |s: Sort| match s {
            Sort::ActiveNewest => "Active, newest",
            Sort::Newest => "Newest",
            Sort::Longest => "Longest",
        };
        let sort = egui::ComboBox::from_id_salt("calls-sort").selected_text(name(self.sort)).show_ui(ui, |ui| {
            for s in [Sort::ActiveNewest, Sort::Newest, Sort::Longest] {
                ui.selectable_value(&mut self.sort, s, name(s));
            }
        });
        // the box has no label of its own: name it for screen readers
        sort.response.on_hover_text("Order of the calls").widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Sort"));
        if ui.add_enabled(count > 0 && !self.export_job.busy(), egui::Button::new("Export…"))
            .on_hover_text("Save the shown calls as CSV").on_disabled_hover_text(self.export_job.hint()).clicked() {
            self.export(ui.ctx());
        }
        if ui.add_enabled(count > 0, egui::Button::new("Clear")).on_hover_text("Remove the calls shown that are not marked Keep. The calls of other modes stay.").clicked() {
            self.clear();
        }
        if (others > 0 || self.all_modes)
            && ui.checkbox(&mut self.all_modes, "All modes").on_hover_text(format!("Also show the {others} calls that came in other modes")).changed()
        {
            // the picked call may not be in the list any more
            self.selected = None;
        }
        self.recorder_tools(ui);
    }

    /// How many calls the filters leave, and what the last export did.
    pub(super) fn list_note(&self, ui: &mut Ui, shown: usize) {
        let count = self.count();
        if shown == count && self.message.is_none() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if shown < count {
                ui.weak(format!("{} of {count} calls", shown));
            }
            if let Some((m, err)) = &self.message {
                if *err {
                    ui.colored_label(ui.visuals().error_fg_color, m);
                } else {
                    ui.weak(m);
                }
            }
        });
    }

    /// "Record each call" and the recordings folder, when a recorder is there.
    fn recorder_tools(&mut self, ui: &mut Ui) {
        let Some(desk) = &self.desk else { return };
        let (attached, mut auto, dir) = {
            let d = desk.lock();
            (d.attached, d.auto, d.dir.clone())
        };
        if !attached {
            return;
        }
        ui.separator();
        if ui.checkbox(&mut auto, "Record each call").on_hover_text(TIP_AUTO).changed() {
            desk.lock().want_auto = Some(auto);
        }
        if ui.button("Open recordings").on_hover_text(format!("Open the folder of the saved calls: {}", calls_dir(&dir).display())).clicked() {
            crate::widgets::codecs::reveal(ui.ctx(), &calls_dir(&dir));
        }
    }

    /// The Record / Save button of a row.
    pub(super) fn sound_cell(&mut self, ui: &mut Ui, id: u64, row: &RowAudio) {
        let Some(desk) = &self.desk else {
            ui.label("");
            return;
        };
        let red = Color32::from_rgb(220, 60, 50);
        match row {
            RowAudio::None => {
                ui.weak("-");
            }
            RowAudio::Record => {
                if small_button(ui, "Record").on_hover_text("Save this call when it ends (from its start)").clicked() {
                    desk.lock().save.insert(id);
                }
            }
            RowAudio::Recording => {
                let auto = desk.lock().auto;
                let b = ui.add({
                    let b = egui::Button::new(RichText::new("Recording").color(red));
                    if is_touch(ui) { b } else { b.small() }
                });
                if auto {
                    b.on_hover_text("Record each call is on: this call is saved when it ends");
                } else if b.on_hover_text("Saved when it ends. Click to not save it.").clicked() {
                    desk.lock().save.remove(&id);
                }
            }
            RowAudio::Save(secs) => {
                if small_button(ui, "Save").on_hover_text(format!("Save the {secs:.0} s of sound of this call (it is kept in memory for a while)")).clicked() {
                    desk.lock().save.insert(id);
                }
            }
            RowAudio::Saved(p) => {
                if small_button(ui, "Saved").on_hover_text(format!("{}\nClick to open its folder", p.display())).clicked()
                    && let Some(dir) = p.parent()
                {
                    crate::widgets::codecs::reveal(ui.ctx(), dir);
                }
            }
            RowAudio::Failed(e) => {
                ui.weak(e.as_str());
            }
        }
    }

    /// What the receiver plays, and the way back to automatic.
    pub(super) fn listen_row(&mut self, ui: &mut Ui, caps: &ListenCaps) {
        let held = self.held(caps);
        let playing = self.playing().map(|c| c.name());
        ui.horizontal_wrapped(|ui| {
            let text = match &held {
                Listen::Auto => "Plays: the first call heard".to_owned(),
                Listen::Call { slot, .. } => format!("Plays: the call you picked on slot {slot} (automatic when the slot is quiet for 10 s)"),
                Listen::Slot(s) => format!("Holds slot {s}"),
                Listen::Group(g) => format!("Holds talkgroup {g}"),
            };
            ui.label(RichText::new(text).strong()).on_hover_text(
                "When calls overlap, the receiver plays one of them. Listen plays another call now; Hold slot or Hold \
                 talkgroup (in the call's details) keeps to it, so a conversation is followed from call to call. \
                 Encrypted calls are never played.",
            );
            match &playing {
                Some(n) => ui.weak(format!("now: {n}")),
                None if matches!(held, Listen::Group(_)) => ui.weak("waiting for a call of it"),
                None => ui.weak("nothing playing"),
            };
            if ui.add_enabled(held != Listen::Auto, egui::Button::new("Automatic")).on_hover_text("Let the receiver play the first call it hears again").clicked() {
                self.listen_auto(caps);
            }
        });
    }

    pub(super) fn details(&mut self, ui: &mut Ui, id: u64, caps: &ListenCaps) {
        let held = self.held(caps);
        let mut pick: Option<fn(&mut CallHistory, u64, &ListenCaps)> = None;
        let desk = self.desk.clone();
        let playable = self.find(id).and_then(|c| self.clip(c));
        egui::ScrollArea::vertical().id_salt("call-details").auto_shrink([false, false]).show(ui, |ui| {
            let Some(c) = self.find(id) else { return };
            if caps.mode == Some(c.mode) && caps.any() && c.wide_freq_hz.is_none() {
                ui.horizontal_wrapped(|ui| {
                    let slot_ok = caps.slot.is_some() && c.slot.parse::<u32>().is_ok();
                    let ok = slot_ok && listenable(c, caps);
                    if c.active && ui.add_enabled(ok, egui::Button::new("Listen")).on_hover_text(LISTEN_TIP).clicked() {
                        pick = Some(CallHistory::listen_to);
                    }
                    let slot_held = held == Listen::Slot(c.slot.clone());
                    if ui
                        .add_enabled(slot_ok && !slot_held, egui::Button::new(format!("Hold slot {}", if slot_ok { c.slot.as_str() } else { "?" })))
                        .on_hover_text("Play only this slot, call after call, until you press Automatic")
                        .clicked()
                    {
                        pick = Some(CallHistory::hold_slot);
                    }
                    let tg_ok = caps.group.is_some() && c.group && c.to.parse::<u32>().is_ok();
                    let tg_held = held == Listen::Group(c.to.clone());
                    if ui
                        .add_enabled(tg_ok && !tg_held, egui::Button::new(if tg_ok { format!("Hold talkgroup {}", c.to) } else { "Hold talkgroup".into() }))
                        .on_hover_text(if tg_ok {
                            "Play only the calls of this talkgroup, on whatever slot they come, until you press Automatic"
                        } else {
                            "The talkgroup of this call is not known (an encrypted call, or its set-up was not heard)"
                        })
                        .clicked()
                    {
                        pick = Some(CallHistory::hold_group);
                    }
                });
            }
            let secs = c.length_s().map_or(String::new(), |s| format!(", {s:.0} s"));
            ui.label(RichText::new(format!("{}{secs}", c.name())).strong());
            if let Some(hz) = c.wide_freq_hz {
                ui.weak(format!("Whole span heard this call at {:.5} MHz.", hz / 1e6));
            }
            if c.mode.0 == "tetra" && !c.active && c.reception(playable.is_some()) == Reception::Signalling {
                ui.weak("Only call signalling was received. No voice frames were decoded for replay.");
            } else if c.wide_freq_hz.is_some() {
                if c.active && c.has_audio_route() && !c.encrypted {
                    ui.weak("Live sound stays on the tuned channel. Replay is available after the call if speech was captured.");
                } else if playable.is_none() && !c.encrypted {
                    ui.weak("No replay audio available. Tune to this frequency to listen live.");
                }
            } else if !c.active && !c.elsewhere() && !c.encrypted && playable.is_none() {
                ui.weak("No audio available for replay.");
            }
            ui.weak(format!("{} UTC  -  {}{}", start_text(c.start), length_of(c), if c.active { "  (on the air)" } else { "" }));
            let mut keep = c.keep;
            ui.checkbox(&mut keep, "Keep (never delete)").on_hover_text("A kept call stays when the list is full and when you press Clear");
            let to = match (c.group, known(&c.to)) {
                (true, true) => format!("TG {}", c.to),
                (false, true) => c.to.clone(),
                _ => "not known".into(),
            };
            ui.label(format!("From: {}", if known(&c.from) { c.from.as_str() } else { "not known" }));
            ui.label(format!("To: {to}"));
            if !c.slot.is_empty() {
                ui.label(format!("Slot: {}", c.slot));
            }
            if !c.channel.is_empty() {
                match c.channel_hz {
                    Some(f) => ui.label(format!("Channel (from the grant): {} ({:.5} MHz)", c.channel, f / 1e6)),
                    None => ui.label(format!("Channel (from the grant): {}", c.channel)),
                };
            }
            if c.elsewhere() {
                ui.weak(elsewhere_text(&c.channel, c.channel_hz));
            }
            if let Some(e) = c.errors_pct {
                ui.label(format!("Errors {e:.1} %")).on_hover_text("Bit errors that the receiver found in the frames of this call");
            }
            ui.label(format!("Events: {}", c.events));
            if let Some(RowAudio::Saved(p)) = desk.as_ref().map(|d| d.lock().row(c)) {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Saved: {}", p.display()));
                    if ui.small_button("Open folder").on_hover_text("Open the folder of this file").clicked()
                        && let Some(dir) = p.parent()
                    {
                        crate::widgets::codecs::reveal(ui.ctx(), dir);
                    }
                });
            }
            if c.encrypted {
                ui.colored_label(Color32::from_rgb(230, 170, 60), "Encrypted: the call is listed but never decoded.");
            }
            // Keep an unchanged details pane from invalidating the entire list.
            let (mut note, mut tags) = (c.note.clone(), c.tags.clone());
            ui.add(egui::TextEdit::singleline(&mut note).id_salt(("call-note", id)).hint_text("Note").desired_width(f32::INFINITY));
            ui.add(egui::TextEdit::singleline(&mut tags).id_salt(("call-tags", id)).hint_text("Tags").desired_width(f32::INFINITY));
            if (keep != c.keep || note != c.note || tags != c.tags)
                && let Some((saved_keep, saved_note, saved_tags)) = self.annotations_mut(id)
            {
                (*saved_keep, *saved_note, *saved_tags) = (keep, note, tags);
            }
            if let Some(c) = self.find(id) && !c.details.is_empty() {
                egui::Grid::new(("call-fields", id)).num_columns(2).show(ui, |ui| {
                    for (k, v) in &c.details {
                        ui.weak(k);
                        // a long one (GPS, a message) is on more lines: the panel does not grow
                        ui.add(egui::Label::new(RichText::new(v).monospace()).wrap());
                        ui.end_row();
                    }
                });
            }
        });
        if let Some(f) = pick {
            self.replay.stop();
            f(self, id, caps);
        }
    }
}

const LISTEN_TIP: &str = "Play this call now instead of the one that plays (until its slot is quiet for 10 s)";

/// True when the receiver can be asked to play this call now: it is on the air, clear, heard here, of the running mode,
/// and the receiver can pick its slot.
pub(super) fn listenable(c: &Call, caps: &ListenCaps) -> bool {
    caps.mode == Some(c.mode) && caps.slot.is_some() && c.active && !c.encrypted && !c.elsewhere() && c.wide_freq_hz.is_none() && !c.playing && c.slot.parse::<u32>().is_ok()
}

/// Why a granted call was not played, and what makes the program go there by itself.
pub(super) fn elsewhere_text(channel: &str, hz: Option<f64>) -> String {
    let follow = "Follow calls (above the spectrum) goes to calls like this by itself, and with a radio it also \
                  retunes for a call outside the capture.";
    match hz {
        Some(f) => format!(
            "The network put this call on channel {channel} ({:.5} MHz), not on the frequency you were listening to, \
             so it was not played. {follow}",
            f / 1e6
        ),
        None => format!(
            "The network put this call on channel {channel}, not on the frequency you were listening to, so it was not \
             played, and it did not say which frequency channel {channel} is. {follow} It learns where a channel is \
             when a call on it is heard in the span (Whole span), and works out the others once two are known \
             (Scan > Trunking follower lists them)."
        ),
    }
}
