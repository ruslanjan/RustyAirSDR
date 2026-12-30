// SPDX-License-Identifier: GPL-3.0-or-later

//! A frequency-aligned key to the regional plan. Reserve a separate row
//! so inspecting allocations never retunes or hides the spectrum trace.
use super::{RustyAirSdrApp, central::Axis};
use crate::format::format_freq;
use egui::{Align2, Color32, FontId, Rect, Response, Ui, pos2};
use rusty_air_sdr_store::bandplan::{Band, Plan};

fn color(service: &str) -> Color32 {
    match service {
        "ham" => Color32::from_rgb(24, 103, 90),
        "am" | "fm" | "dab" | "tv" => Color32::from_rgb(64, 75, 145),
        "air" | "marine" => Color32::from_rgb(32, 90, 132),
        "pmr" => Color32::from_rgb(126, 75, 30),
        _ => Color32::from_rgb(92, 68, 116),
    }
}

fn title(b: &Band) -> String {
    match b.service.as_str() {
        "ham" => format!("{} amateur", b.name),
        "am" => format!("{} broadcast", b.name),
        _ => b.name.clone(),
    }
}

fn details(ui: &mut Ui, plan: &Plan, hz: f64) {
    ui.set_max_width(260.0);
    ui.strong(format!("{} · {}", plan.name, format_freq(hz)));
    let bands = plan.bands_at(hz);
    if bands.is_empty() { ui.label("No allocation listed here in this plan."); }
    for b in bands {
        ui.separator();
        ui.strong(title(b));
        ui.label(format!("{} – {}", format_freq(b.start_hz), format_freq(b.end_hz)));
        if !b.modes.is_empty() { ui.label(b.modes.join(", ")); }
        if !b.note.is_empty() { ui.weak(&b.note); }
    }
}

impl RustyAirSdrApp {
    pub(super) fn band_strip(&mut self, ui: &mut Ui, rect: Rect, response: Response, axis: Axis) {
        let Some(plan) = self.panels.iter_mut().find(|p| p.id() == "store_bandplans")
            .and_then(|p| p.spectrum_plan()) else { return };
        let painter = ui.painter_at(rect);
        let font = FontId::proportional(if self.mobile.on { 13.0 } else { 12.0 });
        let label = |area: Rect, text: &str, color| {
            let galley = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
            if galley.size().x + 4.0 > area.width() { return false; }
            painter.galley(Align2::CENTER_CENTER.align_size_within_rect(galley.size(), area).min, galley, color);
            true
        };
        let mut row = rect;
        row.set_left(axis.x0);
        row.set_right(axis.x1);
        let mut margin = rect;
        margin.set_right(axis.x0);
        let code = if plan.builtin { plan.id.to_uppercase() } else { "My".to_owned() };
        label(margin, &code, ui.visuals().text_color());
        painter.rect_filled(row, 0, ui.visuals().faint_bg_color);
        let mut visible: Vec<_> = plan.bands.iter().filter(|b|
            b.end_hz > axis.view.lo() && b.start_hz < axis.view.hi()
        ).collect();
        // Put small allocations over larger ones. Use only unoccupied
        // space for labels, and list every overlap on hover or tap.
        visible.sort_by(|a, b| (b.end_hz - b.start_hz).total_cmp(&(a.end_hz - a.start_hz)));
        let mut areas = Vec::new();
        for b in &visible {
            let area = Rect::from_min_max(pos2(axis.x(b.start_hz).max(axis.x0), row.top()),
                pos2(axis.x(b.end_hz).min(axis.x1), row.bottom() - 1.0));
            painter.rect_filled(area, 0, color(&b.service));
            painter.vline(area.left(), area.y_range(), (1.0, Color32::from_white_alpha(110)));
            areas.push(area);
        }
        for (i, b) in visible.iter().enumerate() {
            let mut space = areas[i];
            for other in &areas[i + 1..] {
                if space.intersects(*other) {
                    if other.left() - space.left() > space.right() - other.right() {
                        space.set_right(other.left());
                    } else {
                        space.set_left(other.right());
                    }
                }
            }
            if space.width() < 12.0 { continue; }
            let full = format!("{}    {} – {}", title(b), format_freq(b.start_hz), format_freq(b.end_hz));
            if !label(space, &full, Color32::WHITE) && !label(space, &title(b), Color32::WHITE) {
                let short = match b.service.as_str() {
                    "ham" => format!("{} ham", b.name.replace(' ', "")),
                    "am" => format!("{} AM", b.name.replace(' ', "")),
                    _ => b.service.to_uppercase(),
                };
                if !label(space, &short, Color32::WHITE) { label(space, &b.name, Color32::WHITE); }
            }
        }
        if visible.is_empty() {
            label(row, "No band listed · change plan", ui.visuals().weak_text_color());
        }
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        let here = response.hover_pos().map(|p| axis.freq(p.x));
        let mut change = false;
        let id = response.id.with("frequency");
        if response.clicked() && let Some(p) = response.interact_pointer_pos() {
            ui.data_mut(|d| d.insert_temp(id, axis.freq(p.x)));
        }
        egui::Popup::from_toggle_button_response(&response).show(|ui| {
            if let Some(hz) = ui.data(|d| d.get_temp::<f64>(id)) {
                details(ui, plan, hz);
            }
            if ui.button("Change band plan").clicked() {
                change = true;
                ui.close();
            }
        });
        if let Some(hz) = here {
            response.on_hover_ui_at_pointer(|ui| {
                details(ui, plan, hz);
                ui.weak("Click to change band plan");
            });
        }
        if change { self.open_panel("store_bandplans"); }
    }
}
