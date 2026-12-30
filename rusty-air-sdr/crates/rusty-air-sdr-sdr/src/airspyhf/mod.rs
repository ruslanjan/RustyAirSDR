// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Airspy HF+ and HF+ Discovery over USB without libairspyhf (replaces
//! `core/src/source/source_airspyhf.cpp`, which loaded libairspyhf).
//!
//! The vendor requests are those of the open-source host library
//! (`airspyhf_commands.h`, `airspyhf.c`, BSD-3-Clause, Youssef Touil and
//! Ian Gilmour), and go through [`crate::guard`], which lets nothing else to
//! the radio; only the IQ balancer is a port of its code (`iqbalancer.rs`,
//! with its licence). The samples are on alternate setting 1 of interface 0.
//! The radio tunes in whole kHz; at a zero-IF rate the LO goes 5 kHz above the
//! centre, to keep what is left of the DC spike off it, and the IQ balancer
//! removes the DC and the mirror image before the mixer; at a low-IF rate the
//! radio does the shift itself. The driver moves the rest (the kHz rounding,
//! the 5 kHz, the calibration, the error the radio reports for its LO) in
//! software with a mixer on the reader thread (`convert.rs`). Samples are
//! signed 16-bit, Q before I.
//!
//! Arguments: `serial=`, `index=`, `gain=` (0..48 dB: 48 less the attenuation,
//! which goes to the nearest step that the radio has, usually 6 dB each),
//! `preamp=on` (the +6 dB preamp: only ever switched by the user),
//! `agc=off|low|high` (without `agc=` and `gain=`: low), `bias=on`, `ppm=`.

use crate::args::Args;
use crate::feed::{self, Feed, Reader, lock};
use crate::guard::{self, Guarded, Port};
use crate::usb::UsbDev;
use convert::Mix;
use rusty_air_sdr_core::{Complex32, Error, Hz, Result, Source};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const IDS: [(u16, u16); 1] = [(0x03eb, 0x800c)];

pub mod req {
    pub const RECEIVER_MODE: u8 = 1;
    pub const SET_FREQ: u8 = 2;
    pub const GET_SAMPLERATES: u8 = 3;
    pub const SET_SAMPLERATE: u8 = 4;
    pub const CONFIG_READ: u8 = 5;
    pub const SET_AGC: u8 = 10;
    pub const SET_AGC_THRESHOLD: u8 = 11;
    pub const SET_ATT: u8 = 12;
    pub const SET_LNA: u8 = 13;
    pub const GET_SAMPLERATE_ARCHITECTURES: u8 = 14;
    pub const GET_FILTER_GAIN: u8 = 15;
    pub const GET_FREQ_DELTA: u8 = 16;
    pub const SET_VCTCXO_CALIBRATION: u8 = 17;
    pub const SET_FRONTEND_OPTIONS: u8 = 18;
    pub const GET_ATT_STEPS: u8 = 19;
    pub const GET_BIAS_TEE_COUNT: u8 = 20;
    pub const SET_BIAS_TEE: u8 = 22;
}

/// The flash configuration holds a calibration when it starts with this word.
pub const CALIBRATION_MAGIC: u32 = 0xa5ca_71b0;
/// The alternate setting of interface 0 that has the sample endpoint.
pub const ALT_RX: u8 = 1;
const TRANSFERS: usize = 16;
/// The rate (zero IF) of a radio that does not list its rates.
pub const DEFAULT_RATE: u32 = 768_000;
/// At a zero-IF rate the LO goes this far above the centre.
pub const IF_SHIFT_HZ: f64 = 5000.0;
/// The lowest LO at a zero-IF and at a low-IF rate.
pub const MIN_ZERO_IF_KHZ: u32 = 180;
pub const MIN_LOW_IF_KHZ: u32 = 84;
pub const GAIN_MAX_DB: f32 = 48.0;
/// The attenuation of each step (dB) of a radio that does not list them.
pub const DEFAULT_ATT_STEPS: [f32; 9] = [0.0, 6.0, 12.0, 18.0, 24.0, 30.0, 36.0, 42.0, 48.0];

/// The attenuator step (its index in `steps`) nearest to a gain of `db`
/// (0..48), and the gain it gives. Halfway: the one that attenuates more.
pub fn att_for(steps: &[f32], db: f32) -> (u16, f32) {
    let g = if db.is_finite() {
        db.clamp(0.0, GAIN_MAX_DB)
    } else {
        0.0
    };
    let off = |a: f32| (GAIN_MAX_DB - g - a).abs();
    let nearest = steps
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| off(**a).total_cmp(&off(**b)).then(b.total_cmp(a)));
    nearest.map_or((0, GAIN_MAX_DB), |(i, a)| (i as u16, GAIN_MAX_DB - a))
}

