// SPDX-License-Identifier: GPL-3.0-or-later

//! Listening to a voice or Morse. The controls here use the mode's own
//! parameters, as do the sliders on the phone and the draggable edges.

use super::{RustyAirSdrApp, Tab, central::hz_text};
use crate::channel_width::{is_live, text};
use crate::widgets::{phone_bar::{PhoneTab, touch_sized}, spectrum::Band, view::FreqView};
use egui::{Button, ScrollArea, Ui};
use rusty_air_sdr_core::{ModeId, Param};

impl RustyAirSdrApp {
    /// Frame a narrow filter without losing the dial frequency. On the
    /// smallest screens leave enough of the plot for the existing handles.
    pub(super) fn filter_bar(&mut self, ui: &mut Ui, band: Band) {
        let mode = self.s.mode;
        if self.identify_tool || !self.channel_params().iter().any(|p| is_live(mode, &p.key)) {
            return;
        }
        let phone = self.mobile.on;
        let ssb = matches!(mode.0, "usb" | "lsb");
        if phone && ui.available_height() < 235.0 {
            return;
        }
        let (lo, hi) = self.channel_band();
        let width = hi - lo;
        if width <= 0.0 {
            return;
        }
        let max = self.max_zoom();
        ui.horizontal_wrapped(|ui| {
            if phone {
                touch_sized(ui);
                ui.spacing_mut().button_padding.x = 6.0;
                ui.spacing_mut().item_spacing.x = 4.0;
            }
            let caption = format!("Filter {}", hz_text(width));
            if ssb && (phone || self.tab != Tab::Params) {
                if ui.button(caption).clicked() {
                    self.tab = Tab::Params;
                    if phone {
                        self.show_phone_tab(PhoneTab::Results);
                    }
                }
            } else {
                ui.monospace(caption);
            }
            let target = FreqView {
                zoom: (band.rate / (width * 4.0)) as f32,
                pan: band.center + self.s.offset + (lo + hi) * 0.5 - self.view_band(band).center,
            }.clamped(band, max);
            let fits = self.s.zoom == target.zoom && self.view_pan == target.pan;
            if max > 1.0 && ui.add_enabled(!fits, Button::new("Zoom to filter"))
                .on_disabled_hover_text("The view already fits the filter.")
                .on_hover_text("Centre the view on the filter, then drag its blue handles.").clicked()
            {
                self.set_view(target);
            }
            if ssb {
                for (step, name) in [(-10.0, "−10 Hz"), (10.0, "+10 Hz")] {
                    if ui.add(Button::new(name)).on_hover_text("Fine-tune the pitch without changing the tuning step.").clicked() {
                        self.tune_to(band.center + self.s.offset + step, false);
                    }
                }
            }
            if !phone && ui.available_width() > 155.0 {
                ui.weak("Drag the blue handles");
            }
        });
    }

    fn sideband_param(&mut self, ui: &mut Ui, p: &Param) {
        let w = ui.available_width();
        ui.horizontal_wrapped(|ui| {
            if let Some(value) = self.params.in_row(ui, self.s.mode, p, w, None) {
                self.set_param(p.key.clone(), value);
            }
        });
    }

    pub(super) fn sideband_settings(&mut self, ui: &mut Ui) {
        let mode = self.s.mode;
        let params = self.channel_params().into_owned();
        let cw = text(&params, "detector") == Some("CW");
        let (lo, hi) = self.channel_band();
        ScrollArea::vertical().id_salt("ssb-settings").show(ui, |ui| {
            if self.mobile.on {
                touch_sized(ui);
                ui.spacing_mut().button_padding.x = 8.0;
            }
            let mut next = mode;
            ui.horizontal_wrapped(|ui| {
                ui.label("Sideband");
                ui.selectable_value(&mut next, ModeId("lsb"), "LSB");
                ui.selectable_value(&mut next, ModeId("usb"), "USB");
            });
            if next != mode {
                self.s.mode = next;
                self.mode_changed();
                return;
            }
            if let Some(mut p) = params.iter().find(|p| p.key == "detector").cloned() {
                p.label = "Listen for".into();
                self.sideband_param(ui, &p);
            }
            if cw {
                ui.label("For Morse, put the red line on the signal. Narrow the filter to separate nearby stations. Pitch sets the note you hear.");
            } else {
                ui.label(if mode.0 == "lsb" {
                    "LSB is common on 40 m and 80 m. Put the red line just right of the signal."
                } else {
                    "USB is common on 20 m and higher bands. Put the red line just left of the signal."
                });
                ui.label("Use −10 Hz or +10 Hz on the spectrum until the voice sounds natural.");
                ui.separator();
                ui.strong("Voice filter");
                ui.horizontal_wrapped(|ui| {
                    for (name, low, high) in [("Narrow", 350, 2450), ("Normal", 200, 3000), ("Wide", 100, 3500)] {
                        let active = lo.abs().min(hi.abs()) == f64::from(low) && lo.abs().max(hi.abs()) == f64::from(high);
                        if ui.selectable_label(active, name).clicked() && !active {
                            for (key, value) in [("low_cut_hz", low), ("high_cut_hz", high)] {
                                self.params.forget(key);
                                self.set_param(key.into(), value.to_string());
                            }
                        }
                    }
                });
                ui.label("Start with Normal. Try Narrow for nearby interference or Wide for fuller audio.");
            }
            ui.monospace(format!("Filter {}   {lo:+.0} to {hi:+.0} Hz", hz_text(hi - lo)));
            ui.weak("Zoom to the filter and drag the blue handles to match the signal.");
            if cw {
                for p in params.iter().filter(|p| p.key.starts_with("cw_")) {
                    self.sideband_param(ui, p);
                }
            } else {
                ui.collapsing("Advanced", |ui| {
                    ui.label("Raise the low cut to reduce rumble. Lower the high cut to reduce hiss.");
                    for p in params.iter().filter(|p| matches!(p.key.as_str(), "low_cut_hz" | "high_cut_hz")) {
                        self.sideband_param(ui, p);
                    }
                });
            }
        });
    }
}
