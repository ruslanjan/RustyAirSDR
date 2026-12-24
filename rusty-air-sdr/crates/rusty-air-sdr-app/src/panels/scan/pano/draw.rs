// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The picture of the Panorama tab: the spectrum of the whole range on
//! top, the waterfall under it (newest line on top, clock times on the
//! left), the zoom buttons and the marker. Click or tap: put the marker
//! there (its frequency and level show, Tune here tunes the receiver),
//! wheel or pinch: zoom, drag: pan.

use super::PanoPanel;
use super::controls::phone;
use crate::panels::PanelCtx;
use crate::panels::scan::fast::plot::{columns, nice_step};
use crate::widgets::phone_bar::TOUCH_H;
use crate::widgets::waterfall::WfLevels;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use rusty_air_sdr_scan::fastscan::{NO_DB, Traces};

const BG: Color32 = Color32::from_rgb(14, 16, 20);
const GRID: Color32 = Color32::from_rgb(48, 50, 56);
const TRACE: Color32 = Color32::from_rgb(120, 220, 150);
const STEP: Color32 = Color32::from_rgb(255, 150, 50);
const MARKER: Color32 = Color32::from_rgb(255, 230, 90);
/// Left margin (dB and clock labels) and the height of the MHz axis.
const LEFT: f32 = 58.0;
const AXIS: f32 = 20.0;

/// The MHz range of the traces.
pub(super) fn full_range(t: &Traces) -> (f64, f64) {
    (t.start_hz / 1e6, t.freq_of(t.bins().saturating_sub(1)) / 1e6)
}

/// `view` kept inside `full`, at least `min_w` MHz wide.
pub(super) fn clamp_view(a: f64, b: f64, full: (f64, f64), min_w: f64) -> (f64, f64) {
    let fw = (full.1 - full.0).max(1e-9);
    let w = (b - a).clamp(min_w.min(fw), fw);
    let a = a.clamp(full.0, full.1 - w);
    (a, a + w)
}

