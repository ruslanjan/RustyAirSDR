// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The spectrum plot (egui_plot): power in dBFS against frequency in MHz,
//! optional peak hold, the channel marker and the arrow at the radio's centre
//! frequency. The plot shows a view of the band (`view::FreqView`); the app
//! does the tuning, the zoom and the pan with the plot's response.

use super::spectrum_avg::TraceAverager;
use super::view::{bin_range, bins_band};
use super::waterfall::{WfLevels, reduce_max};
use super::waterfall_detail::{covers, noise_gain_db, remap};
use super::waterfall_look::WfLook;
use crate::format::format_freq;
use egui::{Color32, Rect, Stroke, Ui, pos2};
use egui_plot::{HLine, HoverPosition, Line, Plot, PlotPoint, PlotPoints, Span, Text, VLine};
use rusty_air_sdr_core::{Hz, ModeId};
use rusty_air_sdr_engine::SpectrumDetail;

/// Frequency span of the plot: the source's band.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Band {
    pub center: Hz,
    pub rate: f64,
}

impl Band {
    pub fn lo(&self) -> Hz {
        self.center - self.rate / 2.0
    }
    pub fn hi(&self) -> Hz {
        self.center + self.rate / 2.0
    }
    /// Frequency of bin `i` of `n` (DC in the middle, bin centres).
    pub fn bin_freq(&self, i: usize, n: usize) -> Hz {
        self.lo() + (i as f64 + 0.5) * self.rate / n.max(1) as f64
    }
}

/// Noise floor and peak of a spectrum: the 20th percentile and the maximum.
/// None for an empty or all-NaN spectrum.
pub fn floor_and_peak(spec: &[f32]) -> Option<(f32, f32)> {
    let mut v: Vec<f32> = spec.iter().copied().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return None;
    }
    // the plot asks for each frame: a selection, not a sort of all the bins
    let peak = v.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let k = v.len() / 5;
    let (_, floor, _) = v.select_nth_unstable_by(k, f32::total_cmp);
    Some((*floor, peak))
}

/// Display ranges that follow the floor: the spectrum from 10 dB under the
/// floor to 10 dB over the peak (at least 40 dB), the waterfall as `look`
/// says (by default from 3 dB under the floor to 37 dB over it: the noise
/// is a dark grain, not black, so a signal a dB or two over it shows). The
/// "Noise floor" control (`WfLook::floor_lift`) moves the bottom of both:
/// lifted, the noise sits higher in the spectrum; lowered, under its bottom.
pub fn auto_ranges(floor: f32, peak: f32, look: &WfLook) -> ((f32, f32), (f32, f32)) {
    let lo = floor - 10.0 - look.floor_lift();
    let hi = (peak + 10.0).max(lo + 40.0);
    ((lo, hi), look.range(floor))
}

/// Peak hold: keep the larger value of each bin. Resets when the size changes.
pub fn update_peak(peak: &mut Vec<f32>, spec: &[f32]) {
    if peak.len() != spec.len() {
        peak.clear();
        peak.extend_from_slice(spec);
        return;
    }
    for (p, &s) in peak.iter_mut().zip(spec) {
        if s.is_finite() && (s > *p || !p.is_finite()) {
            *p = s;
        }
    }
}

/// What the trace is drawn from: the spectrum of the whole band, or the
/// finer one of a part of it (`Snapshot::detail`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trace<'a> {
    pub db: &'a [f32],
    /// The part of the band that `db` covers (fractions; 0..1 = all).
    pub span: (f64, f64),
    /// Size of the FFT (bins over the whole band).
    pub fft: usize,
}

impl<'a> Trace<'a> {
    /// The finer spectrum when it covers `view` (Hz) of `band`, else the
    /// spectrum of the whole band.
    pub fn pick(spectrum: &'a [f32], detail: Option<&'a SpectrumDetail>, band: Band, view: Band) -> Trace<'a> {
        let part = |f: Hz| if band.rate > 0.0 { (f - band.lo()) / band.rate } else { 0.0 };
        match detail {
            Some(d) if !d.spectrum.is_empty() && covers(d.span, (part(view.lo()), part(view.hi()))) => Trace { db: &d.spectrum, span: d.span, fft: d.fft_size },
            _ => Trace { db: spectrum, span: (0.0, 1.0), fft: spectrum.len() },
        }
    }

    /// The band that `db` covers.
    pub fn band(&self, band: Band) -> Band {
        let (lo, hi) = (band.lo() + self.span.0 * band.rate, band.lo() + self.span.1 * band.rate);
        Band { center: (lo + hi) / 2.0, rate: hi - lo }
    }
}

