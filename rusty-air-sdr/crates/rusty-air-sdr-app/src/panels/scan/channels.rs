// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! `scan_channels`: the Channels tab of the Scan page (C++
//! `app/scan/channels_tab.cpp`). The listening set
//! (`rusty_air_sdr_scan::channels::ChannelSet`) as a grid of cards: frequency,
//! mode, level, hang, last heard, M (mute), S (solo), Rec and Remove.
//!
//! Each channel is a receiver of the engine on the same capture
//! (`Command::SetListen`), so several channels inside the captured band
//! decode at the same time. A channel opens when the hunt parks on it,
//! when its receiver hears a voice call, or when its level is over its
//! squelch; it closes after its hang. The sound of the open channels that
//! pass the mix (solo wins over mute) is mixed in place of the RX sound.

use super::super::{EngineHost, Panel, PanelCtx, PanelGroup};
use super::channels_rec::{ChannelRecorder, scan_recordings_dir};
use super::shared::Sh;
use crate::widgets::phone_bar::{TOUCH_H, touch_sized};
use egui::{Color32, RichText, Ui};
use rusty_air_sdr_engine::{Command, ListenSpec, MAX_LISTEN};
use rusty_air_sdr_scan::channels::{ChannelFilter, ChannelSet, DEFAULT_WIDTH_HZ, ListenChannel};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The part of the captured band that a channel must be in.
const USABLE: f64 = 0.9;
/// Below this width (points) the page is one column.
const NARROW: f32 = 600.0;
/// What "+ Channel" said goes when the tuned frequency is this far away, Hz.
const SAME_HZ: f64 = 1000.0;
/// But not before this time, seconds: the fine tuning of FM broadcast moves the frequency at once.
const ADDED_TIME: f64 = 8.0;
/// Width of the contents of a card on a wide page.
const CARD_W: f32 = 280.0;
/// The range of a channel's squelch, dB.
const SQUELCH: std::ops::RangeInclusive<f64> = -120.0..=0.0;
const SQUELCH_TIP: &str = "Squelch: the channel opens over this level";
/// A channel with no signal for this long (seconds) says when it closes.
const SIGNAL_GONE: f64 = 0.3;
/// The files of the recordings get this long to be closed when the app ends.
/// Less on Android, which gives the whole app 4 s and where `app::leave` waits for the recordings after this.
const EXIT_WAIT: Duration = Duration::from_secs(if cfg!(target_os = "android") { 1 } else { 2 });

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    set: ChannelSet,
    filter: ChannelFilter,
    /// The hunt adds a channel for each hit that it parks on.
    from_hunt: bool,
}

/// One line under the cards.
struct Line {
    freq_hz: f64,
    /// A problem (not the name of a saved file).
    bad: bool,
    text: String,
}

/// The most lines under the cards.
const LINES: usize = 4;

pub(super) struct ChannelsPanel {
    sh: Sh,
    saved: Saved,
    t0: Instant,
    /// The receiver ran at the last look.
    running: bool,
    /// The recorders that run, by channel, with its frequency.
    recorders: HashMap<u32, (f64, ChannelRecorder)>,
    /// Stopped recorders whose file is not closed yet, with the frequency of their channel.
    closing: Vec<(f64, ChannelRecorder)>,
    /// What the engine was told last (id, mode, freq, play, rec).
    sent: Vec<(u32, String, i64, bool, bool)>,
    /// What "+ Channel" did, with the frequency it was pressed on and the time.
    added: (f64, &'static str, f64),
    /// What happened to the recordings, oldest first.
    lines: Vec<Line>,
    /// The height kept for the lines, points: see `lines_ui`.
    lines_h: f32,
}

impl ChannelsPanel {
    pub(super) fn new(sh: Sh) -> Self {
        let saved = Saved { set: ChannelSet::new(0.0), from_hunt: true, ..Saved::default() };
        ChannelsPanel {
            sh,
            saved,
            t0: Instant::now(),
            running: false,
            recorders: HashMap::new(),
            closing: Vec::new(),
            sent: Vec::new(),
            added: (0.0, "", 0.0),
            lines: Vec::new(),
            lines_h: 0.0,
        }
    }

    fn now(&self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }

