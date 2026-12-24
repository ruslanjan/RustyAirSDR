// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The map of the Aircraft tab: tiles, range rings, trails, the aircraft
//! turned to their track with their labels, the station.

use super::{Aircraft, AircraftPanel, AircraftSettings, Labels, PREDICT_MAX_S, now_unix};
use crate::widgets::tile_map::{self, to_screen};
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use rusty_air_sdr_geo::locator::{circle_points, great_circle, to_locator};

/// The colour of an altitude, feet: grey on the ground, then orange (low)
/// through green and blue to magenta (above 40,000 ft), as most flight maps.
pub fn alt_colour(alt_ft: Option<f64>, on_ground: bool) -> Color32 {
    if on_ground {
        return Color32::from_rgb(120, 120, 120);
    }
    let Some(ft) = alt_ft else { return Color32::from_rgb(160, 160, 160) };
    let f = (ft / 40_000.0).clamp(0.0, 1.0) as f32;
    // hue from 30° (orange) to 300° (magenta)
    egui::ecolor::Hsva::new((30.0 + f * 270.0) / 360.0, 0.85, 0.85, 1.0).into()
}

/// The outline of an aircraft, nose up, about 20 px long: convex parts
/// (fuselage, wings, tail), so each can be filled.
fn plane_parts() -> [&'static [(f32, f32)]; 3] {
    const BODY: &[(f32, f32)] = &[(0.0, -10.0), (1.6, -7.0), (1.6, 7.0), (0.0, 9.0), (-1.6, 7.0), (-1.6, -7.0)];
    const WINGS: &[(f32, f32)] = &[(0.0, -3.5), (9.0, 2.0), (9.0, 3.5), (0.0, 1.0), (-9.0, 3.5), (-9.0, 2.0)];
    const TAIL: &[(f32, f32)] = &[(0.0, 5.0), (4.0, 8.5), (4.0, 9.5), (0.0, 8.5), (-4.0, 9.5), (-4.0, 8.5)];
    [BODY, WINGS, TAIL]
}

/// Draw an aircraft at `p` turned to `track_deg` (none: a dot in a ring).
pub fn draw_plane(painter: &egui::Painter, p: Pos2, track_deg: Option<f64>, fill: Color32, outline: Stroke, scale: f32) {
    let Some(trk) = track_deg else {
        painter.circle(p, 4.5 * scale, fill, outline);
        return;
    };
    let a = (trk as f32).to_radians();
    let (sn, cs) = a.sin_cos();
    let rot = |(x, y): (f32, f32)| p + Vec2::new(x * cs - y * sn, x * sn + y * cs) * scale;
    // the outline first, all parts, then the fill over it: one silhouette
    for part in plane_parts() {
        let pts: Vec<Pos2> = part.iter().copied().map(rot).collect();
        painter.add(Shape::convex_polygon(pts, Color32::TRANSPARENT, Stroke::new(outline.width * 2.0, outline.color)));
    }
    for part in plane_parts() {
        let pts: Vec<Pos2> = part.iter().copied().map(rot).collect();
        painter.add(Shape::convex_polygon(pts, fill, Stroke::NONE));
    }
}

/// The text of the label of an aircraft.
pub fn label_lines(a: &Aircraft, s: &AircraftSettings) -> Vec<String> {
    let u = s.units;
    match s.labels {
        Labels::Off => Vec::new(),
        Labels::Name => vec![a.name().to_owned()],
        Labels::Full => {
            let mut v = vec![a.name().to_owned()];
            let mut l2 = Vec::new();
            if a.on_ground {
                l2.push("ground".to_owned());
            } else if let Some(x) = a.alt_ft {
                l2.push(u.alt(x));
            }
            if let Some(x) = a.speed_kt {
                l2.push(u.speed(x));
            }
            if !l2.is_empty() {
                v.push(l2.join("  "));
            }
            if let Some(sq) = &a.squawk {
                v.push(format!("sqk {sq}"));
            }
            v
        }
    }
}

/// Rings round the station at a round step that suits the zoom.
fn ring_step(view_km: f64, unit_km: f64) -> f64 {
    let units = view_km / unit_km / 4.0;
    let s = tile_map::nice_length(units.max(1.0));
    s * unit_km
}

