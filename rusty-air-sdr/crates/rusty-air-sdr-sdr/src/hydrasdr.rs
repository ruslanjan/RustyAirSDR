// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The HydraSDR RFOne through the vendor's libhydrasdr (driver "hydrasdr"
//! with `use=vendor`) and the Airspy R2 / Mini through libairspy (driver
//! "airspy" with `use=vendor`); the FFI is the crate `rusty-air-sdr-hydrasdr`,
//! one wrapper for both since libhydrasdr is libairspy's API renamed. Our
//! own driver for both radios, the default, is [`crate::airspy`]; the
//! Source section's Driver list (see [`crate::choice`]) lets the user fall
//! back on the vendor's code.
//!
//! Arguments as the own driver: `serial=`, `gain=`, `gainmode=`, `lna=`,
//! `mixer=`, `vga=`, `bias=on`, `port=ant|cable1|cable2` (RFOne), `ppm=`, `freq=`.

use crate::airspy::stages::{GainPort, Stage};
use crate::airspy::{self, AirspyConfig, AirspyGain, Board, hydra, pick_rate};
use crate::args::Args;
use crate::feed::{DEFAULT_QUEUE, Feed};
use crate::usb::Found;
use rusty_air_sdr_core::{Complex32, Error, GainStage, Hz, Result, Source, SourceControls};
use rusty_air_sdr_hydrasdr::{Device, Lib};
use std::sync::Arc;

/// The Radio list name of an RFOne on the app's own driver.
pub fn picker_name(f: &Found) -> String {
    let tail = rusty_air_sdr_core::serial_tail(&f.serial);
    format!("HydraSDR RFOne {tail}").trim().to_owned()
}

/// Whether libhydrasdr loads, for the Driver list (cached by the loader).
pub fn vendor_status() -> std::result::Result<(), String> {
    match rusty_air_sdr_hydrasdr::load_problem() {
        None => Ok(()),
        Some(p) => Err(p),
    }
}

/// Whether libairspy loads, for the Driver list (cached by the loader).
pub fn airspy_vendor_status() -> std::result::Result<(), String> {
    match rusty_air_sdr_hydrasdr::load_problem_of(Lib::Airspy) {
        None => Ok(()),
        Some(p) => Err(p),
    }
}

/// `serial=` as the library's number: the hex digits after "HYDRASDR SN:"
/// or "AIRSPY SN:".
pub fn parse_serial(s: &str) -> Result<u64> {
    let t = s.trim();
    let t = t.rsplit_once("SN:").map_or(t, |(_, n)| n).trim();
    let t = t.trim_start_matches("0x");
    u64::from_str_radix(t, 16)
        .map_err(|_| Error::Format(format!("serial={s} is not a hex serial number")))
}

fn lib_of(b: Board) -> Lib {
    match b {
        Board::HydraSdr => Lib::HydraSdr,
        Board::Airspy => Lib::Airspy,
    }
}

fn dev(e: String) -> Error {
    Error::Device(e)
}

/// An RFOne receiving through libhydrasdr, or an Airspy through libairspy.
pub struct HydraLibSource {
    dev: Device,
    feed: Arc<Feed>,
    cfg: AirspyConfig,
    rate: f64,
    center: Hz,
}

/// The RFOne through libhydrasdr.
pub fn open(a: &Args, rate: f64) -> Result<HydraLibSource> {
    open_board(Board::HydraSdr, a, rate)
}

/// The Airspy R2 / Mini through libairspy.
pub fn open_airspy(a: &Args, rate: f64) -> Result<HydraLibSource> {
    open_board(Board::Airspy, a, rate)
}

fn open_board(board: Board, a: &Args, rate: f64) -> Result<HydraLibSource> {
    let lib = lib_of(board);
    let label = board.label();
    if let Some(p) = rusty_air_sdr_hydrasdr::load_problem_of(lib) {
        return Err(Error::Device(format!("{label}: {p}")));
    }
    let mut cfg = AirspyConfig::from_args(a, rate)?;
    cfg.board = board;
    let serial = a.get("serial").map_or(Ok(0), parse_serial)?;
    let mut d = Device::open_with(lib, serial).map_err(dev)?;
    let rates = d.samplerates();
    let (_, r) = pick_rate(&rates, cfg.rate)
        .ok_or_else(|| Error::Device(format!("{label}: {} lists no sample rates", lib.name())))?;
    d.set_samplerate(r).map_err(dev)?;
    if board == Board::HydraSdr {
        if cfg.bias && !airspy::has_bias_tee(&cfg) {
            log::warn!("{}; left off", airspy::NO_BIAS_HERE);
            cfg.bias = false;
        }
        d.set_port(cfg.port).map_err(dev)?;
    } else {
        cfg.port = 0;
    }
    d.set_freq(airspy::freq_word(cfg.center, cfg.ppm))
        .map_err(dev)?;
    cfg.gain.apply(&mut d)?;
    if cfg.bias {
        d.set_bias(true).map_err(dev)?;
    } else if d.has_bias()
        // the radio may still have it on from another program
        && let Err(e) = d.set_bias(false)
    {
        log::warn!("{e}");
    }
    let version = d.version();
    let tail = format!("{serial:016X}");
    let model = match board {
        Board::HydraSdr => "HydraSDR RFOne",
        Board::Airspy => "Airspy",
    };
    let name = if serial == 0 {
        format!("{model} (library)")
    } else {
        format!("{model} {} (library)", &tail[12..])
    };
    if !version.is_empty() {
        log::info!("{name}: firmware {version}");
    }
    let feed = Feed::new(name, DEFAULT_QUEUE);
    let f = feed.clone();
    d.start(Box::new(move |s: &[Complex32], lost| f.push_after(lost, s)))
        .map_err(dev)?;
    Ok(HydraLibSource {
        dev: d,
        feed,
        rate: f64::from(r),
        center: cfg.center,
        cfg,
    })
}

