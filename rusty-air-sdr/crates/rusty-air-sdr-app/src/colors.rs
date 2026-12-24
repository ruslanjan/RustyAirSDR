// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The colours of a state, by meaning (docs/UI_DESIGN.md, Colour). They can
//! be read as text on the dark and on the light theme.

use egui::{Color32, Visuals};

fn pick(v: &Visuals, dark: [u8; 3], light: [u8; 3]) -> Color32 {
    let [r, g, b] = if v.dark_mode { dark } else { light };
    Color32::from_rgb(r, g, b)
}

/// The user should know, but nothing failed.
pub fn attention(v: &Visuals) -> Color32 {
    pick(v, [230, 170, 60], [140, 85, 0])
}

/// Something failed.
pub fn error(v: &Visuals) -> Color32 {
    pick(v, [255, 110, 100], [190, 40, 35])
}