/// Decimals of the MHz labels of the frequency axis for marks `step` MHz
/// apart: 3 (kHz) down to 7 (0.1 Hz), so a deep zoom has labels that differ.
pub fn axis_decimals(step: f64) -> usize {
    if !(step.is_finite() && step > 0.0) {
        return 3;
    }
    (-step.log10() - 1e-9).ceil().clamp(3.0, 7.0) as usize
}

/// Peak hold when the trace changes its part of the band or its FFT size
/// (`old` to `new`): the peaks that the old part has stay at their
/// frequencies, the rest starts from the trace.
pub fn carry_peak(peak: &mut Vec<f32>, old: (usize, (f64, f64)), new: &Trace<'_>) {
    let mut next = new.db.to_vec();
    remap(peak, old.1, new.span, noise_gain_db(old.0, new.fft), &mut next);
    for (p, &v) in next.iter_mut().zip(new.db) {
        if !p.is_finite() || v > *p {
            *p = v;
        }
    }
    *peak = next;
}

/// A move of the floor (dB) that the display range follows at once: a
/// gain change, not the jitter of the noise (the floor of a Welch frame
/// moves a few tenths of a dB from one frame to the next).
pub const RANGE_JUMP_DB: f32 = 3.0;

/// Exponential smoothing of the display range (so it does not flicker),
/// with a jump of the bottom by [`RANGE_JUMP_DB`] or more taken at once.
pub fn smooth(old: &mut Option<(f32, f32)>, new: (f32, f32), k: f32) -> (f32, f32) {
    let v = match *old {
        Some((a, _)) if (new.0 - a).abs() >= RANGE_JUMP_DB => new,
        Some((a, b)) => (a + (new.0 - a) * k, b + (new.1 - b) * k),
        None => new,
    };
    *old = Some(v);
    v
}

/// Part of the band on each side of the centre where a click only moves the
/// channel (as the C++ `tunedrag::clickPlan`). A click farther out retunes
/// the radio.
pub const INSIDE_FRAC: f64 = 0.45;

/// What a click or a typed frequency does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TunePlan {
    /// Only the channel moves: the new offset from the radio's centre.
    Offset(Hz),
    /// The radio retunes: the new centre (the offset becomes 0).
    Center(Hz),
}

/// Where a click on `target` (Hz, absolute) tunes, as the C++
/// `spectrumTune`: inside [`INSIDE_FRAC`] of the band only the channel
/// moves; outside it, the radio centre goes to the target. A source that
/// cannot retune (a file) always moves the channel only.
pub fn tune_plan(target: Hz, center: Hz, rate: f64, can_retune: bool) -> TunePlan {
    let offset = target - center;
    if !can_retune || !rate.is_finite() || offset.abs() < rate * INSIDE_FRAC { TunePlan::Offset(offset) } else { TunePlan::Center(target) }
}

#[derive(Default)]
pub struct SpectrumView {
    pub peak: Vec<f32>,
    /// FFT size and part of the band that `peak` is of.
    peak_of: (usize, (f64, f64)),
    last_seq: Option<u64>,
    spec_range: Option<(f32, f32)>,
    wf_range: Option<(f32, f32)>,
    shown: Option<(f32, f32)>,
    avg: TraceAverager,
}

/// What the spectrum reports back to the app.
pub struct SpectrumOut {
    /// The plot area: clicks, drags and the pointer (the app tunes with it).
    pub response: egui::Response,
    /// Screen x of the low and high edges of the view (the waterfall lines up with them).
    pub x_range: (f32, f32),
    /// How the waterfall colours its rows: the range to use (auto or
    /// fixed), or per row.
    pub wf_levels: WfLevels,
}

pub struct SpectrumParams<'a> {
    /// The spectrum of the whole band.
    pub spectrum: &'a [f32],
    pub seq: u64,
    /// The finer spectrum of the part on the screen, if the engine sent one.
    pub detail: Option<&'a SpectrumDetail>,
    /// The whole band of the source.
    pub band: Band,
    /// The centre that the radio is going to (the same as the band centre,
    /// but for the time of a retune): the arrow and the channel are there.
    pub tuned: Hz,
    /// The part of the frequency axis on the screen.
    pub view: Band,
    pub mode: ModeId,
    /// The edges of the channel marker relative to the channel, Hz.
    pub channel_band: (Hz, Hz),
    /// The channel, from `tuned`.
    pub offset: Hz,
    pub peak_hold: bool,
    pub auto_range: bool,
    pub spec_range: (f32, f32),
    pub wf_range: (f32, f32),
    /// Contrast and brightness of the waterfall with automatic levels.
    pub wf_look: WfLook,
    /// Averaging of the trace in time, seconds (0: off).
    pub avg_s: f32,
    /// Spectrum frames a second that the engine makes.
    pub fps: f32,
    pub height: f32,
    /// Draw the channel label (mode and frequency).
    pub labels: bool,
    /// Grid lines.
    pub grid: bool,
    /// A line at the noise floor.
    pub floor_line: bool,
}