impl AircraftPanel {
    pub(super) fn map_ui(&mut self, ui: &mut Ui, s: &AircraftSettings, station: Option<(f64, f64)>, size: Vec2) {
        let size = size.max(Vec2::new(240.0, 100.0));
        let (resp, painter) = ui.allocate_painter(size, Sense::click_and_drag());
        let rect = resp.rect;
        let painter = painter.with_clip_rect(rect);
        tile_map::pan_zoom(ui, &resp, &mut self.view);
        let now = now_unix();
        if std::mem::take(&mut self.center_on_pick)
            && let Some(p) = self.selected.as_ref().and_then(|k| self.store.get(k)).and_then(|a| a.last_fix())
        {
            self.view.lat = p.lat;
            self.view.lon = p.lon;
        }
        let view = self.view;
        tile_map::with(|t| t.draw(ui.ctx(), &painter, rect, &view));
        let font = FontId::proportional(11.0);
        // range rings
        if s.rings
            && let Some((sla, slo)) = station
        {
            let view_km = view.metres_per_px() * f64::from(rect.width().max(rect.height())) / 1000.0;
            let step = ring_step(view_km, s.units.dist_unit_km());
            let stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(40, 40, 120, 140));
            for i in 1..=6 {
                let km = step * f64::from(i);
                let ring = circle_points(sla, slo, km, 120);
                let mut closed = ring.clone();
                closed.push(ring[0]);
                tile_map::polyline(&painter, &view, rect, &closed, stroke);
                let top = to_screen(&view, rect, ring[0].0, ring[0].1);
                let n = km / s.units.dist_unit_km();
                painter.text(top + Vec2::new(3.0, 1.0), Align2::LEFT_TOP, format!("{n:.0} {}", s.units.dist_unit()), font.clone(), Color32::from_rgb(40, 40, 120));
            }
        }
        // the aircraft: oldest first, so the fresh ones and the picked one are on top
        let mut list: Vec<&Aircraft> = self.store.iter().filter(|a| !a.trail.is_empty()).collect();
        list.sort_by(|a, b| a.last_seen.total_cmp(&b.last_seen));
        if let Some(k) = &self.selected
            && let Some(i) = list.iter().position(|a| &a.key == k)
        {
            let a = list.remove(i);
            list.push(a);
        }
        let any = !list.is_empty();
        let mouse = resp.hover_pos();
        let mut hover: Option<(f32, &Aircraft, Pos2)> = None;
        // where each aircraft is drawn, for a tap (a touch has no hover)
        let mut drawn: Vec<(String, Pos2)> = Vec::new();
        let mut labels: Vec<Rect> = Vec::new();
        for a in &list {
            let sel = self.selected.as_deref() == Some(a.key.as_str());
            let last = *a.last_fix().expect("filtered on a position");
            let colour = alt_colour(a.alt_ft, a.on_ground);
            if s.trails && a.trail.len() > 1 {
                // each leg in the colour of its altitude
                let w = if sel { 2.5 } else { 1.3 };
                for pair in a.trail.iter().collect::<Vec<_>>().windows(2) {
                    let (p0, p1) = (pair[0], pair[1]);
                    if (p0.lon - p1.lon).abs() > 180.0 {
                        continue;
                    }
                    let c = alt_colour(p1.alt_ft, false).gamma_multiply(if sel { 1.0 } else { 0.75 });
                    painter.line_segment([to_screen(&view, rect, p0.lat, p0.lon), to_screen(&view, rect, p1.lat, p1.lon)], Stroke::new(w, c));
                }
            }
            let heard = to_screen(&view, rect, last.lat, last.lon);
            let mut at = heard;
            if s.predict
                && let Some((pla, plo)) = a.predicted(now, PREDICT_MAX_S)
            {
                at = to_screen(&view, rect, pla, plo);
                if at.distance(heard) > 2.0 {
                    painter.add(Shape::dashed_line(&[heard, at], Stroke::new(1.0, colour.gamma_multiply(0.8)), 3.0, 3.0));
                }
            }
            if !rect.expand(30.0).contains(at) {
                continue;
            }
            let stale = now - a.last_seen > 60.0;
            let fill = if stale { colour.gamma_multiply(0.45) } else { colour };
            let emer = a.emergency().is_some();
            let outline = if emer {
                Stroke::new(1.5, Color32::from_rgb(230, 0, 0))
            } else if sel {
                Stroke::new(1.5, Color32::WHITE)
            } else {
                Stroke::new(0.8, Color32::BLACK)
            };
            draw_plane(&painter, at, a.track_deg, fill, outline, if sel { 1.25 } else { 1.0 });
            let lines = label_lines(a, s);
            if !lines.is_empty() {
                let text = lines.join("\n");
                let galley = painter.layout_no_wrap(text, font.clone(), Color32::BLACK);
                let pos = at + Vec2::new(12.0, -galley.size().y - 2.0);
                let bg = Rect::from_min_size(pos, galley.size()).expand2(Vec2::new(3.0, 1.5));
                // a label that would cover another is left out (the plane is there, a tap shows the rest)
                if !(sel || emer) && labels.iter().any(|r: &Rect| r.intersects(bg)) {
                    drawn.push((a.key.clone(), at));
                    continue;
                }
                labels.push(bg);
                let (bg_fill, border) = if emer {
                    (Color32::from_rgb(255, 210, 210), Color32::from_rgb(220, 0, 0))
                } else if sel {
                    (Color32::from_rgb(255, 250, 200), Color32::from_rgb(40, 40, 40))
                } else {
                    (Color32::from_white_alpha(if stale { 150 } else { 215 }), Color32::from_gray(110))
                };
                painter.rect(bg, 2.0, bg_fill, Stroke::new(0.8, border), egui::StrokeKind::Outside);
                painter.galley(pos, galley, Color32::BLACK);
            }
            drawn.push((a.key.clone(), at));
            if let Some(m) = mouse {
                let d = m.distance(at);
                if d < 12.0 && hover.as_ref().is_none_or(|h| d < h.0) {
                    hover = Some((d, a, at));
                }
            }
        }
        // the station
        if let Some((la, lo)) = station {
            let p = to_screen(&view, rect, la, lo);
            painter.circle_stroke(p, 6.0, Stroke::new(2.0, Color32::RED));
            painter.line_segment([p - Vec2::X * 9.0, p + Vec2::X * 9.0], Stroke::new(1.5, Color32::RED));
            painter.line_segment([p - Vec2::Y * 9.0, p + Vec2::Y * 9.0], Stroke::new(1.5, Color32::RED));
        }
        tile_map::credit_and_scale(&painter, rect, &view);
        if let Some(m) = mouse {
            let d = m - rect.center();
            let (la, lo) = view.from_screen(f64::from(d.x), f64::from(d.y));
            let mut t = format!("{la:.4}, {lo:.4}  {}", to_locator(la, lo, 6));
            if let Some((sla, slo)) = station {
                let (km, brg) = great_circle(sla, slo, la, lo);
                t += &format!("  {} {brg:.0}°", s.units.dist(km));
            }
            let g = painter.text(rect.left_top() + Vec2::new(4.0, 4.0), Align2::LEFT_TOP, &t, FontId::monospace(11.0), Color32::BLACK);
            painter.rect_filled(g.expand(2.0), 2.0, Color32::from_white_alpha(190));
            painter.text(rect.left_top() + Vec2::new(4.0, 4.0), Align2::LEFT_TOP, t, FontId::monospace(11.0), Color32::BLACK);
        }
        let tip = hover.map(|(_, a, _)| {
            let mut l = label_lines(a, &AircraftSettings { labels: Labels::Full, ..s.clone() });
            if let Some(x) = &a.icao {
                l.push(format!("ICAO {x}"));
            }
            if let Some(x) = &a.registration {
                l.push(format!("reg {x}"));
            }
            if let Some(x) = a.track_deg {
                l.push(format!("track {x:.0}°"));
            }
            l.push(format!("heard on {}", a.modes.join(", ")));
            l.join("\n")
        });
        if resp.clicked()
            && let Some(p) = resp.interact_pointer_pos()
        {
            // a click on an aircraft picks it, a click beside them unpicks; a finger gets more room
            let reach = if self.phone { 26.0 } else { 12.0 };
            self.selected = drawn
                .iter()
                .map(|(k, at)| (at.distance(p), k))
                .filter(|(d, _)| *d < reach)
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, k)| k.clone());
        }
        if let Some(t) = tip {
            resp.on_hover_text(t);
        }
        // the predicted positions move: keep drawing
        if s.predict && any {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        }
    }
}
