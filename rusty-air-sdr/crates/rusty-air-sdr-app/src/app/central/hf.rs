// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Fine tuning while listening to one signal, shared by both spectrum layouts.

use super::{Band, RustyAirSdrApp};
use crate::widgets::phone_bar::TOUCH_H;
use egui::{Button, DragValue, Ui};
use rusty_air_sdr_core::{ModeId, ParamKind};

impl RustyAirSdrApp {
    pub(super) fn hf_controls(&mut self, ui: &mut Ui, band: Band) {
        if rusty_air_sdr_tools::autotune::samples(self.s.mode).is_none() {
            return;
        }
        let mut reason = None;
        ui.horizontal_wrapped(|ui| {
            if self.mobile.on {
                ui.spacing_mut().interact_size = egui::vec2(TOUCH_H, TOUCH_H);
                ui.spacing_mut().item_spacing.x = 4.0;
            }
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            if self.s.mode.0 == "nfm" {
                reason = self.auto_tune_button(ui);
                return;
            }
            let dial = band.center + self.s.offset;
            let mut hz = dial.round();
            let down = ui.button("−10 Hz").clicked();
            let label = ui.label("Tune");
            let edited = ui
                .add(DragValue::new(&mut hz).fixed_decimals(0).suffix(" Hz").update_while_editing(false))
                .labelled_by(label.id)
                .changed();
            let up = ui.button("+10 Hz").clicked();
            if down || up || edited {
                let target = if down { dial - 10.0 } else if up { dial + 10.0 } else { hz };
                self.tune_to_in_band(target.max(0.0), false, band);
            }

            reason = self.auto_tune_button(ui);
            // Keep the three mode choices together on a narrow spectrum.
            if self.mobile.on || ui.available_size_before_wrap().x < 300.0 {
                ui.end_row();
            }
            for (mode, name) in [(ModeId("lsb"), "LSB"), (ModeId("am"), "AM"), (ModeId("usb"), "USB")] {
                let active = self.s.mode == mode;
                if ui.add(Button::new(name).selected(active).min_size(ui.spacing().interact_size)).clicked() && !active {
                    // Unlike a normal mode pick, keep listening at this dial frequency.
                    self.s.mode = mode;
                    self.mode_changed();
                }
            }
            self.hf_filter(ui);
        });
        if self.mobile.on && let Some(why) = reason {
            ui.weak(why);
        }
    }

    fn hf_filter(&mut self, ui: &mut Ui) {
        let mode = self.s.mode;
        let params = &self.snap.params;
        if self.snap.mode != Some(mode) || params.iter().any(|p| p.key == "detector" && p.value == "CW") {
            return;
        }
        let (key, name, unit, speed) = if mode.0 == "am" {
            ("bandwidth_khz", "Bandwidth", " kHz", 0.05)
        } else {
            ("high_cut_hz", "High cut", " Hz", 10.0)
        };
        let Some(p) = params.iter().find(|p| p.key == key) else { return };
        let ParamKind::Float { min, max } = p.kind else { return };
        let Some(mut value) = self.live_filter().filter(|(k, _)| *k == key).map(|(_, v)| v)
            .or_else(|| p.value.parse::<f64>().ok().filter(|v| v.is_finite())) else { return };
        let label = ui.label(name);
        let changed = ui.push_id(("hf", mode.0, key), |ui| {
            ui.add(DragValue::new(&mut value).speed(speed).range(min..=max).suffix(unit).update_while_editing(false))
                .labelled_by(label.id)
                .changed()
        }).inner;
        if changed {
            self.set_param(key.into(), value.to_string());
        }
    }
}
