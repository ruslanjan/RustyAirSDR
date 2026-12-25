// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! ADALM-Pluto (PlutoSDR) and the clones that run its firmware, receive
//! only. Driver "pluto" has two ways to reach the radio (the user picks one,
//! `use=` of [`crate::choice`]), which set it up in the same way (this file):
//!
//! - `use=rust` (default): our own client of IIOD, the Pluto's IIO server,
//!   over TCP or the IIO interface of its USB device ([`iiod`], [`link`]);
//! - `use=vendor`: Analog Devices' libiio 0.x, loaded at run time, for when
//!   the built-in one does not work with a radio ([`native`]).
//!
//! The radio is an AD9363/AD9361: the RX local oscillator is
//! `ad9361-phy` / `altvoltage0` / `frequency`, the rate and the analog
//! bandwidth are `voltage0` / `sampling_frequency` and `rf_bandwidth`, the
//! gain is `voltage0` / `gain_control_mode` ("manual" or the radio's own
//! "slow_attack" AGC) and `hardwaregain` (one gain table in dB: the AD9361
//! has no amplifier switch, so nothing here switches one). Below 2.08 MS/s
//! the AD9361 needs a FIR filter; the Pluto's FPGA has a decimator by 8
//! instead (`cf-ad9361-lpc` / `voltage0` / `sampling_frequency`), which
//! gives rates down to 260 kS/s. Samples are I/Q of 12 bits in 16.
//!
//! The transmitter is never opened, and no transmit setting is written.
//!
//! Arguments: `host=192.168.2.1` (TCP, port 30431), `serial=` (USB, its
//! end), `uri=ip:...|usb:...` (as libiio writes it). With none, the first
//! Pluto on USB, else 192.168.2.1. The built-in driver tries 192.168.2.1
//! when USB fails and no `serial=` was given.

mod builtin;
pub use builtin::{Place, place};
pub mod iiod;
pub mod link;
pub mod native;
pub mod xml;

use crate::args::Args;
use crate::feed::{self, ByteStream, Feed, Reader};
use rusty_air_sdr_core::{Complex32, Error, GainStage, Hz, Result, Source, SourceControls};
use std::time::Duration;

/// The phy device: LO, rate, bandwidth, gain.
pub const PHY: &str = "ad9361-phy";
/// The receive stream device.
pub const RX: &str = "cf-ad9361-lpc";
const LO: Option<(&str, bool)> = Some(("altvoltage0", true));
const RX0: Option<(&str, bool)> = Some(("voltage0", false));
/// The Pluto's address on its USB network.
pub const DEFAULT_HOST: &str = "192.168.2.1";
/// The lowest rate of the AD9361 without a FIR filter.
const MIN_PHY_RATE: f64 = 2_083_334.0;
const MAX_PHY_RATE: f64 = 61_440_000.0;
/// The rates offered in the UI (any rate in 0.26..61.44 MS/s opens).
pub const RATES: [f64; 12] = [
    0.3e6, 0.5e6, 1.0e6, 1.5e6, 2.4e6, 3.0e6, 4.0e6, 5.0e6, 6.0e6, 8.0e6, 10.0e6, 20.0e6,
];

/// Reads and writes the attributes of the radio (IIOD or libiio).
pub trait Ctl: Send {
    fn read(
        &mut self,
        dev: &str,
        chan: Option<(&str, bool)>,
        attr: &str,
    ) -> std::result::Result<String, String>;
    fn write(
        &mut self,
        dev: &str,
        chan: Option<(&str, bool)>,
        attr: &str,
        v: &str,
    ) -> std::result::Result<(), String>;
}

/// The numbers of an attribute value: "[70000000 1 6000000000]" gives three,
/// "71.000000 dB" one.
pub fn numbers(v: &str) -> Vec<f64> {
    v.split(|c: char| c.is_whitespace() || c == '[' || c == ']' || c == ',')
        .filter_map(|t| t.parse().ok())
        .collect()
}