    /// What "+ Channel" did, as long as it is about the tuned frequency, and long enough to be read.
    fn added_line(&self, tuned: f64, now: f64) -> Option<String> {
        let (f, what, at) = self.added;
        let show = !what.is_empty() && (now < at + ADDED_TIME || (f - tuned).abs() <= SAME_HZ);
        show.then(|| format!("{:.5} MHz {what}", f / 1e6))
    }

    /// Show a line in place of the one of the same frequency. Lines of other frequencies stay.
    fn tell(&mut self, freq_hz: f64, bad: bool, text: &str) {
        self.lines.retain(|l| l.freq_hz != freq_hz);
        self.lines.push(Line { freq_hz, bad, text: format!("{:.5} MHz: {text}", freq_hz / 1e6) });
        if self.lines.len() > LINES {
            // the oldest saved file goes first, a problem only when there is nothing else
            let i = self.lines.iter().position(|l| !l.bad).unwrap_or(0);
            self.lines.remove(i);
        }
    }

    /// What the card of `c` says about its recording, in one line that is always there: the buttons under it must not move.
    fn rec_text(&self, c: &ListenChannel) -> String {
        if c.recording {
            let t = if self.running { "Recording, also while the squelch is closed" } else { "Records when the receiver starts" };
            return t.into();
        }
        match self.lines.iter().find(|l| l.freq_hz == c.freq_hz) {
            Some(l) if l.bad => "Recording problem: see under the channels".into(),
            Some(l) if l.text.contains("Saved ") => format!("Saved {}", l.text.rsplit(['/', '\\']).next().unwrap_or_default()),
            _ => String::new(),
        }
    }

    /// The receiver stopped: the levels are over, and the recordings end (as Record audio does), so that no file goes on
    /// after the pause as if there was none.
    fn receiver_stopped(&mut self) {
        let ids: Vec<u32> = self.saved.set.channels().iter().map(|c| c.id).collect();
        for c in ids {
            if let Some(c) = self.saved.set.find_mut(c) {
                c.level_db = -200.0;
                c.open = false;
                c.recording = false;
            }
        }
    }

    /// Start and stop the recorders to agree with the Rec switches. Never waits for a file: see `channels_rec`.
    fn sync_recorders(&mut self) {
        // a recorder that ended by itself could not write: its switch goes off
        for (id, _) in self.recorders.iter().filter(|(_, r)| r.1.done()) {
            if let Some(c) = self.saved.set.find_mut(*id) {
                c.recording = false;
            }
        }
        let want: Vec<(u32, f64, String)> =
            self.saved.set.channels().iter().filter(|c| c.recording).map(|c| (c.id, c.freq_hz, c.mode.clone())).collect();
        for (id, (f, mut r)) in std::mem::take(&mut self.recorders) {
            if want.iter().any(|w| w.0 == id) {
                self.recorders.insert(id, (f, r));
            } else {
                r.stop();
                self.closing.push((f, r));
            }
        }
        for (f, r) in std::mem::take(&mut self.closing) {
            if !r.done() {
                self.closing.push((f, r));
                continue;
            }
            let (bad, text) = match r.result() {
                Ok(t) => (false, t),
                Err(t) => (true, t),
            };
            self.tell(f, bad, &text);
        }
        for (id, f, mode) in want {
            if self.recorders.contains_key(&id) {
                continue;
            }
            match ChannelRecorder::start(&scan_recordings_dir(), f, &mode) {
                Ok(r) => {
                    self.lines.retain(|l| l.bad && l.freq_hz != f); // the lines of the recordings before
                    self.recorders.insert(id, (f, r));
                }
                Err(e) => {
                    self.tell(f, true, &format!("Cannot record: {e}"));
                    if let Some(c) = self.saved.set.find_mut(id) {
                        c.recording = false;
                    }
                }
            }
        }
    }

    /// The channels for the engine (only the ones in the band).
    fn specs(&self) -> Vec<ListenSpec> {
        let s = &self.saved.set;
        s.channels()
            .iter()
            .filter(|c| s.in_span(c.freq_hz, c.bandwidth_hz))
            .filter_map(|c| {
                let def = rusty_air_sdr_modes::registry::lookup(&c.mode)?;
                Some(ListenSpec {
                    id: c.id,
                    mode: def.info.id,
                    freq: c.freq_hz,
                    play: s.audible(c.id),
                    audio_out: self.recorders.get(&c.id).map(|(_, r)| r.sender()),
                })
            })
            .take(MAX_LISTEN)
            .collect()
    }

