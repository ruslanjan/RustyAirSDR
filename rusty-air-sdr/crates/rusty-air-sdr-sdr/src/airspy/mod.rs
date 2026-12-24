// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Airspy R2 / Mini over USB without libairspy (replaces
//! `core/src/source/source_airspy.cpp`, which loaded libairspy), and the
//! HydraSDR RFOne, which speaks the same protocol (see `hydra.rs`).
//!
//! The vendor requests and the gain tables are those of the open-source
//! Airspy firmware and host library (`airspy_commands.h`, `airspy.c`,
//! BSD-3-Clause, Benjamin Vernoux and Youssef Touil); no code is copied.
//! The radio sends real 12-bit samples in 16-bit words at twice the IQ rate,
//! with the signal at a quarter of that rate; [`RealToIq`] makes IQ of them.
//!
//! Arguments: `serial=`, `index=`, `gain=` (0..21, a step of the linearity
//! table), `gainmode=sensitivity`, `lna=`, `mixer=`, `vga=` (0..15, a stage
//! by hand), `bias=on`, `ppm=`; on a HydraSDR also `port=ant|cable1|cable2`.

use crate::args::Args;
use crate::feed::{self, Feed, Reader, lock};
use crate::realiq::RealToIq;
use crate::usb::{Control, UsbDev};
use rusty_air_sdr_core::{Complex32, Error, GainStage, Hz, Result, Source};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const IDS: [(u16, u16); 1] = [(0x1d50, 0x60a1)];

pub mod req {
    pub const RECEIVER_MODE: u8 = 1;
    pub const BOARD_ID_READ: u8 = 9;
    pub const VERSION_STRING_READ: u8 = 10;
    pub const BOARD_PARTID_SERIALNO_READ: u8 = 11;
    pub const SET_SAMPLERATE: u8 = 12;
    pub const SET_FREQ: u8 = 13;
    pub const SET_LNA_GAIN: u8 = 14;
    pub const SET_MIXER_GAIN: u8 = 15;
    pub const SET_VGA_GAIN: u8 = 16;
    pub const SET_LNA_AGC: u8 = 17;
    pub const SET_MIXER_AGC: u8 = 18;
    pub const GPIO_WRITE: u8 = 21;
    pub const GET_SAMPLERATES: u8 = 25;
    pub const SET_PACKING: u8 = 26;
}

/// GPIO port 1 pin 13 switches the antenna power.
pub const BIAS_GPIO: u16 = (1 << 5) | 13;

pub const RX_ENDPOINT: u8 = 0x81;

const GAIN_STEPS: usize = 22;
/// libairspy's linearity table (index = 21 - gain step).
const LIN_VGA: [u8; GAIN_STEPS] = [
    13, 12, 11, 11, 11, 11, 11, 10, 10, 10, 10, 10, 10, 10, 10, 10, 9, 8, 7, 6, 5, 4,
];
const LIN_MIXER: [u8; GAIN_STEPS] = [
    12, 12, 11, 9, 8, 7, 6, 6, 5, 0, 0, 1, 0, 0, 2, 2, 1, 1, 1, 1, 0, 0,
];
const LIN_LNA: [u8; GAIN_STEPS] = [
    14, 14, 14, 13, 12, 10, 9, 9, 8, 9, 8, 6, 5, 3, 1, 0, 0, 0, 0, 0, 0, 0,
];
/// libairspy's sensitivity table.
const SENS_VGA: [u8; GAIN_STEPS] = [
    13, 12, 11, 10, 9, 8, 7, 6, 5, 5, 5, 5, 5, 4, 4, 4, 4, 4, 4, 4, 4, 4,
];
const SENS_MIXER: [u8; GAIN_STEPS] = [
    12, 12, 12, 12, 11, 10, 10, 9, 9, 8, 7, 4, 4, 4, 3, 2, 2, 1, 0, 0, 0, 0,
];
const SENS_LNA: [u8; GAIN_STEPS] = [
    14, 14, 14, 14, 14, 14, 14, 14, 14, 13, 12, 12, 9, 9, 8, 7, 6, 5, 3, 2, 1, 0,
];

/// The three stages for a gain step 0..21 (21 = most gain): (lna, mixer, vga).
pub fn stages_for(step: i32, sensitivity: bool) -> (u8, u8, u8) {
    let i = GAIN_STEPS - 1 - step.clamp(0, 21) as usize;
    if sensitivity {
        (SENS_LNA[i], SENS_MIXER[i], SENS_VGA[i])
    } else {
        (LIN_LNA[i], LIN_MIXER[i], LIN_VGA[i])
    }
}

