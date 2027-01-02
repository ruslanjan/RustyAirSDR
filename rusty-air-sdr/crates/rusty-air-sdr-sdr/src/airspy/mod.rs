// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Airspy R2 / Mini over USB without libairspy (replaces
//! `core/src/source/source_airspy.cpp`, which loaded libairspy), and the
//! HydraSDR RFOne, which speaks the same protocol (see `hydra.rs`).
//!
//! The vendor requests and the gain tables are those of the open-source
//! Airspy firmware and host library (`airspy_commands.h`, `airspy.c`,
//! BSD-3-Clause, Benjamin Vernoux and Youssef Touil); no code is copied.
//! The order of the requests is libairspy's (libhydrasdr's for the HydraSDR).
//! They go through [`crate::guard`], which lets nothing else to the radio.
//! The radio sends real 12-bit samples in 16-bit words at twice the IQ rate,
//! with the signal at a quarter of that rate; [`RealToIq`] makes IQ of them.
//!
//! Arguments: `serial=`, `index=`, `gain=` (0..21, a step of the linearity
//! table), `gainmode=sensitivity`, `lna=`, `mixer=`, `vga=` (0..15, a stage
//! by hand; one that is not given comes from `gain=`, else the radio's AGC
//! keeps the LNA and the mixer), `bias=on`, `ppm=`; on a HydraSDR also `port=ant|cable1|cable2`.

use crate::args::Args;
use crate::feed::{self, Feed, Reader, lock};
use crate::guard::{Guarded, Port};
use crate::realiq::RealToIq;
use crate::usb::{Found, UsbDev};
use rusty_air_sdr_core::{Complex32, Error, GainStage, Hz, Result, Source, SourceControls};
use stages::AUTO_VGA;
pub use stages::{AirspyGain, stages_for};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const IDS: [(u16, u16); 1] = [(0x1d50, 0x60a1)];