/// The rate plan for `want`: (AD9361 rate, FPGA decimation 1 or 8).
pub fn plan(want: f64, decimator: bool) -> (f64, u32) {
    let want = if want.is_finite() && want > 0.0 {
        want
    } else {
        2.4e6
    };
    if want < MIN_PHY_RATE && decimator {
        ((want * 8.0).clamp(MIN_PHY_RATE, MAX_PHY_RATE), 8)
    } else {
        (want.clamp(MIN_PHY_RATE, MAX_PHY_RATE), 1)
    }
}

/// The samples of one buffer: about 40 ms, at least 8192.
fn buffer_samples(rate: f64) -> usize {
    (((rate * 0.04) as usize).div_ceil(1024) * 1024).clamp(8192, 1 << 20)
}

/// What [`PlutoSource::start`] needs to open the sample stream.
pub type OpenStream =
    Box<dyn FnOnce(usize) -> Result<(Box<dyn ByteStream>, Option<Box<dyn Fn() + Send>>)>>;

/// A PlutoSDR as a source.
pub struct PlutoSource {
    ctl: Box<dyn Ctl>,
    reader: Reader,
    cancel: Option<Box<dyn Fn() + Send>>,
    rate: f64,
    freq: f64,
    freq_range: (f64, f64),
    gain_range: (f32, f32),
    /// None: the radio's AGC.
    gain: Option<f32>,
    /// The gain the radio last told.
    gain_now: f32,
    xo_base: Option<f64>,
    notes: Vec<String>,
    detail: String,
}

fn dev_err(name: &str, what: &str, e: String) -> Error {
    Error::Device(format!("{name}: {what}: {e}"))
}

impl PlutoSource {
    /// Opens the radio with the driver that `use=` names.
    pub fn open(args: &Args, rate: f64) -> Result<PlutoSource> {
        if crate::choice::chosen(args)? == crate::choice::VENDOR {
            native::open(args, rate)
        } else {
            builtin::open(args, rate)
        }
    }

    /// Sets the radio up through `ctl`, then opens the stream with `stream`.
    pub fn start(
        name: String,
        detail: String,
        mut ctl: Box<dyn Ctl>,
        want: f64,
        stream: OpenStream,
    ) -> Result<PlutoSource> {
        let n = name.as_str();
        ctl.read(PHY, LO, "frequency")
            .map_err(|e| dev_err(n, "this is not a PlutoSDR (no AD9361 receiver)", e))?;
        let mut notes = Vec::new();
        let rate = set_rate(ctl.as_mut(), want, &mut notes)
            .map_err(|e| dev_err(n, "cannot set the sample rate", e))?;
        let freq_range =
            match numbers(&ctl.read(PHY, LO, "frequency_available").unwrap_or_default())[..] {
                [lo, _, hi] if hi > lo => (lo, hi),
                _ => (70e6, 6e9),
            };
        let gain_range = gain_range(ctl.as_mut());
        let freq = ctl
            .read(PHY, LO, "frequency")
            .ok()
            .and_then(|v| numbers(&v).first().copied())
            .unwrap_or(0.0);
        let xo_base = ctl
            .read(PHY, None, "xo_correction")
            .ok()
            .and_then(|v| numbers(&v).first().copied());
        let samples = buffer_samples(rate);
        let (bytes, cancel) = stream(samples)?;
        let feed = Feed::new(name, feed::DEFAULT_QUEUE.max(samples * 4));
        let reader = Reader::bytes(
            feed,
            "rusty-air-sdr-pluto",
            bytes,
            feed::cs16_converter(2048.0),
            Duration::from_secs(3),
        )?;
        let mut s = PlutoSource {
            ctl,
            reader,
            cancel,
            rate,
            freq,
            freq_range,
            gain_range,
            gain: None,
            gain_now: 0.0,
            xo_base,
            notes,
            detail,
        };
        // as every radio without a gain in its arguments: the AGC, also when the
        // program before left a gain by hand
        if let Err(e) = s.set_gain(None) {
            log::warn!("{e}");
            s.notes
                .push(format!("The automatic gain could not be switched on: {e}"));
            s.read_gain();
        }
        Ok(s)
    }

