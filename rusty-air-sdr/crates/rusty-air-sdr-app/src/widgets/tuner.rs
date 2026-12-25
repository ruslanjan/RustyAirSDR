// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The RATE box and the second mode of the Tuner section (port of the C++
//! `toolbar_source.cpp` rate box and `secondModeControl` of `toolbar.cpp`).
//! The section edits the settings and puts the engine commands in `out`.

use crate::settings::Settings;
use crate::widgets::mode_picker::{around_inline, mode_picker_inline};
use crate::widgets::phone_bar::{TOUCH_H, is_touch};
use crate::widgets::toolbar::step_text;
use egui::Ui;
use rusty_air_sdr_core::{Hz, ModeId, SourceKind};
use rusty_air_sdr_engine::{Command, SecondSpec, Snapshot};
use rusty_air_sdr_modes::registry;
use serde::{Deserialize, Serialize};

/// The second mode as the user set it (kept in the settings).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SecondForm {
    /// It runs (Run was clicked and not Off).
    pub on: bool,
    pub mode: ModeId,
    /// The antenna frequency, Hz.
    pub freq: Hz,
    /// Play its sound in place of the sound of the first mode.
    pub audio: bool,
}

impl Default for SecondForm {
    fn default() -> Self {
        SecondForm { on: false, mode: ModeId("ais"), freq: 162.0e6, audio: false }
    }
}

impl SecondForm {
    /// The engine's second mode (None: off).
    pub fn spec(&self) -> Option<SecondSpec> {
        self.on.then_some(SecondSpec { mode: self.mode, freq: self.freq, audio: self.audio, call: false })
    }

    /// Repair a value from an old or a hand-edited settings file.
    pub fn sanitized(mut self) -> Self {
        match crate::settings::known_mode(self.mode) {
            Some(m) => self.mode = m,
            None => self = SecondForm::default(),
        }
        if !self.freq.is_finite() || self.freq <= 0.0 {
            self.freq = registry::info(self.mode).map_or(100e6, |i| i.default_frequency);
        }
        self
    }
}

/// State of the Tuner section between frames.
#[derive(Default)]
pub struct TunerUi {
    second_search: String,
    /// The mode list in the Second mode pop-up is open.
    second_list: bool,
    /// The frequency of the second mode, when it is the default of a mode that was picked before.
    second_default: Option<Hz>,
    /// The height of its content with the list closed.
    closed_height: f32,
}

/// Fewest rows that the mode list in the pop-up shows beside the rest of the pop-up.
const LIST_ROWS: f32 = 4.0;

impl TunerUi {
    /// The height of the mode list in a pop-up with `room` for its content, and if the list takes the place of the rest
    /// of the pop-up: on a phone where only few rows fit beside it.
    fn list_room(&self, ui: &Ui, room: f32) -> (f32, bool) {
        let around = around_inline(ui);
        let beside = room - self.closed_height - around;
        let row = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
        if !is_touch(ui) {
            (beside.clamp(110.0, 260.0), false)
        } else if beside >= LIST_ROWS * row {
            (beside.min(300.0), false)
        } else {
            // the button that closes the list stays
            ((room - row - around).max(row), true)
        }
    }
}

/// Rates offered when the radio does not give its list.
pub(crate) const COMMON_RATES: [f64; 9] = [0.25e6, 1.024e6, 1.4e6, 1.8e6, 1.92e6, 2.048e6, 2.4e6, 2.56e6, 3.2e6];

/// "2.4 Msps", "250 ksps".
pub fn msps(r: f64) -> String {
    if !r.is_finite() || r <= 0.0 {
        return "--".to_owned();
    }
    let (v, unit) = if r >= 1e6 { (r / 1e6, "Msps") } else { (r / 1e3, "ksps") };
    let t = format!("{v:.3}");
    let t = t.trim_end_matches('0').trim_end_matches('.');
    format!("{t} {unit}")
}