/// Colour of the arrow at the radio's centre frequency.
pub const CENTER_COLOR: Color32 = Color32::from_rgb(255, 210, 60);
/// Colour of the line at the channel (where the mode listens).
pub const CHANNEL_COLOR: Color32 = Color32::from_rgb(255, 90, 80);

/// Where the centre arrow goes for a centre at screen `x` and a plot from
/// `left` to `right`: its x and its direction (-1 = the centre is left of
/// the view, 0 = in the view, 1 = right of it).
pub fn center_arrow(x: f32, left: f32, right: f32) -> (f32, i8) {
    if x < left {
        (left, -1)
    } else if x > right {
        (right, 1)
    } else {
        (x, 0)
    }
}

/// Draw the arrow of the radio's centre frequency at the top of `rect`.
/// It points down at the centre, or sideways when the centre is out of view.
pub fn paint_center_arrow(painter: &egui::Painter, rect: Rect, x: f32) {
    let (x, dir) = center_arrow(x, rect.left(), rect.right());
    let (s, top) = (5.0, rect.top());
    let pts = match dir {
        0 => vec![pos2(x - s, top), pos2(x + s, top), pos2(x, top + 1.6 * s)],
        -1 => vec![pos2(x + 1.6 * s, top + 1.0), pos2(x + 1.6 * s, top + 1.0 + 2.0 * s), pos2(x, top + 1.0 + s)],
        _ => vec![pos2(x - 1.6 * s, top + 1.0), pos2(x - 1.6 * s, top + 1.0 + 2.0 * s), pos2(x, top + 1.0 + s)],
    };
    painter.add(egui::Shape::convex_polygon(pts, CENTER_COLOR, Stroke::new(1.0, Color32::from_black_alpha(160))));
}

impl SpectrumView {
    pub fn reset_peak(&mut self) {
        self.peak.clear();
    }

    /// The dB range of the last frame drawn (bottom, top).
    pub fn shown_range(&self) -> Option<(f32, f32)> {
        self.shown
    }

