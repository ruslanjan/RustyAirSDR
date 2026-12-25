// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! One gain stage of a radio, for [`crate::Source::gain_stages`].

use serde::{Deserialize, Serialize};

/// The overall gain and the settings a source can actually take. An
/// independent set of manual stages need not correspond to any table step.
#[derive(Debug, Clone, PartialEq)]
pub struct GainControl {
    pub value: Option<f32>,
    pub manual_stages: bool,
    pub auto: bool,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub unit: &'static str,
    /// Non-uniform tuner steps in tenths of a dB, in ascending order.
    pub tenths: Vec<i32>,
}

impl GainControl {
    pub fn db(min: f32, max: f32, step: f32, value: Option<f32>) -> Self {
        Self { min, max, step, value, auto: true, manual_stages: false, unit: "dB", tenths: Vec::new() }
    }

    pub fn fixed() -> Self {
        Self { auto: false, ..Self::db(0.0, 0.0, 1.0, None) }
    }

    pub fn hf_plus(value: Option<f32>) -> Self {
        // Halfway between steps the HF+ rounds attenuation up.
        let value = value.map(|v| 48.0 - ((48.0 - v.clamp(0.0, 48.0)) / 6.0).round() * 6.0);
        Self::db(0.0, 48.0, 6.0, value)
    }

    pub fn rtl(mut tenths: Vec<i32>, value: Option<f32>) -> Self {
        tenths.sort_unstable();
        tenths.dedup();
        let (Some(&min), Some(&max)) = (tenths.first(), tenths.last()) else {
            return Self::fixed();
        };
        let mut c = Self::db(min as f32 / 10.0, max as f32 / 10.0, 0.1, value);
        c.tenths = tenths;
        c.value = value.map(|v| c.snap(v));
        c
    }

    pub fn snap(&self, value: f32) -> f32 {
        let v = value.clamp(self.min, self.max);
        if !self.tenths.is_empty() {
            let want = (v * 10.0).round() as i32;
            let g = self.tenths.iter().min_by_key(|&&g| g.abs_diff(want)).unwrap();
            return *g as f32 / 10.0;
        }
        (self.min + ((v - self.min) / self.step).round() * self.step).min(self.max)
    }
}

/// One gain stage of a radio (an LNA, a mixer, a VGA ...) that the user can
/// set by itself. The amplifier switch of a radio is not a stage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GainStage {
    /// The name in commands and saved settings, with the radio family in
    /// front ("hackrf.lna"): the stages of two radios never share a key.
    pub key: String,
    /// The name on the screen ("LNA").
    pub label: String,
    pub min: f32,
    pub max: f32,
    /// The distance between two settings (8 for the HackRF LNA).
    pub step: f32,
    /// "dB", or empty when the values are the steps of the chip.
    pub unit: String,
    /// The value the radio has now.
    pub value: f32,
    /// The radio's own automatic gain sets this stage, and does not tell the
    /// value: `value` means nothing.
    #[serde(default)]
    pub auto: bool,
}

impl GainStage {
    pub fn new(key: &str, label: &str, range: (f32, f32), step: f32, unit: &str, value: f32) -> GainStage {
        GainStage {
            key: key.to_owned(),
            label: label.to_owned(),
            min: range.0,
            max: range.1,
            step,
            unit: unit.to_owned(),
            value,
            auto: false,
        }
    }

    /// `v` as a setting of this stage: inside the range, on a step. NaN is the least.
    pub fn snap(&self, v: f32) -> f32 {
        if !v.is_finite() {
            return self.min;
        }
        let step = if self.step > 0.0 { self.step } else { 1.0 };
        let n = ((v.clamp(self.min, self.max) - self.min) / step).round();
        (self.min + n * step).min(self.max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_follows_the_attenuator_and_tuner_tables() {
        assert_eq!(GainControl::hf_plus(Some(45.0)).value, Some(42.0));
        assert_eq!(GainControl::hf_plus(Some(51.0)).value, Some(48.0));
        let c = GainControl::rtl(vec![496, 297, -10, 302], Some(30.0));
        assert_eq!((c.min, c.max, c.value), (-1.0, 49.6, Some(30.2)));
        assert_eq!(c.snap(-2.0), -1.0);
    }

    #[test]
    fn snap_keeps_a_value_in_range_and_on_a_step() {
        let s = GainStage::new("hackrf.lna", "LNA", (0.0, 40.0), 8.0, "dB", 16.0);
        assert_eq!(s.snap(19.0), 16.0);
        assert_eq!(s.snap(21.0), 24.0);
        assert_eq!(s.snap(-5.0), 0.0);
        assert_eq!(s.snap(99.0), 40.0);
        assert_eq!(s.snap(f32::NAN), 0.0);
    }
}
