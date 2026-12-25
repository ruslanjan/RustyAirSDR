// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! RTL-SDR dongles as driver "rtlsdr": our own USB driver
//! ([`RtlUsbSource`], the default, also used by `SourceKind::RtlUsb`) or,
//! with `use=vendor`, the installed librtlsdr (the FFI is
//! `rusty_air_sdr_vendor::native::rtlsdr`). The app's Source section shows
//! the choice as its Driver list when an RTL-SDR on USB is the radio; the
//! RTL-SDR Blog build of librtlsdr is a good fallback for a V4.
//!
//! Arguments: `index=` (the dongle's place in the list: the library numbers
//! the dongles in the same USB order as our driver), `rate=`, `freq=`,
//! `gain=` (dB, else the tuner's automatic gain), `ppm=`, `bias=on`.
//! Direct sampling, RTL AGC and offset tuning come from the radio settings
//! ([`Source::apply_radio_settings`]).

use crate::args::Args;
use crate::feed::{DEFAULT_QUEUE, Feed};
use rusty_air_sdr_core::{
    Complex32, DirectSampling, Error, Hz, RadioSettings, Result, Source, SourceControls,
};
use rusty_air_sdr_source::{Cu8Converter, RtlUsbConfig, RtlUsbSource, rtlusb::RTL_RATES};
use rusty_air_sdr_vendor::native::rtlsdr as lib;
use std::sync::Arc;

/// Whether librtlsdr loads, for the Driver list (cached by the loader).
pub fn vendor_status() -> std::result::Result<(), String> {
    match lib::load_problem() {
        None => Ok(()),
        Some(p) => Err(p),
    }
}

/// The nearest rate an RTL2832U takes: 225 001..300 000 or 900 001..3 200 000.
pub fn fit_rate(r: f64) -> u32 {
    let r = if r.is_finite() && r > 0.0 { r } else { 2.4e6 };
    let r = if r <= 225_000.0 {
        240_000.0
    } else if r <= 300_000.0 {
        r
    } else if r <= 900_000.0 {
        960_000.0
    } else {
        r.min(3_200_000.0)
    };
    r.round() as u32
}

/// Opens the dongle: our driver, or librtlsdr with `use=vendor`.
pub fn open(a: &Args, rate: f64) -> Result<Box<dyn Source>> {
    let index = a.num_or("index", 0.0)?.max(0.0) as u32;
    let rate = fit_rate(a.num_or("rate", rate)?);
    let ppm = ppm_i32(a.num_or("ppm", 0.0)?);
    let gain = a.num("gain")?.map(|g| g as f32);
    let center = a.num_or("freq", 100e6)?;
    let bias = a.flag_or("bias", false)?;
    let mut s: Box<dyn Source> = match crate::choice::chosen(a)? {
        crate::choice::VENDOR => Box::new(RtlLibSource::open(index, rate, center, gain, ppm)?),
        _ => {
            let cfg = RtlUsbConfig {
                sample_rate: rate,
                center,
                gain,
                ppm,
                ..RtlUsbConfig::default()
            };
            Box::new(RtlUsbSource::open_with(index, cfg)?)
        }
    };
    if bias {
        s.set_bias_tee(true)?;
    }
    Ok(s)
}

fn ppm_i32(ppm: f64) -> i32 {
    if ppm.is_finite() {
        ppm.round().clamp(-1000.0, 1000.0) as i32
    } else {
        0
    }
}

fn freq_u32(f: f64) -> u32 {
    if f.is_finite() {
        f.round().clamp(0.0, f64::from(u32::MAX)) as u32
    } else {
        0
    }
}

fn dev(e: String) -> Error {
    Error::Device(e)
}

