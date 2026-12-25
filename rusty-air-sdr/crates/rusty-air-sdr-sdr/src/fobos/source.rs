// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The part of the Fobos SDR driver that does not depend on how the radio
//! is reached (our USB code or RigExpert's library): the RF / HF choice,
//! the gain split, the stream and what comes after the sample conversion.

use super::convert::Conv;
use super::{Config, GAIN_MAX_DB, HF_BELOW_HZ, HF_MIN_HZ, Hf, LNA_DB, Plan, RF_MAX_HZ, SCALE};
use crate::feed::{self, ByteStream, Feed, Reader, lock};
use crate::gain::{Adc, AutoGainConfig, GainSetting, SoftAgc};
use crate::realiq::RealDdc;
use rusty_air_sdr_core::{Complex32, Error, GainStage, Hz, Result, Source};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Bytes per USB transfer with the stock firmware: 65536 samples.
pub const STOCK_TRANSFER: usize = 65536 * 4;

/// The commands every way of reaching the radio offers.
pub trait Radio: Send {
    /// The converter rates, ascending.
    fn rates(&self) -> Vec<f64>;
    /// Hardware and firmware, for the log and the description.
    fn info(&self) -> String;
    /// Returns the rate in use.
    fn set_rate(&mut self, hz: f64) -> Result<f64>;
    /// The HF inputs (true) or the RF input.
    fn set_direct(&mut self, on: bool) -> Result<()>;
    /// The tuner; returns the frequency in use.
    fn set_freq(&mut self, hz: f64) -> Result<f64>;
    /// LNA step 0..3, VGA step 0..31 (2 dB each).
    fn set_gain(&mut self, lna: u8, vga: u8) -> Result<()>;
    fn set_clock(&mut self, external: bool) -> Result<()>;
    /// The stream on (before the samples are read) and off.
    fn start(&mut self) -> Result<()>;
    fn stop(&mut self);
    /// Everything off, the radio left as the library leaves it.
    fn close(&mut self);
    /// The agile firmware: the I/Q order comes with the samples.
    fn agile(&self) -> bool;
    /// Stock firmware: the band plan swaps I and Q at the frequency set last.
    fn band_swap(&self) -> bool;
}

/// What runs the sample stream: our USB reader or the library's thread.
pub trait Streamer: Send {
    /// A running reader that puts samples into `feed`, through `post`.
    fn open(&mut self, feed: Arc<Feed>, post: Arc<Mutex<Post>>) -> Result<Reader>;
    /// The sample conversion state, when the stream converts raw samples.
    fn conv(&self) -> Option<Arc<Mutex<Conv>>> {
        None
    }
}

/// After the conversion: interleaved I/Q floats at the converter's rate
/// (full scale 0.25) to the output samples.
#[derive(Default)]
pub struct Post {
    /// The HF inputs: one real channel, through the DDC.
    pub direct: bool,
    /// 0: HF1 (the I samples), 1: HF2 (the Q samples).
    pub channel: usize,
    pub ddc: RealDdc,
    real: Vec<f32>,
}

impl Post {
    pub fn push(&mut self, iq: &[f32], out: &mut Vec<Complex32>) {
        if self.direct {
            self.real.clear();
            self.real.extend(iq.iter().skip(self.channel).step_by(2));
            self.ddc.process(&self.real, out);
        } else {
            out.extend(
                iq.chunks_exact(2)
                    .map(|p| Complex32::new(p[0] * SCALE, p[1] * SCALE)),
            );
        }
    }
}

/// Our USB stream: whole transfers through [`Conv`] and [`Post`].
pub struct UsbStreamer {
    make: Box<dyn FnMut() -> Result<Box<dyn ByteStream>> + Send>,
    size: usize,
    conv: Arc<Mutex<Conv>>,
}

impl UsbStreamer {
    pub fn new(
        make: impl FnMut() -> Result<Box<dyn ByteStream>> + Send + 'static,
        size: usize,
        agile: bool,
    ) -> UsbStreamer {
        UsbStreamer {
            make: Box::new(make),
            size,
            conv: Arc::new(Mutex::new(Conv::new(agile))),
        }
    }
}

impl Streamer for UsbStreamer {
    fn open(&mut self, feed: Arc<Feed>, post: Arc<Mutex<Post>>) -> Result<Reader> {
        let stream = (self.make)()?;
        let (conv, size) = (Arc::clone(&self.conv), self.size);
        lock(&conv).restart();
        let mut iq = Vec::new();
        let c: feed::Converter = Box::new(move |b: &[u8], out: &mut Vec<Complex32>| {
            iq.clear();
            lock(&conv).transfer(b, size, &mut iq);
            lock(&post).push(&iq, out);
        });
        Reader::bytes(
            feed,
            "rusty-air-sdr-fobos",
            stream,
            c,
            Duration::from_secs(3),
        )
    }

    fn conv(&self) -> Option<Arc<Mutex<Conv>>> {
        Some(Arc::clone(&self.conv))
    }
}

