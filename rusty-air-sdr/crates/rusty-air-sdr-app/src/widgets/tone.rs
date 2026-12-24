// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The colours of a state by their meaning, for the dark and the light theme (docs/UI_DESIGN.md, "Colour"). The text
//! that has the colour must say the same in words.

use egui::{Color32, RichText, Ui};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Good,
    Attention,
    Error,
    /// Not important: weak text.
    Weak,
}

impl Tone {
    pub fn color(self, ui: &Ui) -> Color32 {
        let (dark, light) = match self {
            Tone::Good => ((110, 200, 120), (30, 120, 55)),
            Tone::Attention => return crate::colors::attention(ui.visuals()),
            Tone::Error => return crate::colors::error(ui.visuals()),
            Tone::Weak => return ui.visuals().weak_text_color(),
        };
        let (r, g, b) = if ui.visuals().dark_mode { dark } else { light };
        Color32::from_rgb(r, g, b)
    }

    /// A line of text in this colour; it wraps.
    pub fn label(self, ui: &mut Ui, text: impl Into<String>) -> egui::Response {
        let text = RichText::new(text).color(self.color(ui));
        ui.add(egui::Label::new(text).wrap())
    }
}