/// The smallest listed rate that is fast enough, else the fastest; with its
/// index in the list as the radio gave it.
pub fn pick_rate(rates: &[u32], want: f64) -> Option<(usize, u32)> {
    let mut sorted: Vec<(usize, u32)> = rates
        .iter()
        .copied()
        .enumerate()
        .filter(|r| r.1 > 0)
        .collect();
    sorted.sort_by_key(|r| r.1);
    sorted
        .iter()
        .copied()
        .find(|r| f64::from(r.1) >= want * 0.999)
        .or_else(|| sorted.last().copied())
}

fn dev_err(what: &str, e: String) -> Error {
    Error::Device(format!("Airspy: {what}: {e}"))
}

pub mod hydra;
pub mod proto;

/// Which radio speaks the protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Board {
    Airspy,
    HydraSdr,
}

/// Gain of the Airspy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AirspyGain {
    /// The radio's AGC (LNA and mixer), VGA 5.
    Auto,
    /// A step 0..21 of a table.
    Step { step: i32, sensitivity: bool },
    /// The stages by hand.
    Stages { lna: u8, mixer: u8, vga: u8 },
}

pub(crate) fn apply_gain(c: &mut dyn Control, g: AirspyGain) -> Result<()> {
    match g {
        AirspyGain::Auto => proto::set_agc(c, 5),
        AirspyGain::Step { step, sensitivity } => {
            let (l, m, v) = stages_for(step, sensitivity);
            proto::set_stages(c, l, m, v)
        }
        AirspyGain::Stages { lna, mixer, vga } => proto::set_stages(c, lna, mixer, vga),
    }
}

/// Settings read from the arguments.
#[derive(Debug, Clone, PartialEq)]
pub struct AirspyConfig {
    pub rate: f64,
    pub center: Hz,
    pub gain: AirspyGain,
    pub bias: bool,
    pub ppm: f64,
    pub board: Board,
    /// The RF input of a HydraSDR (0 = ANT, 1 = CABLE1, 2 = CABLE2).
    pub port: u8,
}

impl AirspyConfig {
    pub fn from_args(a: &Args, rate: f64) -> Result<AirspyConfig> {
        let sensitivity = a
            .str_or("gainmode", "linearity")
            .eq_ignore_ascii_case("sensitivity");
        let stage =
            |k: &str| -> Result<Option<u8>> { Ok(a.num(k)?.map(|v| v.clamp(0.0, 15.0) as u8)) };
        let gain = match (
            a.num("gain")?,
            stage("lna")?,
            stage("mixer")?,
            stage("vga")?,
        ) {
            (_, l @ Some(_), m, v) | (_, l, m @ Some(_), v) | (_, l, m, v @ Some(_)) => {
                AirspyGain::Stages {
                    lna: l.unwrap_or(8),
                    mixer: m.unwrap_or(8),
                    vga: v.unwrap_or(8),
                }
            }
            (Some(g), None, None, None) => AirspyGain::Step {
                step: g.round() as i32,
                sensitivity,
            },
            (None, None, None, None) => AirspyGain::Auto,
        };
        Ok(AirspyConfig {
            rate: a.num_or("rate", rate)?,
            center: a.num_or("freq", 100e6)?,
            gain,
            bias: a.flag_or("bias", false)?,
            ppm: a.num_or("ppm", 0.0)?,
            board: Board::Airspy,
            port: a.get("port").map_or(Ok(0), hydra::parse_port)?,
        })
    }
}

pub(crate) fn freq_word(hz: f64, ppm: f64) -> u64 {
    let f = crate::hackrf::ppm_corrected(hz, ppm);
    if f.is_finite() {
        f.round().clamp(0.0, 10e9) as u64
    } else {
        0
    }
}

/// 12-bit real samples in little-endian 16-bit words to IQ at half the rate.
pub fn real12_converter() -> feed::Converter {
    let mut conv = RealToIq::new();
    let mut carry: Option<u8> = None;
    let mut real = Vec::new();
    Box::new(move |b: &[u8], out: &mut Vec<Complex32>| {
        real.clear();
        let mut b = b;
        if let Some(c) = carry.take() {
            match b.split_first() {
                Some((&h, rest)) => {
                    real.push((f32::from(u16::from_le_bytes([c, h]) & 0x0fff) - 2048.0) / 2048.0);
                    b = rest;
                }
                None => {
                    carry = Some(c);
                    return;
                }
            }
        }
        let even = b.len() & !1;
        real.extend(
            b[..even]
                .chunks_exact(2)
                .map(|p| (f32::from(u16::from_le_bytes([p[0], p[1]]) & 0x0fff) - 2048.0) / 2048.0),
        );
        if even < b.len() {
            carry = Some(b[even]);
        }
        conv.process(&real, out);
    })
}

