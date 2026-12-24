// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The top bar and the tab bar of the phone layout (`app::mobile`).
//!
//! The top bar has the same parts as the top bar of the desktop layout
//! (`toolbar`), in two short rows that fit a phone in portrait: Start/Stop,
//! the frequency and the star; then the mode, the state and the volume.
//! The tab bar is at the bottom of the screen, where a thumb reaches it.

use crate::settings::Settings;
use crate::widgets::cleanup_popup::cleanup_button;
use crate::widgets::icons::{Icon, icon_button};
use crate::widgets::toolbar::{ToolbarOut, ToolbarState, freq_display, star_button};
use egui::{Color32, RichText, Ui, vec2};
use rusty_air_sdr_modes::registry;

/// Height of a button of the phone bars (points): a finger needs 44 or more.
pub const TOUCH_H: f32 = 46.0;

/// Makes the buttons, lists and toggles of `ui` finger-sized (the parts of
/// the desktop panels that the phone layout shows as they are).
pub fn touch_sized(ui: &mut Ui) {
    ui.spacing_mut().interact_size.y = TOUCH_H;
    ui.spacing_mut().button_padding = vec2(12.0, 12.0);
}

/// True in a `touch_sized` ui.
pub fn is_touch(ui: &Ui) -> bool {
    ui.spacing().interact_size.y >= TOUCH_H
}

/// A small button on the desktop; in a `touch_sized` ui a button of full
/// height (a small button ignores the height a finger needs).
pub fn small_button(ui: &mut Ui, text: &str) -> egui::Response {
    if is_touch(ui) { ui.button(text) } else { ui.small_button(text) }
}

/// In a wrapping row: begins a new line when a name and its control (`width` together) do not fit on this one.
pub fn keep_together(ui: &mut Ui, width: f32) {
    if ui.available_size_before_wrap().x < width.min(ui.max_rect().width()) {
        ui.end_row();
    }
}

/// The tabs at the bottom of the phone layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PhoneTab {
    /// The spectrum and the waterfall.
    #[default]
    Spectrum,
    /// The radio: source, gain, tuner, display.
    Radio,
    /// The mode list.
    Modes,
    /// What the mode gives: the right panel of the desktop.
    Results,
    /// The other pages, the menus and the settings.
    More,
}

impl PhoneTab {
    pub const ALL: [PhoneTab; 5] = [PhoneTab::Spectrum, PhoneTab::Radio, PhoneTab::Modes, PhoneTab::Results, PhoneTab::More];

    pub fn name(self) -> &'static str {
        match self {
            PhoneTab::Spectrum => "Spectrum",
            PhoneTab::Radio => "Radio",
            PhoneTab::Modes => "Modes",
            PhoneTab::Results => "Results",
            PhoneTab::More => "More",
        }
    }

    fn tip(self) -> &'static str {
        match self {
            PhoneTab::Spectrum => "The spectrum and the waterfall",
            PhoneTab::Radio => "The radio: source, gain, tuner and display",
            PhoneTab::Modes => "Choose the mode",
            PhoneTab::Results => "What the mode receives (calls, decodes, text, pictures), its reception and its settings",
            PhoneTab::More => "Transmit, Ham, Scan, the menus and the settings",
        }
    }
}

/// What the phone top bar asks for, more than the desktop top bar.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct PhoneBarOut {
    pub bar: ToolbarOut,
    /// The mode name was pressed: show the mode list.
    pub open_modes: bool,
}

/// A window this wide (points) has the two rows of the top bar side by
/// side: a phone on its side.
const ONE_ROW_WIDTH: f32 = 640.0;

