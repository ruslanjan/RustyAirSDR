// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The picked aircraft's card and the table of the Aircraft tab.

use super::{AircraftPanel, AircraftSettings, Col, age_text};
use egui::{Color32, RichText, Ui};
use rusty_air_sdr_geo::locator::great_circle;

impl AircraftPanel {
    /// The picked aircraft: all that is known of it.
    pub(super) fn detail(&mut self, ui: &mut Ui, s: &AircraftSettings, station: Option<(f64, f64)>, now: f64) {
        let Some(a) = self.selected.as_ref().and_then(|k| self.store.get(k)) else { return };
        let u = s.units;
        let mut unpick = false;
        let mut center = false;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(a.name());
                if let Some(e) = a.emergency() {
                    ui.colored_label(Color32::from_rgb(230, 50, 50), format!("SQUAWK {} {e}", a.squawk.as_deref().unwrap_or("")));
                }
                let mut parts = Vec::new();
                if let Some(x) = &a.icao {
                    parts.push(format!("ICAO {x}"));
                }
                if let Some(x) = &a.callsign {
                    parts.push(format!("callsign {x}"));
                }
                if let Some(x) = &a.registration {
                    parts.push(format!("reg {x}"));
                }
                if let Some(x) = &a.squawk {
                    parts.push(format!("squawk {x}"));
                }
                ui.label(parts.join("  "));
                if ui.small_button("Centre").on_hover_text("Centre the map on this aircraft").clicked() {
                    center = true;
                }
                if ui.small_button("✕").on_hover_text("Unpick").clicked() {
                    unpick = true;
                }
            });
            let mut parts = Vec::new();
            if a.on_ground {
                parts.push("on the ground".to_owned());
            } else if let Some(x) = a.alt_ft {
                parts.push(format!("altitude {}", u.alt(x)));
            }
            if let Some(x) = a.speed_kt {
                parts.push(format!("speed {}", u.speed(x)));
            }
            if let Some(x) = a.track_deg {
                parts.push(format!("track {x:.0}°"));
            }
            if let Some(x) = a.vrate_fpm {
                parts.push(format!("climb {}", u.vrate(x)));
            }
            if let Some(p) = a.last_fix() {
                parts.push(format!("{:.4}, {:.4}", p.lat, p.lon));
                if let Some((sla, slo)) = station {
                    let (km, brg) = great_circle(sla, slo, p.lat, p.lon);
                    parts.push(format!("{} at {brg:.0}°", u.dist(km)));
                }
                parts.push(format!("position {} ago", age_text(now - p.t)));
            }
            if !parts.is_empty() {
                ui.label(parts.join("  ·  "));
            }
            ui.weak(format!(
                "{} messages on {}, first heard {} ago, last {} ago{}",
                a.count,
                a.modes.join(", "),
                age_text(now - a.first_seen),
                age_text(now - a.last_seen),
                a.snr_db.map(|x| format!(", SNR {x:.1} dB")).unwrap_or_default()
            ));
            if !a.messages.is_empty() {
                egui::CollapsingHeader::new(format!("Messages ({})", a.messages.len())).id_salt("ac_msgs").default_open(true).show(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                        for m in a.messages.iter().rev() {
                            ui.horizontal_wrapped(|ui| {
                                ui.weak(format!("{} ago {}{}", age_text(now - m.t), m.mode, if m.label.is_empty() { String::new() } else { format!(" [{}]", m.label) }));
                                ui.label(RichText::new(&m.text).monospace());
                            });
                        }
                    });
                });
            }
        });
        if unpick {
            self.selected = None;
        }
        if center {
            self.center_on_pick = true;
        }
    }

    pub(super) fn table(&mut self, ui: &mut Ui, s: &AircraftSettings, station: Option<(f64, f64)>, now: f64, cols: &[Col]) {
        let u = s.units;
        let rows = self.rows(station, now);
        let row_h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
        let mut pick: Option<String> = None;
        let mut sort = self.sort;
        let selected = self.selected.clone();
        let total_w: f32 = cols.iter().map(|c| c.width()).sum();
        egui::ScrollArea::horizontal().id_salt("ac_table_h").show(ui, |ui| {
            ui.set_min_width(total_w);
            // the header: a click sorts, a second click turns the order round
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for &c in cols {
                    let mark = if sort.0 == c { if sort.1 { " ^" } else { " v" } } else { "" };
                    let r = ui.add_sized([c.width(), row_h], egui::Button::new(RichText::new(format!("{}{mark}", c.title())).strong()).frame(false));
                    if r.clicked() {
                        sort = if sort.0 == c { (c, !sort.1) } else { (c, matches!(c, Col::Name | Col::Icao | Col::Callsign | Col::Reg | Col::Squawk | Col::Dist | Col::Seen | Col::Modes)) };
                    }
                }
            });
            ui.separator();
            if rows.is_empty() {
                // an empty store says why above the map and the table
                if !self.store.is_empty() {
                    ui.weak("No aircraft match the search.");
                }
                return;
            }
            egui::ScrollArea::vertical().id_salt("ac_table_v").auto_shrink([false, false]).show_rows(ui, row_h, rows.len(), |ui, range| {
                for a in &rows[range] {
                    let sel = selected.as_deref() == Some(a.key.as_str());
                    let fresh = now - a.last_seen < 60.0;
                    let emer = a.emergency().is_some();
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(total_w, row_h), egui::Sense::click());
                    if sel {
                        ui.painter().rect_filled(rect, 2.0, ui.visuals().selection.bg_fill);
                    } else if resp.hovered() {
                        ui.painter().rect_filled(rect, 2.0, ui.visuals().widgets.hovered.weak_bg_fill);
                    }
                    let color = if emer {
                        Color32::from_rgb(230, 60, 60)
                    } else if fresh {
                        ui.visuals().text_color()
                    } else {
                        ui.visuals().weak_text_color()
                    };
                    let fix = a.last_fix();
                    let cell = |c: Col| -> String {
                        let dash = || "-".to_owned();
                        match c {
                            Col::Icao => a.icao.clone().unwrap_or_else(dash),
                            Col::Name => a.name().to_owned(),
                            Col::Callsign => a.callsign.clone().unwrap_or_else(dash),
                            Col::Reg => a.registration.clone().unwrap_or_else(dash),
                            Col::Alt if a.on_ground => "ground".into(),
                            Col::Alt => a.alt_ft.map(|x| u.alt(x)).unwrap_or_else(dash),
                            Col::Speed => a.speed_kt.map(|x| u.speed(x)).unwrap_or_else(dash),
                            Col::Track => a.track_deg.map(|x| format!("{x:.0}°")).unwrap_or_else(dash),
                            Col::VRate => a.vrate_fpm.map(|x| u.vrate(x)).unwrap_or_else(dash),
                            Col::Squawk => a.squawk.clone().unwrap_or_else(dash),
                            Col::Lat => fix.map(|p| format!("{:.4}", p.lat)).unwrap_or_else(dash),
                            Col::Lon => fix.map(|p| format!("{:.4}", p.lon)).unwrap_or_else(dash),
                            Col::Dist => match (station, fix) {
                                (Some((sla, slo)), Some(p)) => u.dist(great_circle(sla, slo, p.lat, p.lon).0),
                                _ => dash(),
                            },
                            Col::Msgs => a.count.to_string(),
                            Col::Seen => age_text(now - a.last_seen),
                            Col::Modes => a.modes.join(" "),
                        }
                    };
                    let font = egui::TextStyle::Monospace.resolve(ui.style());
                    let mut x = rect.left();
                    for &c in cols {
                        let text = cell(c);
                        let clip = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(c.width() - 4.0, row_h));
                        ui.painter().with_clip_rect(clip).text(egui::pos2(x + 2.0, rect.center().y), egui::Align2::LEFT_CENTER, text, font.clone(), color);
                        x += c.width();
                    }
                    if resp.clicked() {
                        pick = Some(a.key.clone());
                    }
                }
            });
        });
        self.sort = sort;
        if let Some(k) = pick {
            if self.selected.as_deref() == Some(k.as_str()) {
                self.selected = None;
            } else {
                self.selected = Some(k);
                self.center_on_pick = true;
            }
        }
    }
}
