// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The spectrum plot (egui_plot): power in dBFS against frequency in MHz,
//! optional peak hold, the channel marker and the arrow at the radio's centre
//! frequency. The plot shows a view of the band (`view::FreqView`); the app
//! does the tuning, the zoom and the pan with the plot's response.

use super::auto_levels::{AutoLevels, auto_ranges};
use super::band_edges::{BandEdges, floor_and_peak};
use super::spectrum_avg::{TraceAverager, smooth_columns};
use super::spectrum_trace::{PeakHold, detail_wanted};
pub use super::spectrum_trace::Trace;
use super::view::{bin_range, bins_band};
use super::waterfall::{WfLevels, reduce_max};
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

/// Decimals of the MHz labels of the frequency axis for marks `step` MHz
/// apart: 3 (kHz) down to 7 (0.1 Hz), so a deep zoom has labels that differ.
pub fn axis_decimals(step: f64) -> usize {
    if !(step.is_finite() && step > 0.0) {
        return 3;
    }
    (-step.log10() - 1e-9).ceil().clamp(3.0, 7.0) as usize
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
    peak: PeakHold,
    last_seq: Option<u64>,
    /// The source was changed after that frame.
    other_source: bool,
    /// Centre, rate and FFT size of the trace of the levels.
    levels_of: (Hz, f64, usize),
    levels: AutoLevels,
    edges: BandEdges,
    /// The part of the band between the filter edges.
    inner: (f64, f64),
    shown: Option<(f32, f32)>,
    avg: TraceAverager,
    measured_bins: usize,
    preview_noise: Option<PreviewNoise>,
    /// Frames for which the automatic levels wait for the finer spectrum.
    waited: u32,
}

/// A short FFT collects more noise in each bin. Refer the displayed
/// background to the normal bin width, tapering off the correction for
/// signals above the noise. The snapshot keeps the measured powers.
#[derive(Clone, Copy)]
struct PreviewNoise {
    floor: f32,
    gain: f32,
}

impl PreviewNoise {
    fn level(self, db: f32) -> f32 {
        // floor_and_peak uses the 20th percentile. Single-frame noise
        // maxima can be about 10 dB above it after column reduction.
        let noise = ((self.floor + 18.0 - db) / 8.0).clamp(0.0, 1.0);
        db + noise * self.gain
    }
}

/// The automatic levels wait at most this long for the finer spectrum, seconds: a deep zoom takes 2 s of samples.
const WAIT_S: f32 = 3.0;

/// What the spectrum reports back to the app.
pub struct SpectrumOut {
    /// The plot area: clicks, drags and the pointer (the app tunes with it).
    pub response: egui::Response,
    /// Screen x of the low and high edges of the view (the waterfall lines up with them).
    pub x_range: (f32, f32),
    /// How the waterfall colours its rows: the range to use (auto or
    /// fixed), or per row.
    pub wf_levels: WfLevels,
    /// The part of the band between the radio's filter edges (fractions):
    /// the noise floor is taken there.
    pub inner: (f64, f64),
}

pub struct SpectrumParams<'a> {
    /// The spectrum of the whole band.
    pub spectrum: &'a [f32],
    pub seq: u64,
    /// The part of the band that holds signal (fractions; not all of it
    /// when the radio is tuned beside its DC spike).
    pub valid: (f64, f64),
    /// The part between the radio's filter edges, when the radio tells it
    /// (fractions); else the edges are looked for in the spectrum.
    pub usable: Option<(f64, f64)>,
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
    /// Extra power averaging of the trace in time, seconds (0: off).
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

/// The middle of a label `width` points wide for the line at `x`: over the line, but all of it in `left..right`.
fn label_x(x: f32, width: f32, left: f32, right: f32) -> f32 {
    let half = width / 2.0 + 3.0;
    if right - left <= 2.0 * half { (left + right) / 2.0 } else { x.clamp(left + half, right - half) }
}

impl SpectrumView {
    /// Actual FFT size before a short drag frame was interpolated to the
    /// normal display grid. Zero means one measured bin per grid point.
    pub fn set_measured_bins(&mut self, bins: usize) {
        if self.measured_bins != bins {
            self.measured_bins = bins;
            self.avg = TraceAverager::default();
            self.preview_noise = None;
        }
    }