impl PanoPanel {
    pub(super) fn draw_ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        let Some(t) = self.snap.traces.clone().filter(|t| t.bins() > 1) else {
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new("Type a range and press Start panorama: the spectrum and the waterfall fill in as the radio hops.")
                    .weak(),
            );
            return;
        };
        let full = full_range(&t);
        let (lo, hi) = self.view.map_or(full, |(a, b)| clamp_view(a, b, full, t.bin_hz * 16.0 / 1e6));
        let phone = phone(ui);
        self.zoom_row(ui, &t, full, (lo, hi), phone);
        self.marker_row(ui, cx, &t, phone);
        let avail = ui.available_size();
        // a phone scrolls the page: fixed heights there
        let spec_h = if phone { 170.0 } else { (avail.y * 0.32).clamp(110.0, 260.0) };
        let (spec, sresp) = ui.allocate_exact_size(vec2(avail.x, spec_h), Sense::click_and_drag());
        let wf_h = if phone { 420.0 } else { (ui.available_height() - 4.0).max(80.0) };
        let (wfr, wresp) = ui.allocate_exact_size(vec2(avail.x, wf_h), Sense::click_and_drag());
        let sarea = Rect::from_min_max(spec.min + vec2(LEFT, 4.0), spec.max - vec2(6.0, AXIS));
        let warea = Rect::from_min_max(wfr.min + vec2(LEFT, 0.0), wfr.max - vec2(6.0, 0.0));
        self.draw_spectrum(ui, &t, spec, sarea, lo, hi);
        self.draw_bandplan(ui, sarea, lo, hi);
        let span = (full.1 - full.0).max(1e-12);
        let levels = WfLevels::PerRow { below: self.saved.below_db, span: self.saved.span_db };
        self.wf.paint(ui, warea, ((lo - full.0) / span, (hi - full.0) / span), self.saved.colors, levels);
        self.draw_times(ui, wfr, warea);
        if let Some(m) = self.marker {
            let x = sarea.left() + ((m / 1e6 - lo) / (hi - lo)) as f32 * sarea.width();
            if (sarea.left()..=sarea.right()).contains(&x) {
                let p = ui.painter();
                let stroke = Stroke::new(1.0, MARKER);
                p.line_segment([pos2(x, sarea.top()), pos2(x, sarea.bottom())], stroke);
                p.line_segment([pos2(x, warea.top()), pos2(x, warea.bottom())], stroke);
            }
        }
        for (resp, area) in [(&sresp, sarea), (&wresp, warea)] {
            self.mouse(ui, resp, &t, area, (lo, hi), full);
        }
    }

    /// The marker's frequency and level, Tune here and Clear marker; a hint
    /// when there is no marker.
    fn marker_row(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>, t: &Traces, phone: bool) {
        let h = if phone { TOUCH_H } else { 0.0 };
        ui.horizontal_wrapped(|ui| {
            let Some(m) = self.marker else {
                let hint = if phone {
                    "Tap: mark a frequency. Drag: pan. Pinch: zoom."
                } else {
                    "Click: mark a frequency. Drag: pan. Wheel: zoom."
                };
                ui.label(egui::RichText::new(hint).weak());
                return;
            };
            let text = match level_at(self.saved.trace_of(t), t, m) {
                Some(db) => format!("Marker {:.4} MHz, {db:.1} dBFS", m / 1e6),
                None => format!("Marker {:.4} MHz", m / 1e6),
            };
            ui.label(egui::RichText::new(text).color(MARKER));
            if ui
                .add(egui::Button::new("Tune here").min_size(vec2(0.0, h)))
                .on_hover_text("Stop the panorama and tune the receiver to the marker")
                .clicked()
            {
                self.tune(cx, m);
            }
            if ui.add(egui::Button::new("Clear marker").min_size(vec2(0.0, h))).clicked() {
                self.marker = None;
            }
        });
    }

    /// Zoom out / in, the whole range, and the view's width (fingers have
    /// no wheel).
    fn zoom_row(&mut self, ui: &mut Ui, t: &Traces, full: (f64, f64), (lo, hi): (f64, f64), phone: bool) {
        let size = vec2(if phone { TOUCH_H } else { 0.0 }, if phone { TOUCH_H } else { 0.0 });
        let min_w = t.bin_hz * 16.0 / 1e6;
        ui.horizontal_wrapped(|ui| {
            let c = (lo + hi) / 2.0;
            let w = hi - lo;
            if ui.add(egui::Button::new("−").min_size(size)).on_hover_text("Zoom out").clicked() {
                self.view = Some(clamp_view(c - w, c + w, full, min_w));
            }
            if ui.add(egui::Button::new("+").min_size(size)).on_hover_text("Zoom in").clicked() {
                self.view = Some(clamp_view(c - w / 4.0, c + w / 4.0, full, min_w));
            }
            if ui.add_enabled(self.view.is_some(), egui::Button::new("Whole range").min_size(vec2(0.0, size.y))).clicked() {
                self.view = None;
            }
            if self.view.is_some()
                && ui
                    .add(egui::Button::new("Panorama of this view").min_size(vec2(0.0, size.y)))
                    .on_hover_text("Start again on the part on the screen only: faster passes, and finer bins with Automatic resolution")
                    .clicked()
            {
                self.stop();
                self.saved.bands = format!("{lo:.4}-{hi:.4}");
                self.saved.full_range = false;
                self.restart = true;
            }
            ui.label(egui::RichText::new(format!("{:.3}-{:.3} MHz", lo, hi)).weak());
        });
    }

    fn draw_spectrum(&self, ui: &Ui, t: &Traces, rect: Rect, area: Rect, lo: f64, hi: f64) {
        let p = ui.painter_at(rect);
        p.rect_filled(area, 0.0, BG);
        let cols = area.width().max(1.0) as usize;
        let v = columns(t, self.saved.trace_of(t), lo, hi, cols);
        let mut seen: Vec<f32> = v.iter().copied().filter(|x| *x > NO_DB).collect();
        let (y0, y1) = if seen.is_empty() {
            (-110.0, -20.0)
        } else {
            let k = seen.len() / 10;
            let floor = *seen.select_nth_unstable_by(k, f32::total_cmp).1;
            let top = seen.iter().copied().fold(f32::MIN, f32::max);
            (f64::from(floor) - 10.0, f64::from(top.max(floor + 30.0)) + 6.0)
        };
        let ypos = |db: f64| area.bottom() - ((db - y0) / (y1 - y0)) as f32 * area.height();
        let xpos = |mhz: f64| area.left() + ((mhz - lo) / (hi - lo)) as f32 * area.width();
        let font = FontId::proportional(12.0);
        let text = Color32::from_gray(190);
        // the MHz grid and labels
        let step = nice_step(hi - lo, (area.width() / 90.0).max(2.0) as f64);
        let dec = if step >= 1.0 { 0 } else { (-step.log10()).ceil() as usize };
        let mut x = (lo / step).ceil() * step;
        while x <= hi {
            let px = xpos(x);
            p.line_segment([pos2(px, area.top()), pos2(px, area.bottom())], Stroke::new(1.0, GRID));
            p.text(pos2(px, area.bottom() + 2.0), Align2::CENTER_TOP, format!("{x:.dec$}"), font.clone(), text);
            x += step;
        }
        p.text(pos2(rect.left() + 2.0, area.bottom() + 2.0), Align2::LEFT_TOP, "MHz", font.clone(), text);
        let ys = nice_step(y1 - y0, 5.0);
        let mut y = (y0 / ys).ceil() * ys;
        while y <= y1 {
            let py = ypos(y);
            p.line_segment([pos2(area.left(), py), pos2(area.right(), py)], Stroke::new(1.0, GRID));
            p.text(pos2(area.left() - 4.0, py), Align2::RIGHT_CENTER, format!("{y:.0}"), font.clone(), text);
            y += ys;
        }
        p.text(pos2(rect.left() + 2.0, area.top()), Align2::LEFT_TOP, "dBFS", font, text);
        let mut run: Vec<Pos2> = Vec::new();
        for (i, &db) in v.iter().enumerate() {
            if db > NO_DB {
                run.push(pos2(area.left() + i as f32 + 0.5, ypos(f64::from(db)).clamp(area.top(), area.bottom())));
            } else if run.len() > 1 {
                p.add(Shape::line(std::mem::take(&mut run), Stroke::new(1.0, TRACE)));
            } else {
                run.clear();
            }
        }
        if run.len() > 1 {
            p.add(Shape::line(run, Stroke::new(1.0, TRACE)));
        }
        // the step that the radio is on
        if self.snap.running && self.snap.center_hz > 0.0 {
            let x = xpos(self.snap.center_hz / 1e6);
            if (area.left()..=area.right()).contains(&x) {
                p.line_segment([pos2(x, area.top()), pos2(x, area.top() + 8.0)], Stroke::new(3.0, STEP));
            }
        }
    }

    /// The bands of the chosen band plan along the top of the spectrum: a
    /// coloured bar for each (by service) with its name where it fits (the
    /// mouse's tooltip names the bands under it).
    fn draw_bandplan(&mut self, ui: &Ui, area: Rect, lo: f64, hi: f64) {
        if self.saved.bandplan.is_empty() {
            return;
        }
        let plans = self.plans();
        let Some(plan) = plans.iter().find(|p| p.id == self.saved.bandplan) else { return };
        let bands = bands_in(plan, lo * 1e6, hi * 1e6);
        let p = ui.painter_at(area);
        let font = FontId::proportional(11.0);
        let xpos = |hz: f64| area.left() + ((hz / 1e6 - lo) / (hi - lo)) as f32 * area.width();
        // nested bands (a channel band inside an allocation) go one row lower
        let mut rows: Vec<f32> = Vec::new();
        for b in bands {
            let (x0, x1) = (xpos(b.start_hz).max(area.left()), xpos(b.end_hz).min(area.right()));
            if x1 - x0 < 1.0 {
                continue;
            }
            let row = rows.iter().position(|&end| end <= x0).unwrap_or(rows.len());
            if row >= 3 {
                continue;
            }
            if row == rows.len() {
                rows.push(x1);
            } else {
                rows[row] = x1;
            }
            let y = area.top() + 2.0 + row as f32 * 15.0;
            let r = Rect::from_min_max(pos2(x0, y), pos2(x1, y + 13.0));
            let c = service_colour(&b.service);
            p.rect_filled(r, 2.0, c.gamma_multiply(0.35));
            p.line_segment([pos2(x0, y), pos2(x0, area.bottom())], Stroke::new(1.0, c.gamma_multiply(0.4)));
            let galley = p.layout_no_wrap(b.name.clone(), font.clone(), Color32::WHITE);
            if galley.size().x + 4.0 < r.width() {
                p.galley(pos2(x0 + 2.0, y), galley, Color32::WHITE);
            }
        }
    }

    /// Clock times (UTC) beside the waterfall, about every 90 points.
    fn draw_times(&self, ui: &Ui, rect: Rect, area: Rect) {
        let p = ui.painter_at(rect);
        let ppp = ui.ctx().pixels_per_point();
        let font = FontId::proportional(11.0);
        let every = ((90.0 * ppp) as usize).max(1);
        // one line per physical pixel, newest on top
        for (age, t) in self.times.iter().enumerate().step_by(every) {
            let y = area.top() + (age as f32 + 0.5) / ppp;
            if y > area.bottom() - 6.0 {
                break;
            }
            let align = if age == 0 { Align2::LEFT_TOP } else { Align2::LEFT_CENTER };
            p.text(
                pos2(rect.left() + 2.0, y.max(area.top())),
                align,
                crate::panels::scan::clock(*t),
                font.clone(),
                Color32::from_gray(200),
            );
        }
    }

    fn mouse(&mut self, ui: &Ui, resp: &egui::Response, t: &Traces, area: Rect, (lo, hi): (f64, f64), full: (f64, f64)) {
        let mhz_at = |x: f32| lo + f64::from((x - area.left()) / area.width().max(1.0)) * (hi - lo);
        let min_w = t.bin_hz * 16.0 / 1e6;
        if let Some(pos) = resp.hover_pos() {
            let f = mhz_at(pos.x);
            let mut tip = match level_at(self.saved.trace_of(t), t, f * 1e6) {
                Some(db) => format!("{f:.4} MHz, {db:.1} dBFS"),
                None => format!("{f:.4} MHz"),
            };
            if !self.saved.bandplan.is_empty() {
                let plans = self.plans();
                if let Some(plan) = plans.iter().find(|p| p.id == self.saved.bandplan) {
                    for b in bands_in(plan, f * 1e6, f * 1e6 + 1.0) {
                        tip.push_str(&format!("\n{} ({}): {:.4}-{:.4} MHz", b.name, b.service, b.start_hz / 1e6, b.end_hz / 1e6));
                    }
                }
            }
            resp.clone().on_hover_text_at_pointer(tip);
            let (wheel, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let k = (-f64::from(wheel) / 200.0).exp() / f64::from(pinch);
            if (k - 1.0).abs() > 1e-6 {
                self.view = Some(clamp_view(f - (f - lo) * k, f + (hi - f) * k, full, min_w));
            }
        }
        if resp.dragged() {
            let d = f64::from(resp.drag_delta().x / area.width().max(1.0)) * (hi - lo);
            if d != 0.0 {
                self.view = Some(clamp_view(lo - d, hi - d, full, min_w));
            }
        }
        // a click only marks: tuning stops the panorama, so that is a button
        if resp.clicked()
            && let Some(p) = resp.interact_pointer_pos()
            && p.x >= area.left()
        {
            self.marker = Some(mhz_at(p.x) * 1e6);
        }
    }
}