/// The direct sampling input for `f`: 0 off, 1 I, 2 Q. "Auto" uses the Q
/// input below 24 MHz (28 MHz on a DXpatrol), except on an R828D (a V4
/// upconverts HF itself, and the RTL-SDR Blog library does it for it).
pub fn direct_sampling_for(s: &RadioSettings, tuner: i32, f: f64) -> i32 {
    let edge = if s.treat_as_dxpatrol { 28e6 } else { 24e6 };
    let hf = f < edge;
    match s.direct_sampling {
        DirectSampling::Off => 0,
        DirectSampling::I if hf => 1,
        DirectSampling::Q if hf => 2,
        DirectSampling::Auto if hf && tuner != lib::TUNER_R828D && !s.treat_as_v4 => 2,
        _ => 0,
    }
}

/// An RTL-SDR receiving through librtlsdr.
pub struct RtlLibSource {
    dev: lib::Device,
    feed: Arc<Feed>,
    rate: f64,
    center: u32,
    tuner: i32,
    radio: RadioSettings,
    /// What the library was last told (None: not yet).
    ds: Option<i32>,
    agc: Option<bool>,
    offset: Option<bool>,
    gain: Option<f32>,
    name: String,
}

impl RtlLibSource {
    pub fn open(
        index: u32,
        rate: u32,
        center: f64,
        gain: Option<f32>,
        ppm: i32,
    ) -> Result<RtlLibSource> {
        if let Some(p) = lib::load_problem() {
            return Err(Error::Device(format!("RTL-SDR: {p}")));
        }
        let listed = lib::list().into_iter().find(|d| d.index == index);
        let mut d = lib::Device::open(index).map_err(dev)?;
        let tuner = d.tuner();
        let base = listed.map_or_else(
            || format!("RTL-SDR #{index}"),
            |l| {
                let tail = rusty_air_sdr_core::serial_tail(&l.serial);
                format!("{} {tail}", l.name).trim().to_owned()
            },
        );
        let name = format!("{base} (library, {})", lib::tuner_name(tuner));
        let used = d.set_sample_rate(rate).map_err(dev)?;
        d.set_ppm(ppm).map_err(dev)?;
        let mut s = RtlLibSource {
            dev: d,
            feed: Feed::new(name.clone(), DEFAULT_QUEUE),
            rate: f64::from(used),
            center: freq_u32(center),
            tuner,
            radio: RadioSettings::default(),
            ds: None,
            agc: None,
            offset: None,
            gain,
            name,
        };
        s.apply_radio(center)?;
        s.center = s.dev.set_freq(freq_u32(center)).map_err(dev)?;
        s.set_gain(gain)?;
        let f = s.feed.clone();
        let mut conv = Cu8Converter::default();
        s.dev
            .start(Box::new(move |b: &[u8]| f.push(conv.convert(b))))
            .map_err(dev)?;
        Ok(s)
    }

    /// Direct sampling, RTL AGC and offset tuning for a tune to `f`; only
    /// what changed is sent (each call retunes the dongle).
    fn apply_radio(&mut self, f: f64) -> Result<()> {
        let ds = direct_sampling_for(&self.radio, self.tuner, f);
        if self.ds != Some(ds) {
            self.dev.set_direct_sampling(ds).map_err(dev)?;
            self.ds = Some(ds);
        }
        let agc = self.radio.rtl_agc;
        if self.agc != Some(agc) {
            self.dev.set_rtl_agc(agc).map_err(dev)?;
            self.agc = Some(agc);
        }
        let offset = self.radio.offset_tuning && ds == 0;
        if self.offset != Some(offset) {
            // tuners other than the E4000 / FC00xx refuse it: not an error
            if let Err(e) = self.dev.set_offset_tuning(offset)
                && offset
            {
                log::info!("{}: offset tuning: {e}", self.name);
            }
            self.offset = Some(offset);
        }
        Ok(())
    }
}

impl Source for RtlLibSource {
    fn sample_rate(&self) -> f64 {
        self.rate
    }

