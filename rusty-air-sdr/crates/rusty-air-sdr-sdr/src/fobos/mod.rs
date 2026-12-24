// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! RigExpert Fobos SDR (50 MHz - 6 GHz on the RF input, HF on the HF1 /
//! HF2 inputs), two ways, as the user picks with `use=`:
//!
//! - `use=rust` (the default): our own driver over `nusb`, for both
//!   firmwares the radio can have. The stock firmware (USB device release
//!   0x0000) leaves the chips to the host ([`stock`], a port of libfobos);
//!   the "agile" firmware (0x0101; hardware rev. 4, or rev. 2/3 after an
//!   update) takes commands ([`agile`], a port of libfobos-sdr-agile).
//! - `use=vendor`: RigExpert's own library (libfobos or libfobos_sdr),
//!   loaded at run time when the user has installed it
//!   ([`vendor`], crate `rusty-air-sdr-fobos`).
//!
//! Both feed the same code after the sample conversion: below 50 MHz the
//! HF input (HF1 arrives as I, HF2 as Q) is a real signal at the
//! converter's rate, shifted to zero, filtered and decimated here.
//!
//! Arguments: `serial=`, `index=`, `use=rust|vendor`, `hf=hf1|hf2|off`
//! (the input below 50 MHz), `hfadc=` (cap of the converter rate on HF,
//! Msps), `gain=` (0..95 dB), `lna=0|16|33`, `vga=` (0..62 dB),
//! `clock=external` (10 MHz reference), `ppm=`, `firmware=stock|agile`
//! (when the radio reports an unknown release).
//!
//! The radio is receive only. It has no switchable RF amplifier: its LNA
//! is a gain stage of the MAX2830 that the gain slider moves.

pub mod agile;
pub mod convert;
mod source;
pub mod stock;
pub mod vendor;

pub use source::{FobosSource, Post, Radio};

use crate::args::Args;
use crate::choice;
use crate::usb;
use rusty_air_sdr_core::{Error, Result};

pub const IDS: [(u16, u16); 1] = [(0x16d0, 0x132e)];
/// USB device release of the stock and of the agile firmware.
pub const RELEASE_STOCK: u16 = 0x0000;
pub const RELEASE_AGILE: u16 = 0x0101;

/// Below this the HF inputs are used (the band plan counts whole MHz).
pub const HF_BELOW_HZ: f64 = 49.5e6;
pub const HF_MIN_HZ: f64 = 0.1e6;
pub const RF_MAX_HZ: f64 = 6e9;
/// LNA 33 dB + VGA 62 dB.
pub const GAIN_MAX_DB: f32 = 95.0;
/// The LNA steps of the MAX2830 (0 and 1 are both the lowest).
pub const LNA_DB: [f32; 4] = [0.0, 0.0, 16.0, 33.0];
/// The libraries' samples reach 0.25 at full scale.
pub const SCALE: f32 = 4.0;

/// The input below 50 MHz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hf {
    Off,
    Hf1,
    Hf2,
}

/// The settings from the arguments.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub rate: f64,
    pub center: f64,
    pub hf: Hf,
    pub hf_adc_cap: Option<f64>,
    /// None: automatic gain.
    pub gain: Option<f32>,
    pub lna: Option<u8>,
    pub vga: Option<u8>,
    pub external_clock: bool,
    pub ppm: f64,
    pub firmware: Option<bool>,
}

impl Config {
    pub fn from_args(a: &Args, rate: f64) -> Result<Config> {
        let hf = match a.str_or("hf", "hf1").to_ascii_lowercase().as_str() {
            "hf1" | "1" => Hf::Hf1,
            "hf2" | "2" => Hf::Hf2,
            "off" | "0" | "no" => Hf::Off,
            v => {
                return Err(Error::Format(format!(
                    "argument hf={v}: use hf1, hf2 or off"
                )));
            }
        };
        let firmware = match a.get("firmware").map(str::to_ascii_lowercase).as_deref() {
            None => None,
            Some("stock" | "original") => Some(false),
            Some("agile") => Some(true),
            Some(v) => {
                return Err(Error::Format(format!(
                    "argument firmware={v}: use stock or agile"
                )));
            }
        };
        Ok(Config {
            rate: a.num_or("rate", rate)?,
            center: a.num_or("freq", 100e6)?,
            hf,
            hf_adc_cap: a.num("hfadc")?.filter(|v| *v > 0.0).map(|v| v * 1e6),
            gain: a
                .num("gain")?
                .map(|g| g.clamp(0.0, f64::from(GAIN_MAX_DB)) as f32),
            lna: a.num("lna")?.map(|v| lna_step(v as f32)),
            vga: a
                .num("vga")?
                .map(|v| (v.clamp(0.0, 62.0) / 2.0).round() as u8),
            external_clock: a
                .str_or("clock", "internal")
                .eq_ignore_ascii_case("external"),
            ppm: a.num_or("ppm", 0.0)?,
            firmware,
        })
    }
}

