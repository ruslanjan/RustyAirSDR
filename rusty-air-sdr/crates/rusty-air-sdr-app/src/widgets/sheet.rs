// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Windows in the phone layout. A phone screen is too small for a window
//! that the user moves and sizes, so each window is a "sheet": it has the
//! position and the size of the page (between the top bar and the tab row),
//! its content scrolls, and its title bar with the Close button stays on the
//! screen. A tap on a tab of the tab row closes the sheets.

use egui::{Context, Id, Rect, Window, vec2};

/// Height that the title bar and the frame of a window take, points.
const CHROME_H: f32 = 26.0;
/// Width that the frame of a window takes, points.
const CHROME_W: f32 = 16.0;

fn key() -> Id {
    Id::unique("phone-sheet-area")
}

/// Sets the area of the page for this frame (`None`: the desktop layout).
pub fn set_area(ctx: &Context, area: Option<Rect>) {
    ctx.data_mut(|d| match area {
        Some(r) => {
            d.insert_temp(key(), r);
        }
        None => d.remove::<Rect>(key()),
    });
}

/// The area of the page in the phone layout (`None` in the desktop layout).
pub fn area(ctx: &Context) -> Option<Rect> {
    ctx.data(|d| d.get_temp::<Rect>(key()))
}

/// For a panel that has a layout of its own for the phone: true in a sheet, and its controls get the height a finger
/// needs.
pub fn phone(ui: &mut egui::Ui) -> bool {
    let on = area(ui.ctx()).is_some();
    if on {
        crate::widgets::phone_bar::touch_sized(ui);
    }
    on
}

/// A row of a list on the phone: the main text (it wraps) over a line with the details. A tap picks the row.
pub fn two_lines(ui: &mut egui::Ui, on: bool, main: &str, second: &str) -> egui::Response {
    row(ui, on, main, second, egui::TextWrapMode::Wrap)
}

/// Height of [`two_lines_cut`], points.
pub const CUT_ROW_H: f32 = 52.0;

/// [`two_lines`] of one height ([`CUT_ROW_H`]) for long lists, of which only the rows on the screen are drawn: a long
/// text ends in "…".
pub fn two_lines_cut(ui: &mut egui::Ui, on: bool, main: &str, second: &str) -> egui::Response {
    row(ui, on, main, second, egui::TextWrapMode::Truncate)
}

fn row(ui: &mut egui::Ui, on: bool, main: &str, second: &str, mode: egui::TextWrapMode) -> egui::Response {
    use egui::{FontSelection, RichText, WidgetText};
    let pad = vec2(6.0, 6.0);
    let w = ui.available_width();
    let galley = |ui: &egui::Ui, t: RichText| WidgetText::from(t).into_galley(ui, Some(mode), w - 2.0 * pad.x, FontSelection::Default);
    let (a, b) = (galley(ui, RichText::new(main)), galley(ui, RichText::new(second).small()));
    let h = if mode == egui::TextWrapMode::Truncate { CUT_ROW_H } else { (a.size().y + b.size().y + 2.0 * pad.y + 2.0).max(crate::widgets::phone_bar::TOUCH_H) };
    let (rect, r) = ui.allocate_exact_size(vec2(w, h), egui::Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("{main}, {second}")));
    if ui.is_rect_visible(rect) {
        let v = ui.style().interact_selectable(&r, on);
        if on || r.hovered() || r.has_focus() {
            ui.painter().rect_filled(rect, 4.0, v.weak_bg_fill);
        }
        let at = rect.min + pad;
        let below = at + vec2(0.0, a.size().y + 2.0);
        let weak = if on { v.text_color() } else { ui.visuals().weak_text_color() };
        ui.painter().galley_with_override_text_color(at, a, v.text_color());
        ui.painter().galley_with_override_text_color(below, b, weak);
        ui.painter().hline(rect.x_range(), rect.bottom(), ui.visuals().widgets.noninteractive.bg_stroke);
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The size of the content of a sheet in `area`.
pub fn content_size(area: Rect) -> egui::Vec2 {
    vec2((area.width() - CHROME_W).max(120.0), (area.height() - CHROME_H).max(120.0))
}

/// Makes `window` a sheet in the phone layout. In the desktop layout the
/// window does not change.
pub fn sheet<'a>(ctx: &Context, window: Window<'a>) -> Window<'a> {
    let Some(area) = area(ctx) else {
        return window;
    };
    window
        .pivot(egui::Align2::LEFT_TOP)
        .fixed_pos(area.min)
        .fixed_size(content_size(area))
        .collapsible(false)
        .scroll([true, true])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sheet_fits_the_page() {
        let ctx = Context::default();
        assert!(area(&ctx).is_none());
        let page = Rect::from_min_size(egui::pos2(0.0, 90.0), vec2(390.0, 600.0));
        set_area(&ctx, Some(page));
        assert_eq!(area(&ctx), Some(page));
        let s = content_size(page);
        assert!(s.x < page.width() && s.y < page.height());
        set_area(&ctx, None);
        assert!(area(&ctx).is_none());
    }
}