    /// Tell the engine when the channels changed.
    fn send_specs(&mut self, cx: &mut PanelCtx<'_>) {
        let specs = self.specs();
        let key: Vec<_> = specs.iter().map(|s| (s.id, s.mode.0.to_owned(), s.freq.round() as i64, s.play, s.audio_out.is_some())).collect();
        if key != self.sent && cx.send(Command::SetListen(specs)) {
            self.sent = key;
        }
    }

    /// The lines, under the cards: a line that comes or goes must not move the buttons under a finger. At the end of the
    /// page a line that goes would let all cards slide down, so its place is kept until it is out of sight.
    fn lines_ui(&mut self, ui: &mut Ui, touch: bool) {
        let top = ui.cursor().top();
        if top > ui.clip_rect().bottom() {
            self.lines_h = 0.0;
        }
        self.draw_lines(ui, touch);
        let h = ui.cursor().top() - top;
        ui.add_space((self.lines_h - h).max(0.0));
        self.lines_h = self.lines_h.max(h);
    }

    fn draw_lines(&mut self, ui: &mut Ui, touch: bool) {
        for l in &self.lines {
            let color = if l.bad { Color32::from_rgb(230, 170, 60) } else { ui.visuals().weak_text_color() };
            ui.add(egui::Label::new(RichText::new(&l.text).color(color)).wrap());
        }
        if self.lines.iter().any(|l| l.bad) {
            let h = if touch { TOUCH_H } else { 0.0 };
            if ui.add(egui::Button::new("Hide messages").min_size(egui::vec2(0.0, h))).clicked() {
                self.lines.clear();
            }
        }
    }

    fn card(&mut self, ui: &mut Ui, c: &ListenChannel, now: f64, width: f32, touch: bool) -> Option<u32> {
        let mut remove = None;
        let (rec, running) = (self.rec_text(c), self.running);
        let set = &mut self.saved.set;
        let st = self.sh.get_listen(c.id);
        // the group takes the direction of the row of cards: its lines are one under the other
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.set_opacity(if c.muted { 0.62 } else { 1.0 });
                ui.horizontal(|ui| {
                    let f = RichText::new(format!("{:.5}", c.freq_hz / 1e6)).monospace().strong();
                    ui.label(if c.open { f.color(Color32::from_rgb(90, 200, 250)) } else { f });
                    ui.label(RichText::new(&c.mode).weak());
                    if c.recording && running {
                        ui.colored_label(Color32::from_rgb(230, 80, 80), "rec");
                    }
                    let hang = ChannelSet::hang_left(c, now);
                    // not while the signal is there: each report starts the hang again
                    if hang > 0.0 && now - c.last_voice_s > SIGNAL_GONE {
                        ui.label(RichText::new(format!("closes in {hang:.1} s")).weak());
                    }
                });
                let frac = ((c.level_db + 90.0) / 90.0).clamp(0.0, 1.0) as f32;
                ui.add(egui::ProgressBar::new(frac).desired_width(width - 8.0).desired_height(6.0));
                let state = match &st {
                    _ if !running => "The receiver is stopped".into(),
                    Some(s) if !s.active => s.note.clone().unwrap_or_else(|| "not running".into()),
                    Some(s) if s.voice => format!("{:.0} dB, voice", c.level_db),
                    Some(s) => format!("{:.0} dB, {} decodes", c.level_db, s.decodes),
                    None => "waiting for the engine".into(),
                };
                ui.add(egui::Label::new(RichText::new(state).weak()).truncate());
                let heard = if c.last_voice_s < 0.0 {
                    "Nothing heard yet".to_owned()
                } else {
                    format!("Last heard {:.0} s", (now - c.last_voice_s).max(0.0))
                };
                ui.label(RichText::new(heard).weak());
                // a space keeps the height of the line
                let rec = if rec.is_empty() { " ".into() } else { rec };
                ui.add(egui::Label::new(RichText::new(rec).weak()).truncate());
                // the buttons of a muted channel work as before: they are not dimmed
                ui.set_opacity(1.0);
                ui.horizontal_wrapped(|ui| {
                    let Some(m) = set.find_mut(c.id) else { return };
                    // a finger sees no hover text: the phone has the words
                    let (mute, solo) = if touch { ("Mute", "Solo") } else { ("M", "S") };
                    if touch {
                        touch_sized(ui);
                    }
                    ui.toggle_value(&mut m.muted, mute).on_hover_text("Mute");
                    ui.toggle_value(&mut m.solo, solo).on_hover_text("Solo: only the soloed channels play");
                    ui.toggle_value(&mut m.recording, "Rec")
                        .on_hover_text("Record the sound of this channel, also while its squelch is closed (WAV, scan recordings folder)");
                    if touch {
                        ui.end_row();
                        squelch_buttons(ui, &mut m.squelch_db);
                    } else {
                        ui.add(egui::DragValue::new(&mut m.squelch_db).range(SQUELCH).speed(0.5).suffix(" dB")).on_hover_text(SQUELCH_TIP);
                    }
                    if ui.button("Remove").clicked() {
                        remove = Some(c.id);
                    }
                });
            })
        });
        remove
    }
}