/// The LNA step nearest `db` (0, 16 or 33 dB).
pub fn lna_step(db: f32) -> u8 {
    if db >= 24.5 {
        3
    } else if db >= 8.0 {
        2
    } else {
        0
    }
}

/// A total gain (0..95 dB) to the LNA step and the VGA (2 dB steps): the
/// LNA as high as the gain allows (the least noise), the rest on the VGA.
pub fn split_gain(db: f32) -> (u8, u8) {
    let g = if db.is_finite() {
        db.clamp(0.0, GAIN_MAX_DB)
    } else {
        0.0
    };
    let lna = if g >= LNA_DB[3] {
        3
    } else if g >= LNA_DB[2] {
        2
    } else {
        0
    };
    let vga = ((g - LNA_DB[lna as usize]) / 2.0).round().clamp(0.0, 31.0) as u8;
    (lna, vga)
}

/// The converter rates and the decimation, fixed when the radio opens (the
/// engine reads the rate once).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plan {
    /// The output rate = the converter rate on the RF input.
    pub out_hz: f64,
    /// HF: the converter rate and the decimation to `out_hz`; None when no
    /// listed rate is a multiple of it.
    pub hf: Option<(f64, usize)>,
}

/// `rates` ascending. RF: the smallest rate that is fast enough. HF: the
/// fastest listed multiple of it (at most `cap`): the widest HF range.
pub fn plan(rates: &[f64], want: f64, cap: Option<f64>) -> Plan {
    let out_hz = rates
        .iter()
        .copied()
        .find(|r| *r >= want * 0.999)
        .or_else(|| rates.last().copied())
        .unwrap_or(8e6);
    let hf = rates
        .iter()
        .rev()
        .copied()
        .filter(|r| cap.is_none_or(|c| *r <= c * 1.001))
        .filter_map(|r| {
            let d = (r / out_hz).round();
            (d >= 2.0 && (r - d * out_hz).abs() < 1.0).then_some((r, d as usize))
        })
        .next();
    Plan { out_hz, hf }
}

fn short(serial: &str) -> &str {
    rusty_air_sdr_core::serial_tail(serial)
}

/// The Fobos SDRs on USB, for the Radio list.
pub fn list() -> Vec<crate::DeviceInfo> {
    usb::find(&IDS)
        .iter()
        .map(|f| {
            let tail = short(&f.serial);
            crate::DeviceInfo {
                driver: "fobos".into(),
                args: if f.serial.is_empty() {
                    String::new()
                } else {
                    format!("serial={}", f.serial)
                },
                name: if tail.is_empty() {
                    "Fobos SDR".into()
                } else {
                    format!("Fobos SDR {tail}")
                },
            }
        })
        .collect()
}

/// For the Driver list: whether RigExpert's library loads here.
pub fn vendor_status() -> std::result::Result<(), String> {
    vendor::status()
}

/// Opens the radio with the driver the arguments pick.
pub fn open(a: &Args, rate: f64) -> Result<FobosSource> {
    let cfg = Config::from_args(a, rate)?;
    let index = a.num_or("index", 0.0)?.max(0.0) as usize;
    match choice::chosen(a)? {
        choice::VENDOR => vendor::open(a.get("serial"), index, cfg),
        _ => open_usb(a.get("serial"), index, cfg),
    }
}

fn open_usb(serial: Option<&str>, index: usize, cfg: Config) -> Result<FobosSource> {
    let found = usb::find(&IDS);
    let f = usb::pick(&found, serial, index, "Fobos SDR")?;
    let tail = short(&f.serial);
    let name = if tail.is_empty() {
        "Fobos SDR".to_owned()
    } else {
        format!("Fobos SDR {tail}")
    };
    let dev = usb::UsbDev::open(f, 0, &name)?;
    let release = dev.device.device_descriptor().device_version();
    let agile = match (cfg.firmware, release) {
        (Some(a), _) => a,
        (None, RELEASE_STOCK) => false,
        (None, RELEASE_AGILE) => true,
        (None, r) => {
            return Err(Error::Unsupported(format!(
                "{name}: unknown firmware (USB release {r:#06x}); add firmware=stock or firmware=agile to the options if you know it"
            )));
        }
    };
    let radio: Box<dyn Radio> = if agile {
        Box::new(agile::AgileRadio::open(Box::new(dev.clone()))?)
    } else {
        Box::new(stock::StockRadio::open(Box::new(dev.clone()))?)
    };
    let size = if agile {
        usize::from(agile::PACKS_PER_TRANSFER) * convert::AGILE_PACK
    } else {
        source::STOCK_TRANSFER
    };
    let streamer = source::UsbStreamer::new(move || dev.bulk_in(0x81, 16, size), size, agile);
    FobosSource::start(radio, Box::new(streamer), name, cfg)
}

#[cfg(test)]
mod tests;