/// The RATE row.
pub fn rate_row(ui: &mut Ui, s: &mut Settings, snap: &Snapshot, active: Option<&SourceKind>, out: &mut Vec<Command>) {
    // A pending edit to Source must not change the live radio's profile.
    let configured = if active.is_none() { s.source.to_kind().ok() } else { None };
    let source = active.or(configured.as_ref());
    let radio = matches!(source, Some(SourceKind::RtlUsb { .. } | SourceKind::RtlTcp { .. } | SourceKind::Device { .. }));
    let live = radio && snap.running && snap.sample_rate.is_finite() && snap.sample_rate > 0.0;
    let usable = source.and_then(|kind| {
        let profile = rusty_air_sdr_scan::fastscan::radio_for_source(kind);
        (!matches!(profile.id.as_str(), "generic" | "bandsim")).then_some(profile.usable_frac)
    });
    let hf_plus = matches!(source, Some(SourceKind::Device { driver, .. }) if driver == "airspyhf");
    let rate_and_width = |r: f64| {
        let width = if hf_plus {
            rusty_air_sdr_sdr::airspyhf::band::usable_hz(r, false, -rusty_air_sdr_sdr::airspyhf::IF_SHIFT_HZ)
                .map(|(lo, hi)| f64::from(hi - lo))
        } else {
            usable.map(|fraction| r * fraction)
        };
        match width {
            Some(width) => format!("{} · {} usable", msps(r), step_text(width)),
            None => msps(r),
        }
    };
    let decim = f64::from(s.radio.decimation());
    let auto = if live && snap.rate_request.is_none() {
        snap.sample_rate / decim
    } else if snap.auto_rate > 0.0 {
        snap.auto_rate
    } else {
        registry::info(s.mode).map_or(2.4e6, |i| i.source_rate)
    };
    let phone = crate::widgets::sheet::area(ui.ctx()).is_some();
    ui.horizontal(|ui| {
        if phone {
            ui.spacing_mut().interact_size.y = crate::widgets::phone_bar::TOUCH_H;
        }
        let l = ui.weak("RATE");
        let shown = match s.sample_rate {
            Some(r) => msps(r),
            None => format!("Auto ({})", msps(auto)),
        };
        let rates: &[f64] = if snap.rates.is_empty() { &COMMON_RATES } else { &snap.rates };
        let mut pick = None;
        egui::ComboBox::from_id_salt("side-rate")
            .selected_text(shown)
            .width(140.0)
            .show_ui(ui, |ui| {
                if ui.selectable_label(s.sample_rate.is_none(), format!("Auto ({})", msps(auto))).clicked() {
                    pick = Some(None);
                }
                for &hardware in rates {
                    // The driver lists hardware rates. The engine multiplies
                    // the requested base rate by the decimation on open.
                    let r = hardware / decim;
                    let sel = s.sample_rate.is_some_and(|c| (c - r).abs() <= 1.0);
                    if ui.selectable_label(sel, rate_and_width(hardware)).clicked() {
                        pick = Some(Some(r));
                    }
                }
                ui.separator();
                if ui.selectable_label(false, "Manual…").clicked() {
                    let start = s.sample_rate.map_or_else(String::new, |r| format!("{}", r / 1e6));
                    ui.data_mut(|d| d.insert_temp(manual_id(), start));
                }
            })
            .response
            .labelled_by(l.id)
            .on_hover_text("Auto requests the mode's preferred rate. Higher rates show more spectrum and use more USB bandwidth and CPU time.");
        if let Some(p) = pick
            && p != s.sample_rate
        {
            s.sample_rate = p;
            out.push(Command::SetSampleRate(p));
        }
        if decim > 1.0 {
            ui.weak(format!("×{decim}"));
        }
    });
    if live {
        let live_width = match snap.usable {
            Some((lo, hi)) if hi > lo => format!("{} · {} usable", msps(snap.sample_rate), step_text(hi - lo)),
            _ => rate_and_width(snap.sample_rate),
        };
        ui.label(format!("Live {live_width}"));
        ui.weak("Changing the rate reopens the radio.");
    }
    // "Manual…": a typed rate in Msps
    if let Some(mut buf) = ui.data(|d| d.get_temp::<String>(manual_id())) {
        let mut done = false;
        ui.horizontal(|ui| {
            if phone {
                ui.spacing_mut().interact_size.y = crate::widgets::phone_bar::TOUCH_H;
            }
            let l = ui.weak("Rate");
            let r = ui.add(egui::TextEdit::singleline(&mut buf).desired_width(70.0).hint_text("2.4")).labelled_by(l.id);
            ui.weak("Msps");
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.button("Set").clicked() || enter)
                && let Some(rate) = manual_rate(&buf)
            {
                if s.sample_rate != Some(rate) {
                    s.sample_rate = Some(rate);
                    out.push(Command::SetSampleRate(Some(rate)));
                }
                done = true;
            }
            done |= ui.button("Cancel").clicked();
        });
        ui.data_mut(|d| {
            if done {
                d.remove::<String>(manual_id());
            } else {
                d.insert_temp(manual_id(), buf);
            }
        });
    }
    if let Some(n) = &snap.rate_note {
        ui.colored_label(ui.visuals().warn_fg_color, n);
    }
}

