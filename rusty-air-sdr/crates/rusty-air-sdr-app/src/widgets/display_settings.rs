// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The settings of the spectrum and the waterfall, each drawn by one
//! function. Settings > Spectrum and waterfall holds them all; the pop-up
//! of the spectrum header (the phone's Display) holds the few used while
//! looking at a signal, drawn by the same functions. The levels, the
//! automatic levels and the noise floor also have the slider strip beside
//! the spectrum. Lists, not combo boxes: egui keeps one pop-up open, so a
//! combo box in the spectrum pop-up would close it.

use super::waterfall_look::{BELOW_DB, DEFAULT_BELOW_DB, FLOOR_HELP, MAX_SMOOTH_S, SPAN_DB, WfLook};
use super::waterfall_rate::{ROW_RATES, RowCombine, rate_text};
use crate::colormap::ColorMap;
use crate::settings::{FFT_SIZES, Settings};
use egui::{Response, Ui};

/// Where a control is drawn. In the pop-up each control carries its name;
/// in a Settings row the name is beside it (desktop) or over it (phone).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Popup,
    Row,
}

/// The name over a control, in the pop-up only.
fn title(ui: &mut Ui, place: Place, text: &str) {
    if place == Place::Popup {
        ui.label(text);
    }
}

/// A switch: with its name in the pop-up, without it (but named for screen
/// readers and tests) in a Settings row.
fn switch(ui: &mut Ui, place: Place, on: &mut bool, name: &str) -> Response {
    match place {
        Place::Popup => ui.checkbox(on, name),
        Place::Row => super::named_checkbox(ui, on, name),
    }
}

/// One of `items` (value, name, help): a list wrapped to the width in the
/// pop-up (a combo box would close it), a combo box in a Settings row (a
/// wrapped list in a grid cell stretches the next row). True on a change.
fn choice<T: PartialEq + Copy>(ui: &mut Ui, place: Place, salt: &str, items: &[(T, String, &str)], value: &mut T) -> bool {
    let mut picked = None;
    let add = |ui: &mut Ui| {
        for (v, name, help) in items {
            let r = ui.selectable_label(*v == *value, name.as_str());
            if (if help.is_empty() { r } else { r.on_hover_text(*help) }).clicked() {
                picked = Some(*v);
            }
        }
    };
    match place {
        Place::Popup => {
            ui.horizontal_wrapped(add);
        }
        Place::Row => {
            let now = items.iter().find(|(v, ..)| *v == *value).map_or(String::new(), |(_, n, _)| n.clone());
            // high enough for the whole list with the phone's touch-sized rows
            egui::ComboBox::from_id_salt(salt).selected_text(now).height(420.0).show_ui(ui, add);
        }
    }
    if let Some(v) = picked {
        *value = v;
    }
    picked.is_some()
}

/// The help of the FFT size.
pub const FFT_HELP: &str =
    "More bins separate nearby signals. Use fewer for a quicker response. Automatic follows the sample rate and uses 8192 bins in Low power mode.";

/// The FFT size of the spectrum, with "Automatic".
pub fn fft_size(ui: &mut Ui, place: Place, s: &mut Settings) {
    title(ui, place, "FFT size");
    let mut items = vec![(None, "Automatic".to_owned(), FFT_HELP)];
    items.extend(FFT_SIZES.map(|n| (Some(n), n.to_string(), FFT_HELP)));
    let mut now = if s.prefs.fft_auto { None } else { Some(s.fft_size) };
    if choice(ui, place, "ds-fft", &items, &mut now) {
        match now {
            None => s.prefs.fft_auto = true,
            Some(n) => (s.fft_size, s.prefs.fft_auto) = (n, false),
        }
    }
}

/// The colours of the waterfall.
pub fn colours(ui: &mut Ui, place: Place, s: &mut Settings) {
    title(ui, place, "Colours");
    let items: Vec<_> = ColorMap::ALL.iter().map(|&m| (m, m.name().to_owned(), "")).collect();
    choice(ui, place, "ds-colours", &items, &mut s.colormap);
}

pub fn peak_hold(ui: &mut Ui, place: Place, s: &mut Settings) -> Response {
    switch(ui, place, &mut s.peak_hold, "Peak hold").on_hover_text("Keep the highest level of each frequency as a second line")
}

pub fn labels(ui: &mut Ui, place: Place, s: &mut Settings) -> Response {
    switch(ui, place, &mut s.show_labels, "Labels").on_hover_text("Show the channel and saved memories on the spectrum")
}

pub fn middle_80(ui: &mut Ui, place: Place, s: &mut Settings) -> Response {
    use crate::settings::SourceType;
    let r = switch(ui, place, &mut s.prefs.middle_80, "Use middle 80%")
        .on_hover_text("Show up to 80% of a live radio’s bandwidth, inside its usable filter edges. Scroll or drag to retune. Full view keeps the edges hidden. IQ files use their full width.");
    if r.changed() && !matches!(s.source.kind, SourceType::TestSignal | SourceType::File) {
        s.zoom = 1.0;
    }
    r
}

pub fn bands(ui: &mut Ui, place: Place, s: &mut Settings) -> Response {
    switch(ui, place, &mut s.show_bands, "Band plan").on_hover_text("Show the uses of frequency ranges above the spectrum")
}

pub fn faint_marks(ui: &mut Ui, place: Place, s: &mut Settings) -> Response {
    switch(ui, place, &mut s.faint_marks, "Mark faint signals").on_hover_text(super::faint_marks::SWITCH_HELP)
}