type SharedCtl = Arc<Mutex<Box<dyn Control>>>;

/// An Airspy R2 or Mini, or a HydraSDR RFOne, receiving.
pub struct AirspySource {
    ctl: SharedCtl,
    reader: Reader,
    cfg: AirspyConfig,
    rate: f64,
    center: Hz,
    model: String,
    bias_on: bool,
}

impl AirspySource {
    pub fn open(args: &Args, rate: f64) -> Result<AirspySource> {
        let cfg = AirspyConfig::from_args(args, rate)?;
        let found: Vec<_> = crate::usb::find(&IDS)
            .into_iter()
            .filter(|f| !hydra::is_hydra(f))
            .collect();
        let f = crate::usb::pick(
            &found,
            args.get("serial"),
            args.num_or("index", 0.0)? as usize,
            "Airspy",
        )?;
        let sn = f.serial.trim_start_matches("AIRSPY SN:");
        let name = format!("Airspy {}", rusty_air_sdr_core::serial_tail(sn));
        let dev = UsbDev::open(f, 0, &name)?;
        let stream = dev.bulk_in(RX_ENDPOINT, 8, 262_144)?;
        Self::start(Box::new(dev), stream, name, cfg)
    }

    /// A HydraSDR RFOne (driver "hydrasdr").
    pub fn open_hydra(args: &Args, rate: f64) -> Result<AirspySource> {
        let mut cfg = AirspyConfig::from_args(args, rate)?;
        cfg.board = Board::HydraSdr;
        let found = hydra::find();
        let f = crate::usb::pick(
            &found,
            args.get("serial"),
            args.num_or("index", 0.0)? as usize,
            "HydraSDR",
        )?;
        let sn = f.serial.trim_start_matches("HYDRASDR SN:");
        let name = format!("HydraSDR {}", rusty_air_sdr_core::serial_tail(sn));
        let dev = UsbDev::open(f, 0, &name)?;
        let stream = dev.bulk_in(RX_ENDPOINT, 8, 262_144)?;
        Self::start(Box::new(dev), stream, name, cfg)
    }

    pub fn start(
        mut ctl: Box<dyn Control>,
        stream: Box<dyn feed::ByteStream>,
        name: String,
        mut cfg: AirspyConfig,
    ) -> Result<AirspySource> {
        let board = cfg.board;
        let c = ctl.as_mut();
        let version = proto::version(c);
        let model = if board == Board::HydraSdr {
            "RFOne"
        } else if version.to_ascii_uppercase().contains("MINI") {
            "Mini"
        } else {
            "R2"
        };
        let caps = if board == Board::HydraSdr {
            hydra::capabilities(c)
        } else {
            0
        };
        let rates = match board {
            Board::Airspy => proto::samplerates(c),
            Board::HydraSdr => hydra::usable_rates(c, caps),
        }
        .map_err(|e| board.relabel(e))?;
        // the radio lists the IQ rates (10 / 2.5 Msps on an R2, 6 / 3 Msps on a Mini)
        let (idx, r) = pick_rate(&rates, cfg.rate).ok_or_else(|| {
            Error::Device(format!(
                "{}: the radio lists no sample rates",
                board.label()
            ))
        })?;
        if board == Board::HydraSdr && cfg.bias && cfg.port != 0 {
            // the bias tee is on ANT only
            log::warn!("HydraSDR: antenna power is on the ANT input only; left off");
            cfg.bias = false;
        }
        Self::setup(c, &cfg, idx as u16).map_err(|e| board.relabel(e))?;
        if let Err(e) = proto::set_receiver(c, true) {
            if cfg.bias {
                let _ = proto::set_bias(c, board, false);
            }
            return Err(board.relabel(e));
        }
        if board == Board::HydraSdr {
            hydra::auto_bandwidth(c, caps, r);
        }
        let label = board.label();
        let name = name.replacen(label, &format!("{label} {model}"), 1);
        let feed = Feed::new(name, feed::DEFAULT_QUEUE);
        let reader = Reader::bytes(
            feed,
            if board == Board::HydraSdr {
                "rusty-air-sdr-hydrasdr"
            } else {
                "rusty-air-sdr-airspy"
            },
            stream,
            real12_converter(),
            Duration::from_secs(3),
        )?;
        Ok(AirspySource {
            ctl: Arc::new(Mutex::new(ctl)),
            reader,
            rate: f64::from(r),
            center: cfg.center,
            bias_on: cfg.bias,
            cfg,
            model: model.to_owned(),
        })
    }