pub mod req {
    pub const RECEIVER_MODE: u8 = 1;
    pub const VERSION_STRING_READ: u8 = 10;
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

/// The transfers of libairspy.
const TRANSFERS: usize = 16;
const TRANSFER_BYTES: usize = 262_144;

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
pub mod stages;

/// Which radio speaks the protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Board {
    Airspy,
    HydraSdr,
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
        let stage = |k: &str, max: f64| -> Result<Option<u8>> {
            Ok(a.num(k)?.map(|v| v.clamp(0.0, max) as u8))
        };
        let table = a.num("gain")?.map(|g| (g.round() as i32, sensitivity));
        let by_hand = (
            stage("lna", 14.0)?,
            stage("mixer", 15.0)?,
            stage("vga", 15.0)?,
        );
        let gain = match (table, by_hand) {
            (None, (None, None, None)) => AirspyGain::Auto,
            (Some((step, sensitivity)), (None, None, None)) => {
                AirspyGain::Step { step, sensitivity }
            }
            (table, (l, m, v)) => {
                let t = table.map(|(step, s)| stages_for(step, s));
                AirspyGain::Stages {
                    lna: l.or(t.map(|t| t.0)),
                    mixer: m.or(t.map(|t| t.1)),
                    vga: v.or(t.map(|t| t.2)).unwrap_or(AUTO_VGA),
                }
            }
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

/// Antenna power of an RFOne is on its ANT input only.
pub(crate) const NO_BIAS_HERE: &str = "HydraSDR: antenna power is on the ANT input only";

/// True when the input in use can have antenna power.
pub(crate) fn has_bias_tee(cfg: &AirspyConfig) -> bool {
    cfg.board == Board::Airspy || cfg.port == 0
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

/// What a start gives.
struct Running {
    reader: Reader,
    rate: f64,
    model: &'static str,
}

/// An Airspy R2 or Mini, or a HydraSDR RFOne, receiving.
pub struct AirspySource {
    ctl: Arc<Mutex<Guarded>>,
    reader: Reader,
    cfg: AirspyConfig,
    rate: f64,
    center: Hz,
    model: &'static str,
    /// The antenna power is on, or may be (a request that failed).
    bias_on: bool,
}

impl AirspySource {
    pub fn open(args: &Args, rate: f64) -> Result<AirspySource> {
        let cfg = AirspyConfig::from_args(args, rate)?;
        let found: Vec<_> = crate::usb::find(&IDS)
            .into_iter()
            .filter(|f| !hydra::is_hydra(f))
            .collect();
        Self::open_found(&found, args, "AIRSPY SN:", cfg)
    }

    /// A HydraSDR RFOne (driver "hydrasdr").
    pub fn open_hydra(args: &Args, rate: f64) -> Result<AirspySource> {
        let mut cfg = AirspyConfig::from_args(args, rate)?;
        cfg.board = Board::HydraSdr;
        Self::open_found(&hydra::find(), args, "HYDRASDR SN:", cfg)
    }

    fn open_found(found: &[Found], a: &Args, prefix: &str, cfg: AirspyConfig) -> Result<Self> {
        let label = cfg.board.label();
        let index = a.num_or("index", 0.0)? as usize;
        let f = crate::usb::pick(found, a.get("serial"), index, label)?;
        let sn = f.serial.trim_start_matches(prefix);
        let name = format!("{label} {}", rusty_air_sdr_core::serial_tail(sn));
        let dev = UsbDev::open(f, 0, &name)?;
        Self::start(Box::new(dev), name, cfg)
    }

    /// Sets the radio up and starts the stream.
    pub fn start(port: Box<dyn Port>, name: String, mut cfg: AirspyConfig) -> Result<AirspySource> {
        let board = cfg.board;
        let mut c = Guarded::new(port, board.rules());
        if cfg.bias && !has_bias_tee(&cfg) {
            log::warn!("{NO_BIAS_HERE}; left off");
            cfg.bias = false;
        }
        match Self::set_up(&mut c, name, &cfg) {
            Ok(r) => Ok(AirspySource {
                ctl: Arc::new(Mutex::new(c)),
                reader: r.reader,
                rate: r.rate,
                center: cfg.center,
                bias_on: cfg.bias,
                cfg,
                model: r.model,
            }),
            Err(e) => {
                // a failed start leaves neither the receiver nor the antenna power on
                let _ = proto::set_receiver(&mut c, false);
                let _ = proto::set_bias(&mut c, board, false);
                Err(board.relabel(e))
            }
        }
    }

    /// The start in the order of the maker's library.
    fn set_up(c: &mut Guarded, name: String, cfg: &AirspyConfig) -> Result<Running> {
        let board = cfg.board;
        let hydra = board == Board::HydraSdr;
        // the radio may still stream for a program that ended without stopping it
        let _ = proto::set_receiver(c, false);
        let version = proto::version(c);
        let model = if hydra {
            "RFOne"
        } else if version.to_ascii_uppercase().contains("MINI") {
            "Mini"
        } else {
            "R2"
        };
        // the radio lists the IQ rates (10 / 2.5 Msps on an R2, 6 / 3 Msps on a Mini)
        let caps = if hydra { hydra::capabilities(c) } else { 0 };
        let rates = match board {
            Board::Airspy => proto::samplerates(c),
            Board::HydraSdr => hydra::usable_rates(c, caps)?,
        };
        let (idx, r) = pick_rate(&rates, cfg.rate)
            .ok_or_else(|| dev_err("sample rate list", "it is empty".into()))?;
        let bandwidth = hydra::bandwidth_for(c, caps, r);
        // unpacked transfers (packing is a quarter less USB traffic but not ported)
        if let Err(e) = proto::set_unpacked(c) {
            // libairspy takes this as firmware that cannot pack
            if hydra {
                return Err(e);
            }
            log::warn!("{e}");
        }
        if !hydra {
            let _ = c.clear_rx_halt();
        }
        proto::set_samplerate_index(c, idx as u16)?;
        if hydra && let Err(e) = hydra::set_port(c, cfg.port) {
            // firmware without inputs to choose may refuse ANT, its only one
            if cfg.port != 0 {
                return Err(e);
            }
            log::warn!("{}", board.relabel(e));
        }
        proto::set_freq(c, board, freq_word(cfg.center, cfg.ppm))?;
        cfg.gain.apply(c)?;
        // also off: the radio may still have it on from another program
        if let Err(e) = proto::set_bias(c, board, cfg.bias) {
            if cfg.bias {
                return Err(e);
            }
            log::warn!("{}", board.relabel(e));
        }
        proto::set_receiver(c, false)?;
        if hydra {
            // the RFOne enables the endpoint, and sets its filter, with the receiver
            proto::set_receiver(c, true)?;
            if let Some(i) = bandwidth {
                hydra::set_bandwidth(c, i);
            }
            let _ = c.clear_rx_halt();
        } else {
            let _ = c.clear_rx_halt();
            proto::set_receiver(c, true)?;
        }
        let stream = c.rx_stream(TRANSFERS, TRANSFER_BYTES)?;
        let label = board.label();
        let name = name.replacen(label, &format!("{label} {model}"), 1);
        let reader = Reader::bytes(
            Feed::new(name, feed::DEFAULT_QUEUE),
            &format!("rusty-air-sdr-{}", board.family()),
            stream,
            real12_converter(),
            Duration::from_secs(3),
        )?;
        Ok(Running {
            reader,
            rate: f64::from(r),
            model,
        })
    }

    /// "R2", "Mini" or "RFOne".
    pub fn model(&self) -> &str {
        self.model
    }

    pub fn board(&self) -> Board {
        self.cfg.board
    }

    pub fn set_airspy_gain(&mut self, g: AirspyGain) -> Result<()> {
        let b = self.cfg.board;
        let r = self.cfg.gain.change(g, &mut *lock(&self.ctl));
        r.map_err(|e| b.relabel(e))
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
        let word = freq_word(f, self.cfg.ppm);
        proto::set_freq(&mut lock(&self.ctl), b, word).map_err(|e| b.relabel(e))?;
        if word != freq_word(self.center, self.cfg.ppm) {
            // Do not present the software backlog as samples of the new band.
            // USB transfers already in flight may still contain old samples.
            self.reader.feed.queue.clear();
        }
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
        self.cfg.gain.stages(self.cfg.board)
    }

    fn set_gain_stage(&mut self, key: &str, value: f32) -> Result<()> {
        let b = self.cfg.board;
        let mut c = lock(&self.ctl);
        let r = self.cfg.gain.set_stage(&mut *c, b, key, value);
        r.map_err(|e| b.relabel(e))
    }

    fn controls(&self) -> SourceControls {
        SourceControls {
            bias_tee: has_bias_tee(&self.cfg),
            ..Default::default()
        }
    }

    /// Antenna power. Only the user's own switch calls this.
    fn set_bias_tee(&mut self, on: bool) -> Result<()> {
        if on && !has_bias_tee(&self.cfg) {
            return Err(Error::Unsupported(NO_BIAS_HERE.into()));
        }
        // before the request: also after a failed one it goes off at the end
        self.bias_on |= on;
        let b = self.cfg.board;
        proto::set_bias(&mut lock(&self.ctl), b, on).map_err(|e| b.relabel(e))?;
        self.bias_on = on;
        Ok(())
    }

    fn read(&mut self, out: &mut [Complex32]) -> Result<usize> {
        self.reader.feed.read(out)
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
        self.reader
            .feed
            .describe(&format!("{} Msps, {g}{port}", self.rate / 1e6))
    }

    fn notes(&self) -> Vec<String> {
        self.reader.feed.loss_note()
    }
}

impl Drop for AirspySource {
    fn drop(&mut self) {
        let mut c = lock(&self.ctl);
        // first the radio, then the stream, as libairspy
        self.reader.feed.expect_end();
        let _ = proto::set_receiver(&mut c, false);
        self.reader.stop();
        if self.bias_on {
            let _ = proto::set_bias(&mut c, self.cfg.board, false);
        }
    }
}

#[cfg(test)]
mod fake;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod hydra_tests;