pub fn auto_levels(ui: &mut Ui, place: Place, s: &mut Settings) -> Response {
    switch(ui, place, &mut s.auto_range, "Automatic levels")
        .on_hover_text("The levels follow the noise floor (also the auto button beside the spectrum)")
}

/// Min and Max of a picture, by hand (off with automatic levels).
pub fn levels(ui: &mut Ui, auto: bool, min: &mut f32, max: &mut f32) {
    ui.add_enabled_ui(!auto, |ui| {
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(min).range(-200.0..=0.0).prefix("Min ").suffix(" dB"));
            ui.add(egui::DragValue::new(max).range(-200.0..=20.0).prefix("Max ").suffix(" dB"));
        })
        .response
        .on_disabled_hover_text("Turn Automatic levels off to set the levels by hand");
    });
}

/// The averaging of the spectrum line.
pub fn averaging(ui: &mut Ui, place: Place, s: &mut Settings) {
    title(ui, place, "Spectrum averaging");
    ui.add(
        egui::Slider::new(&mut s.spec_avg_s, 0.0..=super::spectrum_avg::MAX_AVG_S)
            .custom_formatter(|v, _| if v < 0.005 { "off".to_owned() } else { format!("{v:.2} s") })
            .step_by(0.05),
    )
    .on_hover_text("Extra averaging for the trace. Try 0.15 s for a steadier noise floor or turn it off to see short bursts faster. The waterfall has its own response.");
}

/// The "Noise floor": the lift of the noise over the default, read from
/// `WfLook::below_db` (`WfLook::floor_lift`). Works with automatic levels.
pub fn noise_floor(ui: &mut Ui, place: Place, s: &mut Settings) {
    let w = &mut s.waterfall;
    title(ui, place, "Noise floor");
    let mut lift = w.below_db - DEFAULT_BELOW_DB;
    let r = ui
        .add_enabled(
            s.auto_range,
            egui::Slider::new(&mut lift, (BELOW_DB.0 - DEFAULT_BELOW_DB)..=(BELOW_DB.1 - DEFAULT_BELOW_DB))
                .custom_formatter(|v, _| format!("{v:+.1} dB"))
                .step_by(0.5),
        )
        .on_hover_text(FLOOR_HELP)
        .on_disabled_hover_text("Turn on Automatic levels, or set Min by hand");
    if r.changed() {
        w.below_db = (lift + DEFAULT_BELOW_DB).clamp(BELOW_DB.0, BELOW_DB.1);
    }
}

/// How many dB the waterfall colours span (automatic levels).
pub fn contrast(ui: &mut Ui, place: Place, s: &mut Settings) {
    title(ui, place, "Waterfall contrast");
    ui.add_enabled(s.auto_range, egui::Slider::new(&mut s.waterfall.span_db, SPAN_DB.1..=SPAN_DB.0).suffix(" dB").step_by(1.0))
        .on_hover_text("How many dB the colours span over the noise. Fewer dB: a weak signal stands out more brightly; strong ones reach the top colour sooner.")
        .on_disabled_hover_text("Turn on Automatic levels, or set Min and Max by hand");
}

pub fn per_row(ui: &mut Ui, place: Place, s: &mut Settings) {
    let auto = s.auto_range;
    ui.add_enabled_ui(auto, |ui| {
        switch(ui, place, &mut s.waterfall.per_row, "Levels per row")
            .on_hover_text("Each waterfall row takes its colours from its own noise floor: after a gain change a weak signal shows at once and the older rows keep their colours. The scale then reads dB over the floor. Off: one range for the whole view, which follows the floor slowly.")
            .on_disabled_hover_text("Turn on Automatic levels");
    });
}

pub fn smoothing(ui: &mut Ui, place: Place, s: &mut Settings) {
    title(ui, place, "Waterfall smoothing");
    ui.add(
        egui::Slider::new(&mut s.waterfall.smooth_s, 0.0..=MAX_SMOOTH_S)
            .custom_formatter(|v, _| if v < 0.005 { "off".to_owned() } else { format!("{v:.2} s") })
            .step_by(0.05),
    )
    .on_hover_text("Averages each row with the rows before it: the noise gets smoother and a weak steady signal shows as a line. Short bursts are smeared over a few rows.");
}

/// The speed of the waterfall, and what a slower row holds.
pub fn speed(ui: &mut Ui, place: Place, s: &mut Settings) {
    let w: &mut WfLook = &mut s.waterfall;
    if place == Place::Popup {
        ui.label("Waterfall speed").on_hover_text(SPEED_HELP);
    }
    ui.vertical(|ui| {
        let items: Vec<_> = ROW_RATES.iter().map(|&r| (r, rate_text(r), SPEED_HELP)).collect();
        choice(ui, place, "ds-speed", &items, &mut w.row_rate);
        if w.row_rate > 0.0 {
            ui.horizontal_wrapped(|ui| {
                ui.label("Each row holds");
                ui.selectable_value(&mut w.combine, RowCombine::Peak, "Peaks")
                    .on_hover_text("The highest level of each frequency in the row's time: a short burst still shows");
                ui.selectable_value(&mut w.combine, RowCombine::Mean, "Average")
                    .on_hover_text("The mean power of the row's time: smoother noise, a weak steady signal stands out; short bursts fade");
            });
        }
    });
}

const SPEED_HELP: &str = "Rows a second. Slower keeps more time on the screen, for watching a band; no frame is dropped, each row holds all the frames of its time.";