/// The LO in kHz for `center`, and where the centre is then in the stream
/// (Hz), which the mixer must remove.
pub fn tuning(center: f64, ppb: i32, low_if: bool) -> (u32, f64) {
    let adj = center * (1.0 + f64::from(ppb) * 1e-9);
    let adj = if adj.is_finite() { adj } else { 0.0 };
    let (shift, min) = if low_if {
        (0.0, MIN_LOW_IF_KHZ)
    } else {
        (IF_SHIFT_HZ, MIN_ZERO_IF_KHZ)
    };
    let khz = ((adj + shift) / 1000.0).round().clamp(f64::from(min), 4e6) as u32;
    (khz, adj - f64::from(khz) * 1000.0)
}

/// The size of one transfer: about 6.5 ms of samples in whole 512-byte packets
/// (as libairspyhf).
pub fn transfer_bytes(rate: u32) -> usize {
    let packets = (f64::from(rate) * 16384.0 / 625_000.0 / 512.0).round();
    (packets as usize).max(1) * 512
}

fn dev_err(what: &str, e: String) -> Error {
    Error::Device(format!("Airspy HF+: {what}: {e}"))
}

pub mod band;
mod convert;
pub mod iqbalancer;
pub mod proto;
mod retune;

/// Settings read from the arguments.
#[derive(Debug, Clone, PartialEq)]
pub struct HfConfig {
    pub rate: f64,
    pub center: Hz,
    pub gain: f32,
    /// The preamp, as the user switched it (`preamp=on` or the app's switch).
    pub preamp: bool,
    /// None: off; Some(high threshold).
    pub agc: Option<bool>,
    pub bias: bool,
    pub ppm: f64,
}

impl HfConfig {
    pub fn from_args(a: &Args, rate: f64) -> Result<HfConfig> {
        // as every other radio: automatic gain, unless a gain is given
        let default = if a.get("gain").is_some() { "off" } else { "low" };
        let agc = match a.str_or("agc", default).to_ascii_lowercase().as_str() {
            "off" | "0" => None,
            "high" => Some(true),
            "low" | "on" | "1" => Some(false),
            v => return Err(Error::Format(format!("agc={v}: use off, low or high"))),
        };
        Ok(HfConfig {
            rate: a.num_or("rate", rate)?,
            center: a.num_or("freq", 7.1e6)?,
            gain: a.num_or("gain", f64::from(GAIN_MAX_DB))? as f32,
            preamp: a.flag_or("preamp", false)?,
            agc,
            bias: a.flag_or("bias", false)?,
            ppm: a.num_or("ppm", 0.0)?,
        })
    }
}

/// What the radio is tuned to.
#[derive(Debug, Clone, Copy)]
struct Tuner {
    low_if: bool,
    ppb: i32,
    /// The LO last set (0: none yet).
    khz: u32,
    /// The error the radio reported for it (Hz).
    delta: f64,
}

impl Tuner {
    /// Tunes to `center`; returns the offset for the mixer, and whether the LO
    /// moved.
    fn tune(&mut self, c: &mut Guarded, center: Hz) -> Result<(f64, bool)> {
        let (khz, off) = tuning(center, self.ppb, self.low_if);
        let moved = khz != self.khz;
        if moved {
            proto::set_freq_khz(c, khz)?;
            self.khz = khz;
            // no answer: the last one stays, as in libairspyhf
            if let Some(d) = proto::freq_delta(c) {
                self.delta = d;
            }
        }
        Ok((off + self.delta, moved))
    }
}

/// What a start gives.
struct Running {
    reader: Reader,
    rate: f64,
    tuner: Tuner,
    mix: Arc<Mix>,
    att_steps: Vec<f32>,
    has_bias: bool,
    bias_on: bool,
}

/// An Airspy HF+ receiving.
pub struct AirspyHfSource {
    ctl: Arc<Mutex<Guarded>>,
    reader: Reader,
    cfg: HfConfig,
    rate: f64,
    tuner: Tuner,
    center: Hz,
    mix: Arc<Mix>,
    tune: Option<retune::Tune>,
    att_steps: Vec<f32>,
    has_bias: bool,
    bias_on: bool,
}