    fn read_gain(&mut self) {
        if let Some(g) = self
            .ctl
            .read(PHY, RX0, "hardwaregain")
            .ok()
            .and_then(|v| numbers(&v).first().copied())
        {
            self.gain_now = g as f32;
        }
    }

    fn manual_gain(&mut self, db: f32) -> Result<()> {
        let db = db.clamp(self.gain_range.0, self.gain_range.1).round();
        let w = |s: &mut Self| -> std::result::Result<(), String> {
            s.ctl.write(PHY, RX0, "gain_control_mode", "manual")?;
            s.ctl.write(PHY, RX0, "hardwaregain", &format!("{db:.0}"))
        };
        w(self).map_err(|e| {
            Error::Device(format!(
                "{}: cannot set the gain: {e}",
                self.reader.feed.name
            ))
        })?;
        self.gain = Some(db);
        self.read_gain();
        Ok(())
    }
}

/// The receive gain range at the LO now ("[-3 1 71]"; it shrinks above 1.3 GHz).
fn gain_range(ctl: &mut dyn Ctl) -> (f32, f32) {
    match numbers(
        &ctl.read(PHY, RX0, "hardwaregain_available")
            .unwrap_or_default(),
    )[..]
    {
        [lo, _, hi] if hi > lo => (lo as f32, hi as f32),
        _ => (0.0, 71.0),
    }
}

/// Sets the rate (with the decimator below 2.08 MS/s) and the analog
/// bandwidth; returns the rate of the samples.
fn set_rate(
    ctl: &mut dyn Ctl,
    want: f64,
    notes: &mut Vec<String>,
) -> std::result::Result<f64, String> {
    let dec_rates = |c: &mut dyn Ctl| {
        numbers(
            &c.read(RX, RX0, "sampling_frequency_available")
                .unwrap_or_default(),
        )
    };
    let decimator = dec_rates(ctl).len() >= 2;
    let (phy, dec) = plan(want, decimator);
    ctl.write(PHY, RX0, "sampling_frequency", &format!("{phy:.0}"))?;
    let phy_now = ctl
        .read(PHY, RX0, "sampling_frequency")
        .ok()
        .and_then(|v| numbers(&v).first().copied())
        .unwrap_or(phy);
    if decimator {
        // the FPGA rates follow the phy rate: the full one, and 1/8 of it
        let r = dec_rates(ctl);
        let pick = if dec == 8 {
            r.iter().copied().fold(f64::INFINITY, f64::min)
        } else {
            r.iter().copied().fold(0.0, f64::max)
        };
        if pick.is_finite() && pick > 0.0 {
            ctl.write(RX, RX0, "sampling_frequency", &format!("{pick:.0}"))?;
        }
    }
    let rate = phy_now / f64::from(dec);
    let bw = rate.clamp(200e3, 56e6);
    if let Err(e) = ctl.write(PHY, RX0, "rf_bandwidth", &format!("{bw:.0}")) {
        log::warn!("PlutoSDR: rf_bandwidth {bw:.0}: {e}");
    }
    if want.is_finite() && (rate - want).abs() > want * 0.01 {
        notes.push(format!(
            "The PlutoSDR runs at {:.3} MS/s (asked {:.3} MS/s).",
            rate / 1e6,
            want / 1e6
        ));
    }
    if rate > 5.1e6 {
        notes.push("Above about 5 MS/s a PlutoSDR on USB 2.0 loses samples.".into());
    }
    Ok(rate)
}

impl Source for PlutoSource {
    fn sample_rate(&self) -> f64 {
        self.rate
    }