fn manual_id() -> egui::Id {
    egui::Id::unique("side-rate-manual")
}

/// A typed rate in Msps ("2.4"), from 1 ksps to 100 Msps.
pub fn manual_rate(text: &str) -> Option<f64> {
    let v = text.trim().replace(',', ".").parse::<f64>().ok()? * 1e6;
    (v.is_finite() && (1e3..=100e6).contains(&v)).then_some(v)
}

/// Part of the captured band that a second channel must be in (as the
/// engine checks it).
const SECOND_FIT: f64 = 0.45;

/// Says if a second channel at `freq` fits in the captured band (Ok) or
/// not (Err), before Run.
pub fn second_fit(center: Hz, rate: f64, freq: Hz) -> Result<String, String> {
    let d = (freq - center) / 1e6;
    if rate > 0.0 && (freq - center).abs() <= SECOND_FIT * rate {
        Ok(format!("Fits: {d:.3} MHz from the centre of the {} capture", msps(rate)))
    } else {
        Err(format!("Does not fit: {d:.3} MHz from the centre; the {} capture reaches {:.3} MHz", msps(rate), SECOND_FIT * rate / 1e6))
    }
}

/// The modes that are on the same channels everywhere: their default frequency is the only one where they decode. The
/// others with a default on one channel (ACARS, APRS, POCSAG) have more channels, or another one in each region.
const FIXED: [ModeId; 2] = [ModeId("ais"), ModeId("adsb")];

/// The frequency of the second mode after its mode went to `new`, and if the user chose it (`chosen`: that of `freq`).
/// One that `fits` in the captured band stays: the default of the new mode is mostly elsewhere, and a second mode that
/// runs would stop. The default comes in place of a frequency that does not fit, and, when it fits itself, of one that
/// the user did not choose or where the new mode decodes nothing ([`FIXED`]). When neither fits, the user's own stays.
fn freq_for(new: ModeId, freq: Hz, chosen: bool, fits: impl Fn(Hz) -> bool) -> (Hz, bool) {
    let Some(d) = registry::info(new).map(|i| i.default_frequency) else { return (freq, chosen) };
    let own = chosen && !FIXED.contains(&new);
    let stays = if fits(d) { fits(freq) && own } else { fits(freq) || own };
    if stays { (freq, chosen) } else { (d, false) }
}

