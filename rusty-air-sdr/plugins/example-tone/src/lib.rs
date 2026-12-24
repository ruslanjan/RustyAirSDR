// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The example plugin of RustyAirSDR (`rusty-air-sdr/docs/PLUGINS.md`).
//!
//! * The mode `example_tone` finds bursts of a carrier in the channel. For each burst it
//!   reports the length, the level and the frequency from the channel centre.
//! * The codec `example_ulaw` decodes G.711 mu-law speech (one byte for each sample).
//!
//! The signature of the example is in `plugin.toml`; a signature has no code.

mod ulaw;

use rusty_air_sdr_plugin_sdk::{Iq, Mode, export_codec, export_mode};
use std::f64::consts::TAU;

/// A burst must be this long to be reported, seconds.
const MIN_BURST: f64 = 0.005;
/// The power is smoothed over this time, seconds.
const SMOOTH: f64 = 0.0005;
/// The noise is the mean power of about this time between the bursts, seconds. It does not
/// change during a burst.
const NOISE_TIME: f64 = 0.02;
/// The power is less than a quarter of the highest power of the burst for this time, seconds: the
/// burst is over, and the power that is left is the noise. Thus the mode works again after the
/// first burst when the noise became stronger, for example with the gain.
const AFTER: f64 = 0.02;
/// A signal that is longer than this is no burst, seconds: it is not reported, and its power is
/// the new noise. Without this limit, a noise that became stronger is one burst without an end.
const MAX_BURST: f64 = 10.0;

struct ToneFinder {
    rate: f64,
    /// Burst power / noise power at which a burst starts (from the setting `threshold_db`).
    threshold: f64,
    /// Smoothed power of the signal and of the noise.
    power: f64,
    noise: f64,
    /// Samples seen since the start; the first 2 ms give the first estimate of the noise.
    seen: u64,
    prev: Iq,
    in_burst: bool,
    /// Samples since the start of the burst, and those since the power is low.
    age: u64,
    low: u64,
    /// The highest smoothed power of the burst.
    peak: f64,
    /// The samples of the burst with at least half of the peak power: their count and power.
    burst_len: u64,
    burst_power: f64,
    /// Sum of conj(previous) * sample over the burst: its angle is the phase step of a sample.
    step_re: f64,
    step_im: f64,
    bursts: u32,
}

impl ToneFinder {
    fn new(rate: f64, threshold: f64) -> Self {
        rusty_air_sdr_plugin_sdk::status("waiting for a burst", false, None);
        ToneFinder {
            rate,
            threshold,
            power: 0.0,
            noise: 0.0,
            seen: 0,
            prev: Iq::default(),
            in_burst: false,
            age: 0,
            low: 0,
            peak: 0.0,
            burst_len: 0,
            burst_power: 0.0,
            step_re: 0.0,
            step_im: 0.0,
            bursts: 0,
        }
    }

    fn end_burst(&mut self) {
        self.in_burst = false;
        let seconds = self.burst_len as f64 / self.rate;
        if seconds < MIN_BURST {
            return;
        }
        self.bursts += 1;
        let hz = self.step_im.atan2(self.step_re) * self.rate / TAU;
        let level_db = 10.0
            * (self.burst_power / self.burst_len as f64)
                .max(1e-12)
                .log10();
        let snr_db =
            10.0 * (self.burst_power / self.burst_len as f64 / self.noise.max(1e-12)).log10();
        let (ms, hz_text, level) = (
            format!("{:.0}", seconds * 1e3),
            // + 0.0 makes 0 from the -0 of a small negative frequency
            format!("{:.0}", hz.round() + 0.0),
            format!("{level_db:.1}"),
        );
        rusty_air_sdr_plugin_sdk::decode(&format!("burst {ms} ms at {hz_text} Hz, {level} dBFS"))
            .field("length_ms", &ms)
            .field("offset_hz", &hz_text)
            .field("level_dbfs", &level)
            .send();
        rusty_air_sdr_plugin_sdk::table_row(
            "bursts",
            &format!("{}\t{ms}\t{hz_text}\t{level}", self.bursts),
        );
        rusty_air_sdr_plugin_sdk::status(
            &format!("{} bursts, last at {hz_text} Hz", self.bursts),
            true,
            Some(snr_db as f32),
        );
    }
}

impl Mode for ToneFinder {
    fn open(_index: u32, sample_rate: f64) -> Option<Self> {
        rusty_air_sdr_plugin_sdk::table_define(
            "bursts",
            "Bursts",
            "No.\tLength, ms\tOffset, Hz\tLevel, dBFS",
        );
        Some(ToneFinder::new(sample_rate, 10.0))
    }

    fn process(&mut self, iq: &[Iq]) {
        let smooth = 1.0 / (SMOOTH * self.rate);
        let average = 1.0 / (NOISE_TIME * self.rate);
        let after = (AFTER * self.rate) as u64;
        let max_burst = (MAX_BURST * self.rate) as u64;
        let warm_up = (0.002 * self.rate) as u64;
        for s in iq {
            let p = f64::from(s.re * s.re + s.im * s.im);
            self.power += (p - self.power) * smooth;
            self.seen += 1;
            if self.seen <= warm_up || self.power < self.noise / 4.0 {
                // The receiver can start in the middle of a burst. This estimate is then much
                // too high, but it goes down as soon as the burst ends.
                self.noise = self.power;
            }
            // not 0: a file can start with samples that are all 0
            self.noise = self.noise.max(1e-12);

            if !self.in_burst && self.power > self.noise * self.threshold {
                self.in_burst = true;
                (self.age, self.low) = (0, 0);
                (self.peak, self.burst_len, self.burst_power) = (0.0, 0, 0.0);
                (self.step_re, self.step_im) = (0.0, 0.0);
            } else if self.in_burst && self.power < self.noise * self.threshold * 0.5 {
                self.end_burst();
            }
            if self.in_burst {
                self.age += 1;
                self.peak = self.peak.max(self.power);
                self.low = if self.power < self.peak / 4.0 { self.low + 1 } else { 0 };
                if self.low > after {
                    self.noise = self.power;
                    self.end_burst();
                } else if self.age > max_burst {
                    self.noise = self.power;
                    self.in_burst = false;
                }
                // the smoothed power goes down slowly after the burst: that part is not counted
                if self.power > self.peak * 0.5 {
                    self.burst_len += 1;
                    self.burst_power += p;
                    self.step_re += f64::from(self.prev.re * s.re + self.prev.im * s.im);
                    self.step_im += f64::from(self.prev.re * s.im - self.prev.im * s.re);
                }
            } else {
                // after the test for a burst: its first sample is not noise
                self.noise += (self.power - self.noise) * average;
            }
            self.prev = *s;
        }
    }

    fn param(&mut self, key: &str, value: &str) -> bool {
        match (key, value.parse::<f64>()) {
            ("threshold_db", Ok(db)) => {
                self.threshold = 10f64.powf(db / 10.0);
                true
            }
            _ => false,
        }
    }

    fn reset(&mut self) {
        // The program keeps the table and removes its rows. The settings stay.
        *self = ToneFinder::new(self.rate, self.threshold);
    }

    fn flush(&mut self) {
        if self.in_burst {
            self.end_burst();
        }
    }
}

export_mode!(ToneFinder);
export_codec!(ulaw::Ulaw);