/// The bands of `plan` that touch `lo..hi` (Hz), low to high.
pub(super) fn bands_in(plan: &rusty_air_sdr_store::bandplan::Plan, lo: f64, hi: f64) -> Vec<&rusty_air_sdr_store::bandplan::Band> {
    let mut v: Vec<_> = plan.bands.iter().filter(|b| b.end_hz > lo && b.start_hz < hi && b.end_hz > b.start_hz).collect();
    v.sort_by(|a, b| a.start_hz.total_cmp(&b.start_hz));
    v
}

/// The colour of a band plan service.
fn service_colour(service: &str) -> Color32 {
    match service {
        "tv" => Color32::from_rgb(200, 120, 255),
        "fm" | "am" => Color32::from_rgb(255, 170, 60),
        "dab" => Color32::from_rgb(255, 120, 160),
        "air" => Color32::from_rgb(90, 190, 255),
        "pmr" => Color32::from_rgb(120, 230, 120),
        "marine" => Color32::from_rgb(60, 220, 220),
        "ham" => Color32::from_rgb(255, 230, 90),
        "ism" => Color32::from_rgb(230, 230, 230),
        _ => Color32::from_rgb(170, 170, 190),
    }
}

/// The level of `v` at `hz` (None: outside or not measured yet).
pub(super) fn level_at(v: &[f32], t: &Traces, hz: f64) -> Option<f32> {
    let bin = ((hz - t.start_hz) / t.bin_hz).round();
    (bin >= 0.0).then(|| v.get(bin as usize).copied()).flatten().filter(|x| *x > NO_DB)
}

impl super::Saved {
    fn trace_of<'a>(&self, t: &'a Traces) -> &'a [f32] {
        self.trace.of(t)
    }
}