impl GainPort for Device {
    fn set_value(&mut self, stage: Stage, v: u8) -> Result<()> {
        match stage {
            Stage::Lna => self.set_lna_gain(v),
            Stage::Mixer => self.set_mixer_gain(v),
            Stage::Vga => self.set_vga_gain(v),
        }
        .map_err(dev)
    }

    fn set_agc(&mut self, stage: Stage, on: bool) -> Result<()> {
        match stage {
            Stage::Lna => self.set_lna_agc(on),
            Stage::Mixer => self.set_mixer_agc(on),
            Stage::Vga => Ok(()),
        }
        .map_err(dev)
    }
}

impl Source for HydraLibSource {
    fn sample_rate(&self) -> f64 {
        self.rate
    }

    fn center_frequency(&self) -> Hz {
        self.center
    }

    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        self.dev
            .set_freq(airspy::freq_word(f, self.cfg.ppm))
            .map_err(dev)?;
        self.center = if self.cfg.ppm == 0.0 {
            airspy::freq_word(f, 0.0) as f64
        } else {
            f
        };
        Ok(self.center)
    }

    fn gain_control(&self) -> Option<rusty_air_sdr_core::GainControl> {
        Some(self.cfg.gain.control())
    }

    /// As the own driver: a step 0..21 of the linearity table, None = AGC.
    fn set_gain(&mut self, db: Option<f32>) -> Result<()> {
        let g = match db {
            None => AirspyGain::Auto,
            Some(d) => AirspyGain::Step {
                step: if d.is_finite() { d.round() as i32 } else { 0 },
                sensitivity: false,
            },
        };
        self.cfg.gain.change(g, &mut self.dev)
    }

    fn gain_stages(&self) -> Vec<GainStage> {
        self.cfg.gain.stages(self.cfg.board)
    }

    fn set_gain_stage(&mut self, key: &str, value: f32) -> Result<()> {
        let b = self.cfg.board;
        self.cfg.gain.set_stage(&mut self.dev, b, key, value)
    }

    fn controls(&self) -> SourceControls {
        SourceControls {
            bias_tee: self.dev.has_bias() && airspy::has_bias_tee(&self.cfg),
            ..Default::default()
        }
    }

    /// Antenna power. Only the user's own switch calls this.
    fn set_bias_tee(&mut self, on: bool) -> Result<()> {
        if on && !airspy::has_bias_tee(&self.cfg) {
            return Err(Error::Unsupported(airspy::NO_BIAS_HERE.into()));
        }
        self.dev.set_bias(on).map_err(dev)
    }

    fn read(&mut self, out: &mut [Complex32]) -> Result<usize> {
        let n = self.feed.read(out)?;
        if n == 0 && !self.dev.is_streaming() {
            let lib = lib_of(self.cfg.board).name();
            self.feed.fail(format!(
                "{lib} stopped the stream (the radio unplugged, or a USB error)"
            ));
        }
        Ok(n)
    }

    fn is_realtime(&self) -> bool {
        true
    }

    fn describe(&self) -> String {
        let g = self.cfg.gain.text();
        let port = match self.cfg.board {
            Board::HydraSdr => format!(", {}", hydra::PORTS[usize::from(self.cfg.port.min(2))]),
            Board::Airspy => String::new(),
        };
        self.feed
            .describe(&format!("{} Msps, {g}{port}", self.rate / 1e6))
    }

    fn notes(&self) -> Vec<String> {
        self.feed.loss_note()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serials_and_ports() {
        assert_eq!(
            parse_serial("HYDRASDR SN:0123456789ABCDEF").unwrap(),
            0x0123_4567_89ab_cdef
        );
        assert_eq!(parse_serial("0x1f").unwrap(), 0x1f);
        assert_eq!(
            parse_serial("AIRSPY SN:A0A863C829487B63").unwrap(),
            0xa0a8_63c8_2948_7b63
        );
        assert!(parse_serial("zz").is_err());
        assert_eq!(hydra::parse_port("cable2").unwrap(), 2);
        assert_eq!(hydra::parse_port("1").unwrap(), 1);
        assert!(hydra::parse_port("3").is_err());
    }

    #[test]
    fn missing_library_is_an_error_not_a_crash() {
        // no libhydrasdr in CI: opening says so; on a machine with it and no
        // radio, the library's own error
        assert!(open(&Args::parse("serial=1"), 2.4e6).is_err());
        assert!(crate::open("hydrasdr", "serial=1,use=vendor", 2.4e6).is_err());
        assert_eq!(crate::choice::driver_choices("hydrasdr").len(), 2);
        if rusty_air_sdr_hydrasdr::load_problem_of(Lib::Airspy).is_some() {
            assert!(open_airspy(&Args::parse("serial=1"), 2.5e6).is_err());
            assert!(crate::open("airspy", "serial=1,use=vendor", 2.5e6).is_err());
        }
        assert_eq!(crate::choice::driver_choices("airspy").len(), 2);
    }
}
