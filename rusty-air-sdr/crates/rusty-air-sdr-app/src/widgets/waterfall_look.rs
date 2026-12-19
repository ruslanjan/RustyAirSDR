// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! How the waterfall shows a weak signal: where the noise floor sits in
//! the colours and in the spectrum and how many dB the colours span (with
//! automatic levels), and the smoothing of its rows in time (OnAir's
//! "Auto: under the floor", "Auto: range" and "Waterfall time smoothing").
//! The controls are in the pop-up of the spectrum settings, on the desktop
//! and on the phone; the noise floor also has a slider beside the spectrum.

use super::waterfall::WfLevels;
use super::waterfall_rate::{ROW_RATES, RowCombine, rate_text};
use egui::Ui;
use serde::{Deserialize, Serialize};

/// Least and most dB the colours span with automatic levels.
pub const SPAN_DB: (f32, f32) = (10.0, 80.0);
/// Least and most dB under the noise floor where the colours start (less
/// than 0: the noise is under the start, black).
pub const BELOW_DB: (f32, f32) = (-12.0, 15.0);
/// `below_db` of the default look: the "Noise floor" control reads its
/// value from here (0 dB), so plus lifts the noise and minus hides it.
pub const DEFAULT_BELOW_DB: f32 = 3.0;
/// Longest smoothing of the rows, in seconds.
pub const MAX_SMOOTH_S: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WfLook {
    /// dB the colours span from their start (automatic levels): fewer dB
    /// give a weak signal brighter colours over the noise.
    pub span_db: f32,
    /// dB under the noise floor where the colours start (automatic
    /// levels): more lifts the noise, and what is just over it, out of the
    /// dark end of the map; less than 0 puts the noise in the black. The
    /// spectrum moves with it (`floor_lift`): the "Noise floor" control.
    pub below_db: f32,
    /// Each row averaged with the rows before it, in seconds (0: off).
    /// Smooths the noise; a short burst is smeared over a few rows.
    pub smooth_s: f32,
    /// Automatic levels taken for each row from its own noise floor, not
    /// for the whole view (OnAir has no such switch: its range follows
    /// slowly). A gain change then shows at once and leaves the colours of
    /// the old rows as they were; the colour scale reads dB over the floor.
    pub per_row: bool,
    /// Rows a second (0: a row for every spectrum frame). Slower rows
    /// keep a longer time on the screen, for watching a band.
    pub row_rate: f32,
    /// How the frames of a slower row are put together.
    pub combine: RowCombine,
}

impl Default for WfLook {
    fn default() -> Self {
        WfLook { span_db: 40.0, below_db: DEFAULT_BELOW_DB, smooth_s: 0.0, per_row: true, row_rate: 0.0, combine: RowCombine::Peak }
    }
}

impl WfLook {
    /// The values in their ranges (a hand-edited settings file).
    pub fn sane(self) -> WfLook {
        let d = WfLook::default();
        let fix = |v: f32, (lo, hi): (f32, f32), def: f32| if v.is_finite() { v.clamp(lo, hi) } else { def };
        WfLook {
            span_db: fix(self.span_db, SPAN_DB, d.span_db),
            below_db: fix(self.below_db, BELOW_DB, d.below_db),
            smooth_s: fix(self.smooth_s, (0.0, MAX_SMOOTH_S), d.smooth_s),
            per_row: self.per_row,
            row_rate: if self.row_rate.is_finite() { self.row_rate.clamp(0.0, ROW_RATES[1]) } else { 0.0 },
            combine: self.combine,
        }
    }

    /// The "Noise floor" control: dB the noise is lifted in the picture
    /// over the default (plus: higher in the spectrum and brighter in the
    /// waterfall; minus: lower and darker, down to out of sight).
    pub fn floor_lift(&self) -> f32 {
        self.below_db - DEFAULT_BELOW_DB
    }

    /// The waterfall range for a noise floor of `floor` dB.
    pub fn range(&self, floor: f32) -> (f32, f32) {
        let lo = floor - self.below_db;
        (lo, lo + self.span_db.max(SPAN_DB.0))
    }