    /// Give incoming waterfall rows the same background level as the
    /// trace. Leave the actual received bins untouched.
    pub fn match_preview_floor(&self, db: &mut std::borrow::Cow<'_, [f32]>) {
        if let Some(noise) = self.preview_noise {
            for v in db.to_mut() {
                *v = noise.level(*v);
            }
        }
    }

    pub fn reset_peak(&mut self) {
        self.peak = PeakHold::default();
    }

    /// Another source: the next new frame has other filter edges and levels.
    pub fn new_source(&mut self) {
        self.other_source = true;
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
        // the frames of a new source count from the start
        let new_source = (new && std::mem::take(&mut self.other_source)) || self.last_seq.is_none_or(|last| p.seq < last);
        self.last_seq = Some(p.seq);
        // the finer spectrum when it covers the view
        let trace = Trace::pick(p.spectrum, p.detail, p.band, p.view);
        if new_source || self.levels_of.1 != p.band.rate {
            self.avg = TraceAverager::default();
            // A repaint between switching sources and receiving fresh data
            // can have filled peak hold again with the previous spectrum.
            self.reset_peak();
        }
        // A deep zoom can reuse a detail across several whole-band frames.
        let stale = trace.fft > p.spectrum.len() && p.detail.is_some_and(|d| d.seq != p.seq);
        let preview = trace.fft == p.spectrum.len() && (1..trace.fft).contains(&self.measured_bins);
        // Never average or latch the interpolated bins into the next
        // full-resolution frame, even if it has the same centre.
        let src = if preview {
            trace.db
        } else {
            self.avg.trace(trace.db, trace.own.1, trace.own.0, if stale { 0 } else { steps }, p.avg_s, p.fps)
        };
        if !p.peak_hold {
            self.peak.db.clear();
        } else if !preview {
            self.peak.follow(&trace, p.band, new);
        }
        if new_source {
            self.edges.reset();
        }
        if new {
            self.inner = self.edges.inner(p.usable, p.spectrum, p.valid, p.band.rate, p.band.center, steps);
        }
        // the floor of the whole band's wide bins is some 10 dB higher: the levels do not jump there and back while the
        // finer spectrum is on its way
        let waits = trace.span == (0.0, 1.0) && detail_wanted(p.spectrum.len(), p.band, p.view);
        self.waited = if waits { self.waited.saturating_add(steps) } else { 0 };
        let same_source = !new_source && self.levels_of.1 == p.band.rate;
        let holds = waits && same_source && self.waited as f32 <= WAIT_S * p.fps && self.levels.shown().is_some();
        let levels = if new && (preview || !holds) { floor_and_peak(src, trace.span, self.inner) } else { None };
        if new {
            self.preview_noise = levels.filter(|_| preview).map(|(floor, _)| PreviewNoise {
                floor,
                gain: super::waterfall_detail::noise_gain_db(self.measured_bins, trace.fft),
            });
        }
        let level = |db| self.preview_noise.map_or(db, |noise| noise.level(db));
        if !holds {
            let (moved, fft) = ((p.band.center - self.levels_of.0).abs(), self.levels_of.2);
            // Even a fast drag can move over half a capture between frames.
            // Keep the scale while captures overlap, never the old samples.
            if !same_source || fft != trace.fft || moved >= p.band.rate {
                self.levels.new_band();
            } else if moved > 0.0 {
                self.levels.dragged();
            }
            self.levels_of = (p.band.center, p.band.rate, trace.fft);
            if let Some((f, pk)) = levels {
                self.levels.update(level(f), level(pk), steps);
            }
        }
        let (spec_range, wf_range) = match self.levels.shown() {
            Some((f, pk)) if p.auto_range => auto_ranges(f, pk, &p.wf_look),
            _ => (p.spec_range, p.wf_range),
        };

        self.shown = Some(spec_range);
        let (band, view) = (trace.band(p.band), p.view);
        let (lo, hi) = (view.lo() / 1e6, view.hi() / 1e6);
        let n = src.len();
        let bins = bin_range(band, n, view);
        let part = bins_band(band, n, &bins);
        let cols = ((ui.available_width() * ui.ctx().pixels_per_point()) as usize).clamp(64, 4096);
        let to_points = |s: &[f32], live: bool| -> Vec<[f64; 2]> {
            let mut r = reduce_max(s.get(bins.clone()).unwrap_or(&[]), cols);
            if live && preview {
                for db in &mut r {
                    *db = level(*db);
                }
            }
            // Leave individual FFT bins and the peak-hold envelope exact.
            if live && bins.len() > cols {
                smooth_columns(&mut r);
            }
            let n = r.len();
            // Cover the half-bin at each capture edge. At deep zoom just
            // one coarse bin may be on screen while waiting for detail.
            let mut points = Vec::with_capacity(n + 2);
            if let Some(&v) = r.first().filter(|v| v.is_finite()) {
                points.push([part.lo() / 1e6, f64::from(v)]);
            }
            points.extend(r.iter().enumerate().filter(|(_, v)| v.is_finite()).map(|(i, &v)| [part.bin_freq(i, n) / 1e6, f64::from(v)]));
            if let Some(&v) = r.last().filter(|v| v.is_finite()) {
                points.push([part.hi() / 1e6, f64::from(v)]);
            }
            points
        };
        let trace = to_points(src, true);
        let peak = (p.peak_hold && !preview && self.peak.db.len() == n && n > 0).then(|| to_points(&self.peak.db, false));
        let dark = ui.visuals().dark_mode;
        let line_color = if dark { Color32::from_rgb(230, 244, 255) } else { Color32::from_rgb(30, 60, 120) };
        let peak_color = Color32::from_rgb(230, 150, 60);
        let marker = Color32::from_rgba_unmultiplied(120, 170, 255, 50);
        let (b_lo, b_hi) = p.channel_band;
        let ch = (p.tuned + p.offset) / 1e6;
        let ch_lo = ch + b_lo / 1e6;
        let ch_hi = ch + b_hi / 1e6;
        let floor_y = spec_range.0;

        // the label is all on the plot, also for a channel at the edge of it
        let label = (p.labels && (lo..=hi).contains(&ch)).then(|| {
            let text = format!("{}  {}", rusty_air_sdr_modes::registry::name(p.mode), format_freq(ch * 1e6));
            let font = egui::TextStyle::Small.resolve(ui.style());
            let width = ui.fonts_mut(|f| f.layout_no_wrap(text.clone(), font, Color32::WHITE).size().x);
            (text, width)
        });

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
                if p.floor_line && let Some(f) = self.levels.noise() {
                    pu.hline(HLine::new("noise floor", f64::from(f)).color(Color32::from_rgb(90, 170, 110)).width(1.0));
                }
                if let Some((text, width)) = label {
                    // under the arrow at the top edge, whatever the height of the plot
                    let (t, f) = (pu.transform(), pu.transform().frame());
                    let x = label_x(t.position_from_point_x(ch), width, f.left(), f.right());
                    let at = t.value_from_position(pos2(x, f.top() + 8.0));
                    pu.text(
                        Text::new("", PlotPoint::new(at.x, at.y), egui::RichText::new(text).small())
                            .color(Color32::from_rgb(255, 200, 120))
                            .anchor(egui::Align2::CENTER_TOP),
                    );
                }
                if let Some(pk) = peak {
                    pu.line(Line::new("peak", PlotPoints::new(pk)).color(peak_color).width(1.0));
                }
                let line = Line::new("spectrum", PlotPoints::new(trace)).width(1.0).fill(floor_y);
                // Keep a pale stroke over a blue fill in a single plot item.
                pu.line(if dark {
                    line.color(Color32::from_rgb(32, 124, 214)).fill_alpha(0.32)
                        .gradient_color(std::sync::Arc::new(move |_| line_color), false)
                } else {
                    line.color(line_color).fill_alpha(0.12)
                });
            });

        let t = &resp.transform;
        let x0 = t.position_from_point_x(lo);
        let x1 = t.position_from_point_x(hi);
        let rect = resp.response.rect;
        paint_center_arrow(&ui.painter_at(rect), rect, t.position_from_point_x(p.tuned / 1e6));
        let wf_levels = p.wf_look.levels(p.auto_range, wf_range);
        SpectrumOut { response: resp.response, x_range: (x0, x1), wf_levels, inner: self.inner }
    }
}

#[cfg(test)]
#[path = "spectrum_levels_tests.rs"]
mod levels_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_label_of_the_channel_is_all_on_the_plot() {
        assert_eq!(label_x(200.0, 100.0, 40.0, 340.0), 200.0);
        assert_eq!(label_x(45.0, 100.0, 40.0, 340.0), 93.0);
        assert_eq!(label_x(338.0, 100.0, 40.0, 340.0), 287.0);
        assert_eq!(label_x(45.0, 400.0, 40.0, 340.0), 190.0);
    }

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
}