    fn center_frequency(&self) -> Hz {
        f64::from(self.center)
    }

    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        self.apply_radio(f)?;
        self.center = self.dev.set_freq(freq_u32(f)).map_err(dev)?;
        Ok(f64::from(self.center))
    }

    /// Tuner gain in dB (the nearest step), None for the tuner's own AGC.
    fn gain_control(&self) -> Option<rusty_air_sdr_core::GainControl> {
        Some(if self.ds != Some(0) {
            rusty_air_sdr_core::GainControl::fixed()
        } else {
            rusty_air_sdr_core::GainControl::rtl(self.dev.gains().to_vec(), self.gain)
        })
    }

    fn set_gain(&mut self, db: Option<f32>) -> Result<()> {
        let tenths = db.map(|g| {
            lib::nearest_gain(self.dev.gains(), g)
                .ok_or_else(|| Error::Unsupported("RTL-SDR: no tuner gains".into()))
        }).transpose()?;
        self.dev.set_gain(tenths).map_err(dev)?;
        self.gain = tenths.map(|g| g as f32 / 10.0);
        Ok(())
    }

    fn read(&mut self, out: &mut [Complex32]) -> Result<usize> {
        let n = self.feed.read(out)?;
        if n == 0
            && let Some(why) = self.dev.ended()
        {
            self.feed.fail(why);
        }
        Ok(n)
    }

    fn is_realtime(&self) -> bool {
        true
    }

    fn controls(&self) -> SourceControls {
        SourceControls {
            bias_tee: self.dev.has_bias_tee(),
            ppm: true,
            rtl: true,
            offset_tuning: true,
            amp: false,
            amp_on: false,
            bits: 8,
            ..Default::default()
        }
    }

    fn set_bias_tee(&mut self, on: bool) -> Result<()> {
        self.dev.set_bias_tee(on).map_err(dev)
    }

    fn set_ppm(&mut self, ppm: f64) -> Result<()> {
        self.dev.set_ppm(ppm_i32(ppm)).map_err(dev)
    }

    fn apply_radio_settings(&mut self, s: &RadioSettings) -> Result<()> {
        self.radio = s.clone();
        let f = f64::from(self.center);
        self.apply_radio(f)
    }

    fn sample_rates(&self) -> Vec<f64> {
        RTL_RATES.to_vec()
    }

    fn describe(&self) -> String {
        let g = match self.gain {
            None => "auto gain".to_owned(),
            Some(db) => format!("gain {db:.1} dB"),
        };
        self.feed
            .describe(&format!("{:.3} Msps, {g}", self.rate / 1e6))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_fit_the_dongle() {
        assert_eq!(fit_rate(100e3), 240_000);
        assert_eq!(fit_rate(250e3), 250_000);
        assert_eq!(fit_rate(500e3), 960_000);
        assert_eq!(fit_rate(2.4e6), 2_400_000);
        assert_eq!(fit_rate(10e6), 3_200_000);
        assert_eq!(fit_rate(f64::NAN), 2_400_000);
    }

    #[test]
    fn direct_sampling_choice() {
        let mut s = RadioSettings::default();
        assert_eq!(direct_sampling_for(&s, 5, 7e6), 2);
        assert_eq!(direct_sampling_for(&s, 5, 100e6), 0);
        assert_eq!(direct_sampling_for(&s, lib::TUNER_R828D, 7e6), 0);
        s.treat_as_v4 = true;
        assert_eq!(direct_sampling_for(&s, 5, 7e6), 0);
        s.direct_sampling = DirectSampling::I;
        assert_eq!(direct_sampling_for(&s, 5, 7e6), 1);
        assert_eq!(direct_sampling_for(&s, 5, 50e6), 0);
        s.direct_sampling = DirectSampling::Off;
        assert_eq!(direct_sampling_for(&s, 5, 7e6), 0);
    }

    #[test]
    fn missing_library_is_an_error_not_a_crash() {
        assert_eq!(crate::choice::driver_choices("rtlsdr").len(), 2);
        if lib::load_problem().is_some() {
            assert!(crate::open("rtlsdr", "index=0,use=vendor", 2.4e6).is_err());
        }
        assert!(crate::open("rtlsdr", "use=c", 2.4e6).is_err());
    }
}