/// The top bar of the phone layout.
pub fn phone_bar(ui: &mut Ui, s: &mut Settings, st: &ToolbarState<'_>) -> PhoneBarOut {
    let mut out = PhoneBarOut::default();
    ui.add_space(4.0);
    if ui.available_width() >= ONE_ROW_WIDTH {
        ui.horizontal(|ui| {
            tune_row(ui, st, &mut out);
            ui.separator();
            mode_row(ui, s, st, &mut out);
        });
    } else {
        ui.horizontal(|ui| tune_row(ui, st, &mut out));
        ui.horizontal(|ui| mode_row(ui, s, st, &mut out));
    }
    ui.add_space(2.0);
    out
}

/// Start/Stop, the frequency and the star.
fn tune_row(ui: &mut Ui, st: &ToolbarState<'_>, out: &mut PhoneBarOut) {
    let (label, icon, fill) =
        if st.running { ("Stop", Icon::Stop, Color32::from_rgb(200, 55, 50)) } else { ("Start", Icon::Play, Color32::from_rgb(40, 140, 70)) };
    if icon_button(ui, icon, label, false, false, vec2(52.0, TOUCH_H), Some((fill, Color32::WHITE))).clicked() {
        if st.running {
            out.bar.stop = true;
        } else {
            out.bar.start = true;
        }
    }
    // the digits are 250 points wide: a narrow phone scrolls them sideways
    egui::ScrollArea::horizontal().id_salt("phone-freq").max_width((ui.available_width() - 34.0).max(80.0)).show(ui, |ui| {
        let mut listen = st.listen;
        if freq_display(ui, &mut listen, ui.make_persistent_id("phone-digits")) {
            out.bar.tune = Some(listen);
        }
    });
    if star_button(ui, st.starred).clicked() {
        out.bar.star = true;
    }
}

/// The mode, the state and the volume.
fn mode_row(ui: &mut Ui, s: &mut Settings, st: &ToolbarState<'_>, out: &mut PhoneBarOut) {
    let name = RichText::new(registry::name(s.mode)).strong();
    if ui.add(egui::Button::new(name).min_size(vec2(0.0, 34.0))).on_hover_text("Choose the mode").clicked() {
        out.open_modes = true;
    }
    st.state.phone_label(ui);
    if st.recording {
        ui.colored_label(Color32::from_rgb(220, 60, 50), RichText::new("REC").strong());
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        cleanup_button(ui, &mut s.cleanup, &mut s.cleanup_advanced, s.mode, st.cleanup);
        let icon = if s.muted { Icon::SpeakerOff } else { Icon::Speaker };
        // right to left: the slider first, then the mute button on its left
        ui.spacing_mut().slider_width = (ui.available_width() - 48.0).clamp(40.0, 160.0);
        ui.add_enabled(!s.muted, egui::Slider::new(&mut s.volume, 0.0..=1.0).show_value(false)).on_hover_text(format!("Volume {:.0} %", s.volume * 100.0));
        if icon_button(ui, icon, "Mute", false, s.muted, vec2(40.0, 34.0), None).clicked() {
            s.muted = !s.muted;
        }
    });
}

/// The tab bar at the bottom of the phone layout: equal buttons over the
/// whole width. Returns the tab that was pressed. `selected`: None when a
/// page of the More tab (Transmit, Ham, Scan) is on the screen.
pub fn phone_tabs(ui: &mut Ui, selected: PhoneTab) -> Option<PhoneTab> {
    let mut picked = None;
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        let n = PhoneTab::ALL.len() as f32;
        let gap = 2.0;
        ui.spacing_mut().item_spacing.x = gap;
        // the buttons touch each other; more padding pushes "More" off a small phone
        ui.spacing_mut().button_padding.x = 1.0;
        let w = ((ui.available_width() - gap * (n - 1.0)) / n).floor().max(40.0);
        for t in PhoneTab::ALL {
            let text = RichText::new(t.name()).size(13.0);
            let b = egui::Button::selectable(t == selected, text).min_size(vec2(w, TOUCH_H));
            if ui.add_sized(vec2(w, TOUCH_H), b).on_hover_text(t.tip()).clicked() {
                picked = Some(t);
            }
        }
    });
    ui.add_space(2.0);
    picked
}