impl AirspyHfSource {
    pub fn open(args: &Args, rate: f64) -> Result<AirspyHfSource> {
        let cfg = HfConfig::from_args(args, rate)?;
        let found = crate::usb::find(&IDS);
        let f = crate::usb::pick(
            &found,
            args.get("serial"),
            args.num_or("index", 0.0)? as usize,
            "Airspy HF+",
        )?;
        let name = format!(
            "Airspy HF+ {}",
            rusty_air_sdr_core::serial_tail(&f.serial)
        );
        let dev = UsbDev::open(f, 0, &name)?;
        Self::start(Box::new(dev), name, cfg)
    }

    /// Sets the radio up and starts the stream.
    pub fn start(port: Box<dyn Port>, name: String, cfg: HfConfig) -> Result<AirspyHfSource> {
        let mut c = Guarded::new(port, &guard::AIRSPYHF);
        match Self::set_up(&mut c, name, &cfg) {
            Ok(r) => Ok(AirspyHfSource {
                ctl: Arc::new(Mutex::new(c)),
                reader: r.reader,
                center: cfg.center,
                cfg,
                att_steps: r.att_steps,
                rate: r.rate,
                tuner: r.tuner,
                mix: r.mix,
                tune: None,
                has_bias: r.has_bias,
                bias_on: r.bias_on,
            }),
            Err(e) => {
                // A failed start can leave both outputs on before there is a source to drop.
                let _ = proto::set_receiver(&mut c, false);
                let _ = proto::set_bias_tee(&mut c, false);
                let _ = proto::set_lna(&mut c, false);
                Err(e)
            }
        }
    }

    /// The start in the order of libairspyhf.
    fn set_up(c: &mut Guarded, name: String, cfg: &HfConfig) -> Result<Running> {
        c.select_alt(ALT_RX)?;
        // the radio may still stream for a program that ended without stopping it
        let _ = proto::set_receiver(c, false);
        let (rates, arch) = match proto::samplerates(c) {
            Some(r) => {
                let a = proto::architectures(c, r.len());
                (r, a)
            }
            None => (vec![DEFAULT_RATE], vec![false]),
        };
        let (idx, r) = crate::airspy::pick_rate(&rates, cfg.rate)
            .ok_or_else(|| Error::Device("Airspy HF+: the radio lists no sample rates".into()))?;
        let rate = f64::from(r);
        let att_steps = proto::att_steps(c);
        let flash = proto::flash_config(c);
        if let Some(f) = flash {
            for r in [
                proto::set_vctcxo(c, f.vctcxo),
                proto::set_frontend_options(c, f.frontend),
            ] {
                if let Err(e) = r {
                    log::warn!("{e}");
                }
            }
        }
        let mut tuner = Tuner {
            low_if: arch.get(idx).copied().unwrap_or(false),
            ppb: flash.unwrap_or_default().ppb - (cfg.ppm * 1000.0).round() as i32,
            khz: 0,
            delta: 0.0,
        };
        let _ = c.clear_rx_halt();
        if !tuner.low_if {
            // the radio must not be below the lowest LO of the new rate
            proto::set_freq_khz(c, MIN_ZERO_IF_KHZ)?;
        }
        proto::set_samplerate_index(c, idx as u16)?;
        let gain = proto::filter_gain(c);
        let (off, _) = tuner.tune(c, cfg.center)?;
        match cfg.agc {
            Some(high) => proto::set_agc(c, true, high)?,
            None => {
                proto::set_agc(c, false, false)?;
                proto::set_att(c, att_for(&att_steps, cfg.gain).0)?;
            }
        }
        // off unless the user asked for it, whatever the radio was left in and
        // whatever the front end options do: so always after them
        proto::set_lna(c, cfg.preamp)?;
        let has_bias = proto::bias_tee_count(c) > 0;
        let bias_on = cfg.bias && has_bias;
        if has_bias {
            // also off: the radio may still have it on from another program
            proto::set_bias_tee(c, bias_on)?;
        }
        let mix = Mix::new(off);
        proto::set_receiver(c, false)?;
        let _ = c.clear_rx_halt();
        let transfer = transfer_bytes(r);
        let stream = c.rx_stream(TRANSFERS, transfer)?;
        let feed = Feed::new(name, feed::DEFAULT_QUEUE);
        let reader = Reader::bytes(
            feed,
            "rusty-air-sdr-airspyhf",
            stream,
            convert::converter(rate, gain, !tuner.low_if, transfer / 4, Arc::clone(&mix)),
            Duration::from_secs(3),
        )?;
        proto::set_receiver(c, true)?;
        Ok(Running {
            reader,
            rate,
            tuner,
            mix,
            att_steps,
            has_bias,
            bias_on,
        })
    }