/// The squelch for a finger: a number that is dragged would take the swipe that scrolls the page, and close the channel.
fn squelch_buttons(ui: &mut Ui, db: &mut f64) {
    const STEP: f64 = 2.0;
    let mut step = |ui: &mut Ui, text: &str, name: &str, by: f64| {
        let next = (*db + by).clamp(*SQUELCH.start(), *SQUELCH.end());
        let more = next != *db; // greyed at the end of the range
        let r = ui.add_enabled(more, egui::Button::new(text).min_size(egui::vec2(TOUCH_H, TOUCH_H)));
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, more, name));
        if r.clicked() {
            *db = next;
        }
    };
    // as high as the buttons, or it stands at their upper edge
    ui.add_sized([50.0, TOUCH_H], egui::Label::new("Squelch"));
    step(ui, "\u{2212}", "Lower the squelch", -STEP);
    step(ui, "+", "Raise the squelch", STEP);
    ui.add_sized([64.0, TOUCH_H], egui::Label::new(format!("{db:.0} dB")));
}

impl Panel for ChannelsPanel {
    fn id(&self) -> &'static str {
        "scan_channels"
    }
    fn title(&self) -> &str {
        "Listening channels"
    }
    fn group(&self) -> PanelGroup {
        PanelGroup::Scan
    }
    fn attach(&mut self, _engine: &mut EngineHost<'_>) {
        self.sent.clear(); // a new engine knows no channel
    }
    fn tick(&mut self, cx: &mut PanelCtx<'_>) {
        let now = self.now();
        let s = cx.snapshot;
        let set = &mut self.saved.set;
        set.set_span(s.center, s.sample_rate * USABLE);
        if s.running {
            for l in &s.listen {
                set.report(l.id, f64::from(l.level_db), l.voice, now);
            }
        } else if self.running {
            self.receiver_stopped();
        }
        self.running = s.running;
        let set = &mut self.saved.set;
        let hunt = self.sh.get().hunt_open.clone();
        if let Some((f, mode)) = hunt {
            let mode = if mode.is_empty() { cx.mode.0.to_owned() } else { mode };
            set.prove(f, &mode, now, self.saved.from_hunt, MAX_LISTEN);
        }
        set.tick(now);
        self.sh.get().listen = s.listen.clone();
        self.sync_recorders();
        self.send_specs(cx);
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        let now = self.now();
        let tuned = cx.center + cx.offset;
        // read before anything is drawn: a row that is too long would widen it
        let width = ui.available_width();
        let narrow = width < NARROW;
        // also a phone on its side, which is wide
        let touch = narrow || crate::widgets::sheet::area(ui.ctx()).is_some();
        ui.horizontal_wrapped(|ui| {
            if touch {
                touch_sized(ui);
            }
            if ui.button("+ Channel").on_hover_text("Add a channel on the frequency of the RX tab").clicked() {
                let mode = cx.mode.0.to_owned();
                let set = &mut self.saved.set;
                let n = set.channels().len();
                let what = match set.add(tuned, &mode, DEFAULT_WIDTH_HZ, MAX_LISTEN) {
                    None if set.in_span(tuned, DEFAULT_WIDTH_HZ) => "not added: no room for more",
                    None if cx.snapshot.sample_rate <= 0.0 => "not added: press Start first",
                    None => "is outside the received band",
                    Some(_) if set.channels().len() == n => "is in the list already",
                    Some(_) => "added",
                };
                self.added = (tuned, what, now);
            }
            egui::ComboBox::from_id_salt("scan-ch-filter").selected_text(self.saved.filter.name()).width(110.0).show_ui(ui, |ui| {
                for f in ChannelFilter::ALL {
                    ui.selectable_value(&mut self.saved.filter, f, f.name());
                }
            });
            ui.label(RichText::new(format!("{}/{} open", self.saved.set.open_count(), self.saved.set.channels().len())).weak())
                .on_hover_text("Open / all. Channels open when the hunt or their receiver hears a signal and close after the hang. Solo plays only the soloed channels.");
            if crate::widgets::act_button(ui, "Mute all", self.saved.set.channels().iter().any(|c| !c.muted), "No channel to mute").clicked() {
                self.saved.set.mute_all(true);
            }
            if crate::widgets::act_button(ui, "Unmute all", self.saved.set.channels().iter().any(|c| c.muted), "No channel is muted").clicked() {
                self.saved.set.mute_all(false);
            }
            ui.checkbox(&mut self.saved.from_hunt, "add the catches of the hunt");
        });
        // beside the button, as the cards can fill the screen; one line that is always there, so that no card moves
        let said = self.added_line(tuned, now);
        if said.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1)); // to take it away
        }
        ui.add(egui::Label::new(RichText::new(said.unwrap_or_else(|| " ".into())).weak()).truncate());
        ui.separator();
        if self.saved.set.channels().is_empty() {
            ui.label(RichText::new("No channels. Catches of the hunt and channels added with + Channel appear here.").weak());
            self.lines_ui(ui, touch);
            return;
        }
        let frame = egui::Frame::group(ui.style()).total_margin().sum().x;
        let gap = ui.spacing().item_spacing.x;
        let (card_w, cols) = if narrow { (width - frame, 1) } else { (CARD_W, (((width + gap) / (CARD_W + frame + gap)) as usize).max(1)) };
        let list: Vec<ListenChannel> = self.saved.set.channels().iter().filter(|c| self.saved.filter.passes(c)).cloned().collect();
        if list.is_empty() {
            ui.label(RichText::new(format!("No channel passes the filter \"{}\".", self.saved.filter.name())).weak());
            let h = if touch { TOUCH_H } else { 0.0 };
            if ui.add(egui::Button::new("Show all").min_size(egui::vec2(0.0, h))).clicked() {
                self.saved.filter = ChannelFilter::All;
            }
        }
        let mut remove = Vec::new();
        for row in list.chunks(cols) {
            ui.horizontal_top(|ui| {
                for c in row {
                    if let Some(id) = self.card(ui, c, now, card_w, touch) {
                        remove.push(id);
                    }
                }
            });
        }
        for id in remove {
            self.saved.set.remove(id);
            self.added.1 = "";
        }
        self.lines_ui(ui, touch);
    }
    fn stop_all(&mut self) {
        let ids: Vec<u32> = self.saved.set.channels().iter().map(|c| c.id).collect();
        for id in ids {
            if let Some(c) = self.saved.set.find_mut(id) {
                c.recording = false;
            }
        }
        self.sync_recorders();
    }
    fn recording(&self) -> bool {
        // Rec on a stopped receiver waits for the start: nothing is recorded yet
        (self.running && !self.recorders.is_empty()) || self.closing.iter().any(|(_, r)| !r.done())
    }
    fn exit(&mut self) {
        self.stop_all();
        let end = Instant::now() + EXIT_WAIT;
        self.closing.iter_mut().for_each(|(_, r)| r.finish_by(end));
    }
    fn save(&self) -> Option<String> {
        serde_json::to_string(&self.saved).ok()
    }
    fn load(&mut self, saved: &str) {
        if let Ok(mut s) = serde_json::from_str::<Saved>(saved) {
            // a recording does not go on over a restart
            for c in s.set.channels().iter().map(|c| c.id).collect::<Vec<_>>() {
                if let Some(c) = s.set.find_mut(c) {
                    c.recording = false;
                }
            }
            self.saved = s;
        }
    }
}

#[cfg(test)]
#[path = "channels_tests.rs"]
mod tests;