    /// How the waterfall colours its rows: with `auto` levels, per row or
    /// from `range` (the automatic range of the whole view); without, from
    /// `range` (Min and Max).
    pub fn levels(&self, auto: bool, range: (f32, f32)) -> WfLevels {
        if auto && self.per_row {
            WfLevels::PerRow { below: self.below_db, span: self.span_db.max(SPAN_DB.0) }
        } else {
            WfLevels::Fixed(range.0, range.1)
        }
    }

    /// The sliders. `auto`: the levels follow the noise floor (the
    /// noise floor and the contrast only work then).
    pub fn controls(&mut self, ui: &mut Ui, auto: bool) {
        ui.add_enabled_ui(auto, |ui| {
            floor_slider(ui, &mut self.below_db).on_disabled_hover_text("Turn on Automatic levels, or set Min by hand");
            ui.label("Waterfall contrast");
            ui.add(egui::Slider::new(&mut self.span_db, SPAN_DB.1..=SPAN_DB.0).suffix(" dB").step_by(1.0))
                .on_hover_text("How many dB the colours span over the noise. Fewer dB: a weak signal stands out more brightly; strong ones reach the top colour sooner.")
                .on_disabled_hover_text("Turn on Automatic levels, or set Min and Max by hand");
            ui.checkbox(&mut self.per_row, "Levels per row")
                .on_hover_text("Each waterfall row takes its colours from its own noise floor: after a gain change a weak signal shows at once and the older rows keep their colours. The scale then reads dB over the floor. Off: one range for the whole view, which follows the floor slowly.")
                .on_disabled_hover_text("Turn on Automatic levels");
        });
        ui.label("Waterfall smoothing");
        ui.add(
            egui::Slider::new(&mut self.smooth_s, 0.0..=MAX_SMOOTH_S)
                .custom_formatter(|v, _| if v < 0.005 { "off".to_owned() } else { format!("{v:.2} s") })
                .step_by(0.05),
        )
        .on_hover_text("Averages each row with the rows before it: the noise gets smoother and a weak steady signal shows as a line. Short bursts are smeared over a few rows.");
        self.speed_controls(ui);
    }

    /// The speed of the waterfall: a list, not a combo box (a combo box
    /// closes the pop-up these controls are in), wrapped for the phone.
    fn speed_controls(&mut self, ui: &mut Ui) {
        ui.label("Waterfall speed").on_hover_text("Rows a second. Slower keeps more time on the screen, for watching a band; no frame is dropped, each row holds all the frames of its time.");
        ui.horizontal_wrapped(|ui| {
            for r in ROW_RATES {
                if ui.selectable_label(self.row_rate == r, rate_text(r)).clicked() {
                    self.row_rate = r;
                }
            }
        });
        if self.row_rate > 0.0 {
            ui.horizontal_wrapped(|ui| {
                ui.label("Each row holds");
                ui.selectable_value(&mut self.combine, RowCombine::Peak, "Peaks")
                    .on_hover_text("The highest level of each frequency in the row's time: a short burst still shows");
                ui.selectable_value(&mut self.combine, RowCombine::Mean, "Average")
                    .on_hover_text("The mean power of the row's time: smoother noise, a weak steady signal stands out; short bursts fade");
            });
        }
    }
}

/// The help of the "Noise floor" control.
pub const FLOOR_HELP: &str = "Where the noise sits in the picture. Plus lifts it higher in the spectrum and brighter in the waterfall, so what is just over it shows; minus pushes it down and darker, so the noise goes out of sight and only signals stay. Works with Automatic levels.";

/// The "Noise floor" slider over `below_db`, read as the lift over the
/// default (`WfLook::floor_lift`).
fn floor_slider(ui: &mut Ui, below_db: &mut f32) -> egui::Response {
    ui.label("Noise floor");
    let mut lift = *below_db - DEFAULT_BELOW_DB;
    let r = ui
        .add(
            egui::Slider::new(&mut lift, (BELOW_DB.0 - DEFAULT_BELOW_DB)..=(BELOW_DB.1 - DEFAULT_BELOW_DB))
                .custom_formatter(|v, _| format!("{v:+.1} dB"))
                .step_by(0.5),
        )
        .on_hover_text(FLOOR_HELP);
    if r.changed() {
        *below_db = (lift + DEFAULT_BELOW_DB).clamp(BELOW_DB.0, BELOW_DB.1);
    }
    r
}