    /// True when the rate in use runs with a low IF.
    pub fn low_if(&self) -> bool {
        self.tuner.low_if
    }

    pub fn set_bias_tee(&mut self, on: bool) -> Result<()> {
        if !self.has_bias {
            return Err(Error::Unsupported(
                "this Airspy HF+ has no antenna power".into(),
            ));
        }
        // before the request: also after a failed one it goes off at the end
        self.bias_on |= on;
        proto::set_bias_tee(&mut lock(&self.ctl), on)?;
        self.bias_on = on;
        Ok(())
    }
}

impl Source for AirspyHfSource {
    fn sample_rate(&self) -> f64 {
        self.rate
    }

    fn center_frequency(&self) -> Hz {
        self.tune.as_ref().map_or(self.center, |t| t.old)
    }

    fn start_tune(&mut self, f: Hz) -> Result<Option<Hz>> {
        let old = self.center_frequency();
        self.set_center_frequency(f)?;
        self.tune = Some(retune::Tune::new(old, &self.reader.feed, transfer_bytes(self.rate as u32) / 4));
        Ok(None)
    }

    fn poll_tune(&mut self) -> Option<Result<Hz>> {
        let feed = &self.reader.feed;
        self.tune.take_if(|t| t.done(feed)).map(|_| Ok(self.center))
    }

    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        self.tune = None;
        let (off, moved) = self.tuner.tune(&mut lock(&self.ctl), f)?;
        self.mix.set(off, moved);
        self.center = f;
        Ok(f)
    }

    /// `db`: 0..48 (the attenuator); None = the radio's AGC.
    fn set_gain(&mut self, db: Option<f32>) -> Result<()> {
        let mut c = lock(&self.ctl);
        match db {
            None => {
                proto::set_agc(&mut c, true, false)?;
                self.cfg.agc = Some(false);
            }
            Some(db) => {
                proto::set_agc(&mut c, false, false)?;
                // off now, also when the attenuator fails
                self.cfg.agc = None;
                proto::set_att(&mut c, att_for(&self.att_steps, db).0)?;
                self.cfg.gain = db;
            }
        }
        Ok(())
    }

    fn read(&mut self, out: &mut [Complex32]) -> Result<usize> {
        match &mut self.tune {
            Some(t) => t.read(&self.reader.feed, out),
            None => self.reader.feed.read(out),
        }
    }

    fn is_realtime(&self) -> bool {
        true
    }

    fn controls(&self) -> rusty_air_sdr_core::SourceControls {
        rusty_air_sdr_core::SourceControls {
            bias_tee: self.has_bias,
            amp: true,
            amp_on: self.cfg.preamp,
            usable_hz: band::usable_hz(self.rate, self.tuner.low_if, self.mix.offset()),
            ..Default::default()
        }
    }

    /// The preamp (+6 dB). Only the user's own switch enables it.
    fn set_amp(&mut self, on: bool) -> Result<()> {
        proto::set_lna(&mut lock(&self.ctl), on)?;
        self.cfg.preamp = on;
        Ok(())
    }

    fn set_bias_tee(&mut self, on: bool) -> Result<()> {
        AirspyHfSource::set_bias_tee(self, on)
    }

    fn describe(&self) -> String {
        let g = match self.cfg.agc {
            Some(h) => format!("AGC {}", if h { "high" } else { "low" }),
            None => format!("gain {} dB", att_for(&self.att_steps, self.cfg.gain).1),
        };
        self.reader.feed.describe(&format!(
            "{} kHz{}, {g}",
            self.rate / 1e3,
            if self.tuner.low_if { " low IF" } else { "" }
        ))
    }

    fn notes(&self) -> Vec<String> {
        self.reader.feed.loss_note()
    }
}

impl Drop for AirspyHfSource {
    fn drop(&mut self) {
        let mut c = lock(&self.ctl);
        // first the radio, then the stream, as libairspyhf
        self.reader.feed.expect_end();
        let _ = proto::set_receiver(&mut c, false);
        self.reader.stop();
        if self.bias_on {
            let _ = proto::set_bias_tee(&mut c, false);
        }
        if self.cfg.preamp {
            let _ = proto::set_lna(&mut c, false);
        }
    }
}

#[cfg(test)]
mod fake;

#[cfg(test)]
mod tests;

pub mod vendor;
#[cfg(test)]
mod retune_tests;