    /// The settings before the receiver starts.
    fn setup(c: &mut dyn Control, cfg: &AirspyConfig, rate_index: u16) -> Result<()> {
        let _ = proto::set_receiver(c, false);
        proto::set_samplerate_index(c, rate_index)?;
        // unpacked transfers (packing is a quarter less USB traffic but not ported)
        let _ = proto::set_packing(c, false);
        if cfg.board == Board::HydraSdr {
            // firmware without inputs to choose may refuse ANT, its only one
            if let Err(e) = hydra::set_port(c, cfg.port)
                && cfg.port != 0
            {
                return Err(e);
            }
        }
        proto::set_freq(c, cfg.board, freq_word(cfg.center, cfg.ppm))?;
        apply_gain(c, cfg.gain)?;
        if cfg.bias {
            proto::set_bias(c, cfg.board, true)?;
        }
        Ok(())
    }

    /// "R2", "Mini" or "RFOne".
    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn board(&self) -> Board {
        self.cfg.board
    }

    pub fn set_bias_tee(&mut self, on: bool) -> Result<()> {
        let b = self.cfg.board;
        proto::set_bias(lock(&self.ctl).as_mut(), b, on).map_err(|e| b.relabel(e))?;
        self.bias_on = on;
        Ok(())
    }

    pub fn set_airspy_gain(&mut self, g: AirspyGain) -> Result<()> {
        let b = self.cfg.board;
        apply_gain(lock(&self.ctl).as_mut(), g).map_err(|e| b.relabel(e))?;
        self.cfg.gain = g;
        Ok(())
    }

    pub fn dropped_samples(&self) -> u64 {
        self.reader.feed.queue.dropped()
    }
}

impl Source for AirspySource {
    fn sample_rate(&self) -> f64 {
        self.rate
    }

    fn center_frequency(&self) -> Hz {
        self.center
    }

    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        let b = self.cfg.board;
        proto::set_freq(lock(&self.ctl).as_mut(), b, freq_word(f, self.cfg.ppm))
            .map_err(|e| b.relabel(e))?;
        self.center = if self.cfg.ppm == 0.0 {
            freq_word(f, 0.0) as f64
        } else {
            f
        };
        Ok(self.center)
    }

    /// `db` is a step 0..21 of the linearity table; None = the radio's AGC.
    fn set_gain(&mut self, db: Option<f32>) -> Result<()> {
        let g = match db {
            None => AirspyGain::Auto,
            Some(d) => AirspyGain::Step {
                step: if d.is_finite() { d.round() as i32 } else { 0 },
                sensitivity: false,
            },
        };
        self.set_airspy_gain(g)
    }

    fn gain_stages(&self) -> Vec<GainStage> {
        self.stages()
    }

    fn set_gain_stage(&mut self, key: &str, value: f32) -> Result<()> {
        self.set_stage(key, value)
    }

    fn read(&mut self, out: &mut [Complex32]) -> Result<usize> {
        self.reader.feed.read(out)
    }

    fn is_realtime(&self) -> bool {
        true
    }

    fn describe(&self) -> String {
        let g = match self.cfg.gain {
            AirspyGain::Auto => "AGC".to_owned(),
            AirspyGain::Step { step, sensitivity } => {
                format!(
                    "gain {step} ({})",
                    if sensitivity {
                        "sensitivity"
                    } else {
                        "linearity"
                    }
                )
            }
            AirspyGain::Stages { lna, mixer, vga } => format!("LNA {lna} mixer {mixer} VGA {vga}"),
        };
        let port = match self.cfg.board {
            Board::HydraSdr => format!(", {}", hydra::PORTS[usize::from(self.cfg.port.min(2))]),
            Board::Airspy => String::new(),
        };
        self.reader
            .feed
            .describe(&format!("{} Msps, {g}{port}", self.rate / 1e6))
    }
}

impl Drop for AirspySource {
    fn drop(&mut self) {
        self.reader.stop();
        let mut c = lock(&self.ctl);
        let _ = proto::set_receiver(c.as_mut(), false);
        if self.bias_on {
            let _ = proto::set_bias(c.as_mut(), self.cfg.board, false);
        }
    }
}

mod stages;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod hydra_tests;