/// A Fobos SDR receiving.
pub struct FobosSource {
    radio: Box<dyn Radio>,
    streamer: Box<dyn Streamer>,
    post: Arc<Mutex<Post>>,
    reader: Option<Reader>,
    feed: Arc<Feed>,
    name: String,
    cfg: Config,
    plan: Plan,
    direct: Option<bool>,
    center: Hz,
    gain: (u8, u8),
    agc: Option<SoftAgc>,
    notes: Vec<String>,
}

fn agc_for(total: f32, rate: f64) -> SoftAgc {
    let cfg = AutoGainConfig {
        generic_max_db: GAIN_MAX_DB as i32,
        adc: Adc {
            bits: 14,
            compensated: false,
        },
        ..AutoGainConfig::default()
    };
    let start = GainSetting {
        lna: 0,
        vga: total as i32,
        amp: false,
    };
    SoftAgc::new(cfg, start, (rate / 20.0) as usize)
}

impl FobosSource {
    /// Sets the radio up for `cfg` and starts the stream. On an error the
    /// radio is closed again.
    pub fn start(
        mut radio: Box<dyn Radio>,
        streamer: Box<dyn Streamer>,
        name: String,
        cfg: Config,
    ) -> Result<FobosSource> {
        log::info!("{name}: {}", radio.info());
        let plan = super::plan(&radio.rates(), cfg.rate, cfg.hf_adc_cap);
        let gain = match (cfg.lna, cfg.vga, cfg.gain) {
            (None, None, g) => super::split_gain(g.unwrap_or(40.0)),
            (l, v, g) => {
                let (dl, dv) = super::split_gain(g.unwrap_or(40.0));
                (l.unwrap_or(dl), v.unwrap_or(dv))
            }
        };
        let auto = cfg.gain.is_none() && cfg.lna.is_none() && cfg.vga.is_none();
        let feed = Feed::new(name.clone(), (plan.out_hz / 4.0).max(65536.0) as usize);
        let mut s = FobosSource {
            radio: {
                radio
                    .set_clock(cfg.external_clock)
                    .and_then(|_| radio.set_gain(gain.0, gain.1))
                    .inspect_err(|_| radio.close())?;
                radio
            },
            streamer,
            post: Arc::new(Mutex::new(Post::default())),
            reader: None,
            feed,
            name,
            agc: auto.then(|| {
                agc_for(
                    LNA_DB[gain.0 as usize] + 2.0 * f32::from(gain.1),
                    plan.out_hz,
                )
            }),
            center: cfg.center,
            cfg,
            plan,
            direct: None,
            gain,
            notes: Vec::new(),
        };
        let f = s.center;
        if let Err(e) = s.tune(f) {
            s.shut();
            return Err(e);
        }
        Ok(s)
    }

    fn wants_direct(&self, f: f64) -> bool {
        self.cfg.hf != Hf::Off && f < HF_BELOW_HZ && self.plan.hf.is_some()
    }

    /// Stream off, the input and its converter rate, stream on.
    fn switch_input(&mut self, direct: bool) -> Result<()> {
        if let Some(mut r) = self.reader.take() {
            r.stop();
            self.radio.stop();
        }
        let (adc, decim) = match (direct, self.plan.hf) {
            (true, Some(h)) => h,
            _ => (self.plan.out_hz, 1),
        };
        self.radio.set_rate(adc)?;
        self.radio.set_direct(direct)?;
        {
            let mut p = lock(&self.post);
            p.direct = direct;
            p.channel = usize::from(self.cfg.hf == Hf::Hf2);
            if direct {
                p.ddc.design(decim);
            }
        }
        if let Some(c) = self.streamer.conv() {
            lock(&c).direct = direct;
        }
        self.direct = Some(direct);
        self.radio.start()?;
        self.feed = Feed::new(
            self.name.clone(),
            (self.plan.out_hz / 4.0).max(65536.0) as usize,
        );
        self.reader = Some(
            self.streamer
                .open(Arc::clone(&self.feed), Arc::clone(&self.post))?,
        );
        Ok(())
    }

