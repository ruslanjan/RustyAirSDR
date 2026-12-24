// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! A menu that can be longer than the screen: it scrolls. A menu of egui has the height of its content, so on a phone in
//! landscape (390 points high) the last entries of Tools were below the screen and nothing could reach them.

use egui::{Rect, Ui};

/// The frame and the margins of a menu, and a gap to the edge of the screen, points.
const AROUND: f32 = 28.0;
/// Not lower than about four entries.
const LEAST: f32 = 120.0;

/// The height for the entries: a menu opens below its button, or above it when there is more room; a submenu is beside
/// its button and can have the whole height of the screen.
fn height(screen: Rect, button: Rect, submenu: bool) -> f32 {
    let room = if submenu { screen.height() } else { (screen.bottom() - button.bottom()).max(button.top() - screen.top()) };
    (room - AROUND).max(LEAST)
}

/// `ui.menu_button` for a menu with many entries. When they do not all fit, a scroll bar is on the screen as the cue.
pub fn long_menu(ui: &mut Ui, title: impl Into<egui::WidgetText>, content: impl FnOnce(&mut Ui)) -> egui::Response {
    let submenu = egui::containers::menu::is_in_menu(ui);
    let button = Rect::from_min_size(ui.cursor().min, egui::vec2(1.0, ui.spacing().interact_size.y));
    let max = height(ui.ctx().content_rect(), button, submenu);
    ui.menu_button(title.into(), |ui| {
        let floating = ui.spacing().scroll;
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        egui::ScrollArea::vertical().max_height(max).show(ui, |ui| {
            // the lists in the entries keep the bars of the app
            ui.spacing_mut().scroll = floating;
            content(ui);
        });
    })
    .response
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    #[test]
    fn a_menu_uses_the_larger_side_of_its_button() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(844.0, 390.0));
        let at = |y: f32| Rect::from_min_size(pos2(10.0, y), vec2(50.0, 20.0));
        assert_eq!(height(screen, at(0.0), false), 370.0 - AROUND);
        assert_eq!(height(screen, at(300.0), false), 300.0 - AROUND);
        assert_eq!(height(screen, at(300.0), true), 390.0 - AROUND);
        assert_eq!(height(Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 90.0)), at(30.0), false), LEAST);
    }
}