/// The content of the Second mode pop-up, in `room` points of height. `tuned`: the centre and the rate of the capture.
fn second_popup(ui: &mut Ui, f: &mut SecondForm, snap: &Snapshot, t: &mut TunerUi, (center, rate): (Hz, f64), room: f32) {
    let was_open = t.second_list;
    let (height, alone) = t.list_room(ui, room);
    let alone = alone && was_open;
    if !alone {
        ui.weak("A second receiver decodes from the same samples as the first mode; its sound stays off unless chosen.");
        ui.label("Mode");
    }
    let old = f.mode;
    if mode_picker_inline(ui, "second-mode-picker", &mut f.mode, &mut t.second_search, &mut t.second_list, height) {
        let is = |d: Option<Hz>| d.is_some_and(|d| (d - f.freq).abs() <= 1.0);
        let chosen = !is(registry::info(old).map(|i| i.default_frequency)) && !is(t.second_default);
        let (freq, chosen) = freq_for(f.mode, f.freq, chosen, |hz| second_fit(center, rate, hz).is_ok());
        f.freq = freq;
        t.second_default = (!chosen).then_some(freq);
    }
    if alone {
        return;
    }
    ui.horizontal(|ui| {
        let mut mhz = f.freq / 1e6;
        let d = ui.add(egui::DragValue::new(&mut mhz).speed(0.001).max_decimals(4).range(0.001..=100_000.0));
        if d.changed() {
            f.freq = mhz * 1e6;
            t.second_default = None;
        }
        d.labelled_by(ui.label("MHz").id);
    });
    ui.checkbox(&mut f.audio, "Play its sound");
    match second_fit(center, rate, f.freq) {
        Ok(t) => ui.weak(t),
        Err(t) => ui.colored_label(ui.visuals().warn_fg_color, t),
    };
    ui.horizontal(|ui| {
        if ui.button("Run").clicked() {
            f.on = true;
        }
        if ui.add_enabled(f.on, egui::Button::new("Off")).clicked() {
            f.on = false;
        }
    });
    if let Some(n) = &snap.second.note {
        ui.colored_label(ui.visuals().warn_fg_color, n);
    }
    if snap.second.active {
        let st = &snap.second.status;
        let text = if st.text.is_empty() { String::new() } else { format!(", {}", st.text) };
        ui.weak(format!(
            "Running: {}level {:.1} dBFS, {} decodes{text}",
            if st.locked { "locked, " } else { "" },
            st.level_db,
            st.decodes
        ));
    }
    if !was_open && !t.second_list {
        t.closed_height = ui.min_rect().height();
    }
}

/// The Second mode button and its pop-up.
pub fn second_mode(ui: &mut Ui, s: &mut Settings, snap: &Snapshot, t: &mut TunerUi, out: &mut Vec<Command>) {
    // for the same check the engine makes: what the radio runs at (or will)
    let tuned = if snap.sample_rate > 0.0 { (snap.center, snap.sample_rate) } else { (s.center, registry::info(s.mode).map_or(0.0, |i| i.source_rate)) };
    let f = &mut s.second;
    let name = registry::info(f.mode).map_or(f.mode.0, |i| i.name);
    let label = if f.on { format!("Second: {name} {:.3} MHz", f.freq / 1e6) } else { "Second mode".to_owned() };
    let phone = crate::widgets::sheet::area(ui.ctx()).is_some();
    let button = if phone { egui::Button::new(label).min_size(egui::vec2(0.0, TOUCH_H)) } else { egui::Button::new(label).small() };
    let resp = ui
        .add(button)
        .on_hover_text("Decode a second mode from the same radio samples.\nIts frequency must lie inside the band the radio captures.");
    let before = f.clone();
    let popup = egui::Popup::from_toggle_button_response(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let shown = popup.show(|ui| {
        crate::widgets::sheet::phone(ui);
        ui.set_max_width((ui.ctx().content_rect().width() - 32.0).clamp(200.0, 380.0));
        // the pop-up is not higher than the free part of the screen: what does not fit scrolls
        let room = ui.ctx().content_rect().height() - egui::Frame::popup(ui.style()).total_margin().sum().y;
        egui::ScrollArea::vertical().id_salt("second-mode").max_height(room).min_scrolled_height(room).show(ui, |ui| {
            second_popup(ui, f, snap, t, tuned, room);
        });
    });
    if shown.is_none() {
        t.second_list = false; // the pop-up opens with the list closed
    }
    // a running second mode follows its changes at once; a stopped one waits for Run
    if *f != before && (f.on || before.on) {
        out.push(Command::SetSecondMode(f.spec()));
    }
    if f.on
        && let Some(n) = &snap.second.note
    {
        ui.colored_label(ui.visuals().warn_fg_color, n);
    }
}