    fn center_frequency(&self) -> Hz {
        self.freq
    }

    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        if !f.is_finite() {
            return Err(Error::Format("PlutoSDR: no frequency".into()));
        }
        let (lo, hi) = self.freq_range;
        let want = f.clamp(lo, hi);
        self.notes.retain(|n| !n.contains("tunes"));
        if want != f {
            self.notes.push(format!(
                "This PlutoSDR tunes {:.0} to {:.0} MHz.",
                lo / 1e6,
                hi / 1e6
            ));
        }
        self.ctl
            .write(PHY, LO, "frequency", &format!("{want:.0}"))
            .map_err(|e| {
                Error::Device(format!(
                    "{}: cannot tune to {:.6} MHz: {e}",
                    self.reader.feed.name,
                    want / 1e6
                ))
            })?;
        self.freq = self
            .ctl
            .read(PHY, LO, "frequency")
            .ok()
            .and_then(|v| numbers(&v).first().copied())
            .unwrap_or(want);
        self.gain_range = gain_range(self.ctl.as_mut());
        self.read_gain();
        Ok(self.freq)
    }

    /// None: the radio's own AGC ("slow_attack"); Some: manual gain in dB.
    fn gain_control(&self) -> Option<rusty_air_sdr_core::GainControl> {
        let (min, max) = self.gain_range;
        Some(rusty_air_sdr_core::GainControl::db(min, max, 1.0, self.gain))
    }

    fn set_gain(&mut self, db: Option<f32>) -> Result<()> {
        match db {
            Some(d) => self.manual_gain(if d.is_finite() { d } else { 0.0 }),
            None => {
                self.ctl
                    .write(PHY, RX0, "gain_control_mode", "slow_attack")
                    .map_err(|e| {
                        Error::Device(format!(
                            "{}: cannot turn the AGC on: {e}",
                            self.reader.feed.name
                        ))
                    })?;
                self.gain = None;
                self.read_gain();
                Ok(())
            }
        }
    }

    fn read(&mut self, out: &mut [Complex32]) -> Result<usize> {
        self.reader.feed.read(out)
    }

    fn is_realtime(&self) -> bool {
        true
    }

    fn describe(&self) -> String {
        self.reader
            .feed
            .describe(&format!("{}, {} MS/s", self.detail, self.rate / 1e6))
    }

    fn controls(&self) -> SourceControls {
        SourceControls {
            ppm: self.xo_base.is_some(),
            ..SourceControls::default()
        }
    }

    /// The 40 MHz reference: `xo_correction` from the value the radio had at open.
    fn set_ppm(&mut self, ppm: f64) -> Result<()> {
        let base = self
            .xo_base
            .ok_or_else(|| Error::Unsupported("frequency correction".into()))?;
        let v = (base * (1.0 + ppm.clamp(-200.0, 200.0) * 1e-6)).round();
        self.ctl
            .write(PHY, None, "xo_correction", &format!("{v:.0}"))
            .map_err(|e| {
                Error::Device(format!(
                    "{}: cannot set the correction: {e}",
                    self.reader.feed.name
                ))
            })
    }

    fn sample_rates(&self) -> Vec<f64> {
        RATES.to_vec()
    }

    fn gain_stages(&self) -> Vec<GainStage> {
        let (lo, hi) = self.gain_range;
        vec![GainStage::new(
            "pluto.gain",
            "RX gain",
            (lo, hi),
            1.0,
            "dB",
            self.gain.unwrap_or(self.gain_now),
        )]
    }

    fn set_gain_stage(&mut self, key: &str, value: f32) -> Result<()> {
        if key != "pluto.gain" {
            return Err(Error::Unsupported(format!("gain stage {key}")));
        }
        self.manual_gain(value)
    }

    fn notes(&self) -> Vec<String> {
        self.notes.clone()
    }
}

impl Drop for PlutoSource {
    fn drop(&mut self) {
        self.reader.feed.request_stop();
        if let Some(c) = &self.cancel {
            c();
        }
        self.reader.stop();
    }
}

#[cfg(test)]
mod tests;