/// Averages rows in power over time (`WfLook::smooth_s`). Starts again when
/// the rows change their size or their part of the band.
#[derive(Debug, Default)]
pub struct RowSmoother {
    pow: Vec<f32>,
    out: Vec<f32>,
    key: (usize, u64, u64),
}

impl RowSmoother {
    /// The row smoothed with a time constant of `tau` s at `fps` rows a
    /// second, or the row itself when `tau` is 0. `span`: the part of the
    /// band of the row (a new one starts again).
    pub fn smooth<'a>(&'a mut self, row: &'a [f32], span: (f64, f64), tau: f32, fps: f32) -> &'a [f32] {
        let key = (row.len(), span.0.to_bits(), span.1.to_bits());
        if tau < 0.005 || fps.is_nan() || fps <= 0.0 {
            self.pow.clear();
            return row;
        }
        let alpha = 1.0 - (-1.0 / (fps * tau)).exp();
        if self.key != key || self.pow.len() != row.len() {
            self.key = key;
            self.pow = row.iter().map(|&v| db_to_pow(v)).collect();
        } else {
            for (p, &v) in self.pow.iter_mut().zip(row) {
                *p += alpha * (db_to_pow(v) - *p);
            }
        }
        self.out.clear();
        // a bin with no data (-inf: no signal there) stays without data
        self.out.extend(self.pow.iter().zip(row).map(|(&p, &v)| if v.is_finite() { 10.0 * p.max(1e-30).log10() } else { v }));
        &self.out
    }
}

fn db_to_pow(v: f32) -> f32 {
    if v.is_finite() { 10f32.powf(v / 10.0) } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_and_sane_values() {
        let l = WfLook::default();
        assert_eq!(l.range(-100.0), (-103.0, -63.0));
        let bad = WfLook { span_db: f32::NAN, below_db: 99.0, smooth_s: -1.0, per_row: false, row_rate: 99.0, ..WfLook::default() }.sane();
        assert_eq!(bad, WfLook { span_db: 40.0, below_db: BELOW_DB.1, smooth_s: 0.0, per_row: false, row_rate: 10.0, ..WfLook::default() });
        // per row only with automatic levels
        assert_eq!(l.levels(true, (-100.0, -60.0)), WfLevels::PerRow { below: 3.0, span: 40.0 });
        assert_eq!(l.levels(false, (-100.0, -60.0)), WfLevels::Fixed(-100.0, -60.0));
        let whole = WfLook { per_row: false, ..l };
        assert_eq!(whole.levels(true, (-100.0, -60.0)), WfLevels::Fixed(-100.0, -60.0));
        // a settings file from before the switch: per row
        let old: WfLook = ron::from_str("(span_db: 30.0, below_db: 2.0, smooth_s: 0.5)").unwrap();
        assert!(old.per_row && old.row_rate == 0.0 && old.combine == RowCombine::Peak);
    }

    #[test]
    fn smoothing_flattens_the_noise_and_keeps_no_data() {
        let mut s = RowSmoother::default();
        // off: the row as it is
        assert_eq!(s.smooth(&[-90.0, -80.0], (0.0, 1.0), 0.0, 30.0), &[-90.0, -80.0]);
        let mut last = Vec::new();
        for i in 0..300 {
            let a = if i % 2 == 0 { -90.0 } else { -80.0 };
            last = s.smooth(&[a, f32::NEG_INFINITY], (0.0, 1.0), 1.0, 30.0).to_vec();
        }
        // the mean power of -90 and -80 dB is -82.6 dB: the row no longer jumps 10 dB
        assert!((last[0] + 82.6).abs() < 0.5, "{}", last[0]);
        assert_eq!(last[1], f32::NEG_INFINITY);
        // another part of the band starts again
        let r = s.smooth(&[-70.0, -70.0], (0.2, 0.4), 1.0, 30.0).to_vec();
        assert_eq!(r, vec![-70.0, -70.0]);
    }
}