    fn tune(&mut self, f: Hz) -> Result<Hz> {
        let direct = self.wants_direct(f);
        if self.direct != Some(direct) {
            self.switch_input(direct)?;
        }
        let hz = crate::hackrf::ppm_corrected(f.max(0.0), self.cfg.ppm);
        self.notes.clear();
        let mhz = |v: f64| format!("{:.6} MHz", v / 1e6);
        if direct {
            let (adc, _) = self.plan.hf.unwrap_or((self.plan.out_hz, 1));
            lock(&self.post).ddc.tune(adc, hz, f64::from(SCALE));
            if f > adc / 2.0 || f < HF_MIN_HZ {
                self.notes.push(format!(
                    "the HF inputs reach {} to {} at this sample rate; {} may be weak or absent",
                    mhz(HF_MIN_HZ),
                    mhz(adc / 2.0),
                    mhz(f)
                ));
            }
            self.center = f;
            return Ok(f);
        }
        if f < HF_BELOW_HZ {
            self.notes.push(match (self.cfg.hf, self.plan.hf) {
                (Hf::Off, _) => "the HF inputs are switched off (hf=off) and the RF input starts at 50 MHz".to_owned(),
                _ => format!(
                    "the HF inputs need a converter rate that is a multiple of {:.1} Msps; the RF input starts at 50 MHz",
                    self.plan.out_hz / 1e6
                ),
            });
        } else if f > RF_MAX_HZ {
            self.notes.push(format!(
                "the RF input is specified up to 6 GHz; {} may be weak or absent",
                mhz(f)
            ));
        }
        let got = self
            .radio
            .set_freq(hz)
            .map_err(|e| Error::Device(format!("{}: {} not tuned: {e}", self.name, mhz(f))))?;
        if let Some(c) = self.streamer.conv() {
            let swap = self.radio.band_swap();
            lock(&c).swap_iq = swap;
        }
        self.center = if self.cfg.ppm == 0.0 { got } else { f };
        Ok(self.center)
    }

    fn set_lna_vga(&mut self, lna: u8, vga: u8) -> Result<()> {
        self.radio.set_gain(lna, vga)?;
        self.gain = (lna, vga);
        Ok(())
    }

    /// The gain in dB now.
    pub fn gain_db(&self) -> f32 {
        LNA_DB[usize::from(self.gain.0.min(3))] + 2.0 * f32::from(self.gain.1)
    }

    fn shut(&mut self) {
        if let Some(mut r) = self.reader.take() {
            r.stop();
        }
        self.radio.stop();
        self.radio.close();
    }

    /// The plan of rates (for tests and the description).
    pub fn plan(&self) -> Plan {
        self.plan
    }
}

impl Source for FobosSource {
    fn sample_rate(&self) -> f64 {
        self.plan.out_hz
    }

    fn center_frequency(&self) -> Hz {
        self.center
    }

    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        self.tune(f)
    }

    fn gain_control(&self) -> Option<rusty_air_sdr_core::GainControl> {
        let value = self.agc.is_none().then(|| self.gain_db());
        Some(rusty_air_sdr_core::GainControl::db(0.0, super::GAIN_MAX_DB, 1.0, value))
    }

    fn set_gain(&mut self, db: Option<f32>) -> Result<()> {
        match db {
            None => {
                self.agc = Some(agc_for(self.gain_db(), self.plan.out_hz));
                Ok(())
            }
            Some(d) => {
                let (l, v) = super::split_gain(d);
                self.set_lna_vga(l, v)?;
                self.agc = None;
                Ok(())
            }
        }
    }

    fn gain_stages(&self) -> Vec<GainStage> {
        vec![
            GainStage::new(
                "fobos.lna",
                "LNA",
                (0.0, 33.0),
                1.0,
                "dB",
                LNA_DB[usize::from(self.gain.0.min(3))],
            ),
            GainStage::new(
                "fobos.vga",
                "VGA",
                (0.0, 62.0),
                2.0,
                "dB",
                2.0 * f32::from(self.gain.1),
            ),
        ]
    }

    fn set_gain_stage(&mut self, key: &str, value: f32) -> Result<()> {
        let v = if value.is_finite() { value } else { 0.0 };
        let (lna, vga) = match key {
            "fobos.lna" => (super::lna_step(v), self.gain.1),
            "fobos.vga" => (self.gain.0, (v.clamp(0.0, 62.0) / 2.0).round() as u8),
            _ => return Err(Error::Unsupported(format!("Fobos SDR: gain stage {key}"))),
        };
        self.agc = None;
        self.set_lna_vga(lna, vga)
    }

    fn read(&mut self, out: &mut [Complex32]) -> Result<usize> {
        let n = self.feed.read(out)?;
        if let Some(a) = self.agc.as_mut()
            && let Some(g) = a.feed(&out[..n])
        {
            let (l, v) = super::split_gain(g.vga as f32);
            if let Err(e) = self.set_lna_vga(l, v) {
                log::warn!("{}: automatic gain: {e}", self.name);
            }
        }
        Ok(n)
    }

    fn is_realtime(&self) -> bool {
        true
    }

    fn sample_rates(&self) -> Vec<f64> {
        self.radio.rates()
    }

    fn notes(&self) -> Vec<String> {
        self.notes.clone()
    }

    fn describe(&self) -> String {
        let input = match (self.direct, self.cfg.hf) {
            (Some(true), Hf::Hf2) => "HF2",
            (Some(true), _) => "HF1",
            _ => "RF",
        };
        self.feed.describe(&format!(
            "{:.1} Msps, {input}, LNA {} dB VGA {} dB{}",
            self.plan.out_hz / 1e6,
            LNA_DB[usize::from(self.gain.0.min(3))],
            2 * self.gain.1,
            if self.agc.is_some() { " auto" } else { "" }
        ))
    }
}

impl Drop for FobosSource {
    fn drop(&mut self) {
        self.shut();
    }
}