    pub fn ui(&mut self, ui: &mut Ui, p: &SpectrumParams<'_>) -> SpectrumOut {
        let new = self.last_seq != Some(p.seq);
        // engine frames since the last one drawn: a slow screen (Low power,
        // a busy PC) skips some, and the average must still take its seconds
        let steps = match self.last_seq {
            _ if !new => 0,
            Some(last) if p.seq > last => (p.seq - last).min(1000) as u32,
            _ => 1,
        };
        self.last_seq = Some(p.seq);
        // the finer spectrum when it covers the view
        let trace = Trace::pick(p.spectrum, p.detail, p.band, p.view);
        let src = self.avg.trace(trace.db, trace.span, p.band.center, steps, p.avg_s, p.fps);
        if p.peak_hold && !self.peak.is_empty() && self.peak_of != (trace.fft, trace.span) {
            carry_peak(&mut self.peak, self.peak_of, &trace);
        }
        self.peak_of = (trace.fft, trace.span);
        if new && p.peak_hold {
            update_peak(&mut self.peak, trace.db);
        }
        if !p.peak_hold && !self.peak.is_empty() {
            self.peak.clear();
        }
        let (spec_range, wf_range) = if p.auto_range {
            match floor_and_peak(src) {
                Some((f, pk)) if new => {
                    let (s, w) = auto_ranges(f, pk, &p.wf_look);
                    (smooth(&mut self.spec_range, s, 0.2), smooth(&mut self.wf_range, w, 0.2))
                }
                _ => (self.spec_range.unwrap_or(p.spec_range), self.wf_range.unwrap_or(p.wf_range)),
            }
        } else {
            self.spec_range = None;
            self.wf_range = None;
            (p.spec_range, p.wf_range)
        };

        self.shown = Some(spec_range);
        let (band, view) = (trace.band(p.band), p.view);
        let (lo, hi) = (view.lo() / 1e6, view.hi() / 1e6);
        let n = src.len();
        let bins = bin_range(band, n, view);
        let part = bins_band(band, n, &bins);
        let cols = ((ui.available_width() * ui.ctx().pixels_per_point()) as usize).clamp(64, 4096);
        let to_points = |s: &[f32]| -> Vec<[f64; 2]> {
            let r = reduce_max(s.get(bins.clone()).unwrap_or(&[]), cols);
            let n = r.len();
            r.iter().enumerate().filter(|(_, v)| v.is_finite()).map(|(i, &v)| [part.bin_freq(i, n) / 1e6, f64::from(v)]).collect()
        };
        let trace = to_points(src);
        let peak = (p.peak_hold && self.peak.len() == n && n > 0).then(|| to_points(&self.peak));
        let dark = ui.visuals().dark_mode;
        let line_color = if dark { Color32::from_rgb(235, 235, 225) } else { Color32::from_rgb(30, 60, 120) };
        let peak_color = Color32::from_rgb(230, 150, 60);
        let marker = Color32::from_rgba_unmultiplied(120, 170, 255, 50);
        let (b_lo, b_hi) = p.channel_band;
        let ch = (p.tuned + p.offset) / 1e6;
        let ch_lo = ch + b_lo / 1e6;
        let ch_hi = ch + b_hi / 1e6;
        let floor_y = spec_range.0;

        let resp = Plot::new(("spectrum-plot", 0u8))
            .height(p.height)
            .allow_zoom(false)
            .allow_drag(false)
            .allow_scroll(false)
            .allow_boxed_zoom(false)
            .allow_double_click_reset(false)
            .allow_axis_zoom_drag(false)
            .show_x(false)
            .show_y(false)
            .show_grid(p.grid)
            .y_axis_min_width(34.0)
            .x_axis_formatter(|m, _| format!("{:.*}", axis_decimals(m.step_size), m.value))
            .y_axis_formatter(|m, _| format!("{:.0}", m.value))
            .label_formatter(|hp| {
                let (HoverPosition::NearDataPoint { position, .. } | HoverPosition::Elsewhere { position }) = hp;
                Some(format!("{}\n{:.1} dB", format_freq(position.x * 1e6), position.y))
            })
            .show(ui, |pu| {
                pu.set_plot_bounds_x(lo..=hi);
                pu.set_plot_bounds_y(f64::from(spec_range.0)..=f64::from(spec_range.1));
                pu.span(Span::new("", ch_lo..=ch_hi).fill(marker).border(Stroke::new(1.0, marker.gamma_multiply(2.0))));
                pu.vline(VLine::new("", ch).color(CHANNEL_COLOR).width(1.0));
                if p.floor_line
                    && let Some((f, _)) = floor_and_peak(src)
                {
                    pu.hline(HLine::new("noise floor", f64::from(f)).color(Color32::from_rgb(90, 170, 110)).width(1.0));
                }
                if p.labels {
                    // under the arrow at the top edge, whatever the height of the plot
                    let top = pu.transform().value_from_position(pu.transform().frame().center_top() + egui::vec2(0.0, 8.0)).y;
                    let text = format!("{}  {}", rusty_air_sdr_modes::registry::name(p.mode), format_freq(ch * 1e6));
                    pu.text(
                        Text::new("", PlotPoint::new(ch, top), egui::RichText::new(text).small())
                            .color(Color32::from_rgb(255, 200, 120))
                            .anchor(egui::Align2::CENTER_TOP),
                    );
                }
                if let Some(pk) = peak {
                    pu.line(Line::new("peak", PlotPoints::new(pk)).color(peak_color).width(1.0));
                }
                pu.line(Line::new("spectrum", PlotPoints::new(trace)).color(line_color).width(1.0).fill(floor_y).fill_alpha(0.12));
            });

        let t = &resp.transform;
        let x0 = t.position_from_point_x(lo);
        let x1 = t.position_from_point_x(hi);
        let rect = resp.response.rect;
        paint_center_arrow(&ui.painter_at(rect), rect, t.position_from_point_x(p.tuned / 1e6));
        let wf_levels = p.wf_look.levels(p.auto_range, wf_range);
        SpectrumOut { response: resp.response, x_range: (x0, x1), wf_levels }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_labels_get_decimals_as_the_zoom_deepens() {
        assert_eq!(axis_decimals(0.5), 3);
        assert_eq!(axis_decimals(0.001), 3);
        assert_eq!(axis_decimals(0.0001), 4);
        assert_eq!(axis_decimals(0.00005), 5);
        assert_eq!(axis_decimals(1e-9), 7);
        assert_eq!(axis_decimals(0.0), 3);
    }

    #[test]
    fn band_bins() {
        let b = Band { center: 100e6, rate: 2e6 };
        assert_eq!(b.lo(), 99e6);
        assert_eq!(b.hi(), 101e6);
        assert_eq!(b.bin_freq(0, 4), 99.25e6);
        assert_eq!(b.bin_freq(3, 4), 100.75e6);
    }

    #[test]
    fn arrow_stays_on_the_plot() {
        assert_eq!(center_arrow(50.0, 10.0, 90.0), (50.0, 0));
        assert_eq!(center_arrow(-500.0, 10.0, 90.0), (10.0, -1));
        assert_eq!(center_arrow(500.0, 10.0, 90.0), (90.0, 1));
    }

    #[test]
    fn floor() {
        let mut s = vec![-90.0f32; 100];
        s[50] = -20.0;
        s[3] = f32::NAN;
        assert_eq!(floor_and_peak(&s), Some((-90.0, -20.0)));
        assert_eq!(floor_and_peak(&[]), None);
        assert_eq!(floor_and_peak(&[f32::NAN]), None);
        let ((a, b), (c, d)) = auto_ranges(-90.0, -85.0, &WfLook::default());
        assert_eq!((a, b), (-100.0, -60.0));
        assert_eq!((c, d), (-93.0, -53.0));
        let look = WfLook { span_db: 15.0, below_db: 1.0, ..WfLook::default() };
        assert_eq!(auto_ranges(-90.0, -85.0, &look).1, (-91.0, -76.0));
        // the noise floor lowered 10 dB: the floor is under both bottoms
        let hidden = WfLook { below_db: -7.0, ..WfLook::default() };
        let ((a, _), (c, _)) = auto_ranges(-90.0, -85.0, &hidden);
        assert_eq!((a, c), (-90.0, -83.0));
        // lifted 10 dB: 20 dB of room under it in the spectrum
        let lifted = WfLook { below_db: 13.0, ..WfLook::default() };
        assert_eq!(auto_ranges(-90.0, -85.0, &lifted).0, (-110.0, -70.0));
    }

    #[test]
    fn the_trace_is_the_detail_when_it_covers_the_view() {
        let band = Band { center: 100e6, rate: 2e6 };
        let whole = vec![-90.0f32; 1024];
        let d = SpectrumDetail { spectrum: vec![-102.0; 4096], span: (0.5, 0.75), fft_size: 16384, rbw_hz: 244.7, seq: 1 };
        let inside = Band { center: 100.2e6, rate: 2e5 };
        let t = Trace::pick(&whole, Some(&d), band, inside);
        assert_eq!((t.db.len(), t.span, t.fft), (4096, (0.5, 0.75), 16384));
        assert_eq!(t.band(band), Band { center: 100.25e6, rate: 5e5 });
        // a view that leaves the detail, no detail, an empty one: the whole band
        let out = Band { center: 99.9e6, rate: 4e5 };
        for t in [Trace::pick(&whole, Some(&d), band, out), Trace::pick(&whole, None, band, inside), Trace::pick(&whole, Some(&SpectrumDetail::default()), band, inside)] {
            assert_eq!((t.db.len(), t.span, t.fft), (1024, (0.0, 1.0), 1024));
            assert_eq!(t.band(band), band);
        }
    }

    #[test]
    fn peak_hold_follows_the_trace() {
        // the whole band, 8 bins, a peak in bin 5; then a detail of 0.5..1 with 8 bins (FFT 16)
        let mut peak = vec![-90.0, -90.0, -90.0, -90.0, -90.0, -20.0, -90.0, -90.0];
        let db = [-93.0f32; 8];
        carry_peak(&mut peak, (8, (0.0, 1.0)), &Trace { db: &db, span: (0.5, 1.0), fft: 16 });
        // bin 5 of 8 is bins 2 and 3 of the detail, 3 dB down; the trace is never above its peak
        assert!((peak[2] + 23.01).abs() < 0.01 && (peak[3] + 23.01).abs() < 0.01, "{peak:?}");
        assert!(peak.iter().zip(&db).all(|(p, v)| p >= v));
        // back to the whole band: the part that the detail had keeps its peak
        let whole = [-90.0f32; 8];
        carry_peak(&mut peak, (16, (0.5, 1.0)), &Trace { db: &whole, span: (0.0, 1.0), fft: 8 });
        assert_eq!(peak.len(), 8);
        assert!((peak[5] + 20.0).abs() < 0.01 && peak[0] == -90.0, "{peak:?}");
    }

    #[test]
    fn peak_hold() {
        let mut p = Vec::new();
        update_peak(&mut p, &[1.0, 2.0]);
        update_peak(&mut p, &[3.0, f32::NAN]);
        assert_eq!(p, vec![3.0, 2.0]);
        update_peak(&mut p, &[0.0]);
        assert_eq!(p, vec![0.0]);
    }
}
