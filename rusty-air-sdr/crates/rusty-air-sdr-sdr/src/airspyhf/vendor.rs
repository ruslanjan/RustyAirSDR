// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The Airspy HF+ through Airspy's libairspyhf: driver "airspyhf" with
//! `use=vendor` (the FFI is `rusty_air_sdr_vendor::native::airspyhf`). Our
//! own driver ([`AirspyHfSource`]) stays the default; the Source section's
//! Driver list (see [`crate::choice`]) lets the user fall back on the
//! maker's library, which does its own IQ correction and fine tuning.
//!
//! Arguments as the own driver: `serial=`, `gain=` (0..48 dB: the
//! attenuator), `preamp=on` (only ever switched by the user), `agc=`,
//! `bias=on`, `ppm=`, `rate=`, `freq=`.

use super::*;
use rusty_air_sdr_vendor::native::airspyhf as lib;

/// Whether libairspyhf loads, for the Driver list (cached by the loader).
pub fn vendor_status() -> std::result::Result<(), String> {
    match lib::load_problem() {
        None => Ok(()),
        Some(p) => Err(p),
    }
}

fn dev(e: String) -> Error {
    Error::Device(e)
}

/// `serial=` as libairspyhf's number: the hex digits after "SN:".
pub fn parse_serial(s: &str) -> Result<u64> {
    let t = s.trim();
    let t = t.rsplit_once("SN:").map_or(t, |(_, n)| n).trim();
    u64::from_str_radix(t.trim_start_matches("0x"), 16)
        .map_err(|_| Error::Format(format!("Airspy HF+: serial={s} is not a hex serial number")))
}

/// The serial number of the radio `i` when the user names none: the one that
/// the Radio list shows (`listed`, in the order of USB) when the library sees
/// it too, else the library's own (`seen`). 0, the library's first, when it
/// lists nothing (it leaves out a radio in use).
fn unnamed(i: usize, listed: &[String], seen: &[u64]) -> Result<u64> {
    let shown = listed.get(i).and_then(|s| parse_serial(s).ok());
    match shown.filter(|s| seen.contains(s)).or_else(|| seen.get(i).copied()) {
        Some(s) => Ok(s),
        None if i == 0 => Ok(0),
        None => Err(Error::Device(format!(
            "Airspy HF+: libairspyhf sees {} radio(s); there is no index={i}",
            seen.len()
        ))),
    }
}

/// An Airspy HF+ receiving through libairspyhf.
pub struct AirspyHfLibSource {
    dev: lib::Device,
    feed: Arc<Feed>,
    cfg: HfConfig,
    rate: f64,
    low_if: bool,
    center: Hz,
    has_bias: bool,
    att_steps: Vec<f32>,
    rates: Vec<u32>,
}

/// Opens the HF+ that `args` names through libairspyhf.
pub fn open(args: &Args, rate: f64) -> Result<AirspyHfLibSource> {
    if let Some(p) = lib::load_problem() {
        return Err(Error::Device(format!("Airspy HF+: {p}")));
    }
    let cfg = HfConfig::from_args(args, rate)?;
    let serial = match args.get("serial") {
        Some(s) => parse_serial(s)?,
        None => {
            let i = args.num_or("index", 0.0)?.max(0.0) as usize;
            let listed: Vec<String> = crate::usb::find(&IDS).into_iter().map(|f| f.serial).collect();
            unnamed(i, &listed, &lib::list())?
        }
    };
    let mut d = lib::Device::open(serial).map_err(dev)?;
    let rates = d.samplerates();
    let (_, r) = crate::airspy::pick_rate(&rates, cfg.rate)
        .ok_or_else(|| Error::Device("Airspy HF+: libairspyhf lists no sample rates".into()))?;
    d.set_samplerate(r).map_err(dev)?;
    let low_if = d.is_low_if();
    // the radio's own calibration, then the user's ppm on top (this
    // session only: nothing is written to the radio)
    let ppb = d.calibration() - (cfg.ppm * 1000.0).round() as i32;
    if cfg.ppm != 0.0 {
        d.set_calibration(ppb).map_err(dev)?;
    }
    d.set_freq(cfg.center).map_err(dev)?;
    let att_steps = proto::usable_att_steps(d.att_steps());
    match cfg.agc {
        Some(high) => d.set_agc(Some(high)).map_err(dev)?,
        None => {
            d.set_agc(None).map_err(dev)?;
            d.set_att(att_for(&att_steps, cfg.gain).0 as u8)
                .map_err(dev)?;
        }
    }
    // off unless the user asked for it, whatever the radio was left in
    d.set_preamp(cfg.preamp).map_err(dev)?;
    let has_bias = d.has_bias_tee();
    if cfg.bias && has_bias {
        d.set_bias_tee(true).map_err(dev)?;
    } else if has_bias
        // the radio may still have it on from another program
        && let Err(e) = d.set_bias_tee(false)
    {
        log::warn!("{e}");
    }
    let version = d.version();
    let name = if serial == 0 {
        "Airspy HF+ (library)".to_owned()
    } else {
        let t = format!("{serial:016X}");
        format!("Airspy HF+ {} (library)", &t[12..])
    };
    if !version.is_empty() {
        log::info!("{name}: firmware {version}");
    }
    let feed = Feed::new(name, feed::DEFAULT_QUEUE);
    let f = feed.clone();
    d.start(Box::new(move |s: &[Complex32], lost| f.push_after(lost, s)))
        .map_err(dev)?;
    Ok(AirspyHfLibSource {
        dev: d,
        feed,
        rate: f64::from(r),
        low_if,
        center: cfg.center,
        cfg,
        has_bias,
        att_steps,
        rates,
    })
}

impl AirspyHfLibSource {
    pub fn set_bias_tee(&mut self, on: bool) -> Result<()> {
        if !self.has_bias {
            return Err(Error::Unsupported(
                "this Airspy HF+ has no antenna power".into(),
            ));
        }
        self.dev.set_bias_tee(on).map_err(dev)
    }
}

impl Source for AirspyHfLibSource {
    fn sample_rate(&self) -> f64 {
        self.rate
    }

    fn center_frequency(&self) -> Hz {
        self.center
    }

    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        self.dev.set_freq(f).map_err(dev)?;
        self.center = f;
        Ok(f)
    }

    fn sample_rates(&self) -> Vec<f64> {
        self.rates.iter().copied().map(f64::from).collect()
    }

    fn gain_control(&self) -> Option<rusty_air_sdr_core::GainControl> {
        let table = self.att_steps.iter().map(|a| ((48.0 - a) * 10.0).round() as i32).collect();
        let value = self.cfg.agc.is_none().then(|| att_for(&self.att_steps, self.cfg.gain).1);
        Some(rusty_air_sdr_core::GainControl::rtl(table, value))
    }

    /// `db`: 0..48 (the attenuator); None = the radio's AGC.
    fn set_gain(&mut self, db: Option<f32>) -> Result<()> {
        match db {
            None => {
                self.dev.set_agc(Some(false)).map_err(dev)?;
                self.cfg.agc = Some(false);
            }
            Some(db) => {
                self.dev.set_agc(None).map_err(dev)?;
                // off now, also when the attenuator fails
                self.cfg.agc = None;
                self.dev
                    .set_att(att_for(&self.att_steps, db).0 as u8)
                    .map_err(dev)?;
                self.cfg.gain = db;
            }
        }
        Ok(())
    }

    fn read(&mut self, out: &mut [Complex32]) -> Result<usize> {
        let n = self.feed.read(out)?;
        if n == 0 && !self.dev.is_streaming() {
            self.feed
                .fail("libairspyhf stopped the stream (the radio unplugged, or a USB error)");
        }
        Ok(n)
    }

    fn is_realtime(&self) -> bool {
        true
    }

    fn controls(&self) -> rusty_air_sdr_core::SourceControls {
        rusty_air_sdr_core::SourceControls {
            bias_tee: self.has_bias,
            amp: true,
            amp_on: self.cfg.preamp,
            // the library puts the LO where the own driver does
            usable_hz: band::usable_hz(self.rate, self.low_if, tuning(self.center, 0, self.low_if).1),
            ..Default::default()
        }
    }

    /// The preamp (+6 dB). Only the user's own switch calls this.
    fn set_amp(&mut self, on: bool) -> Result<()> {
        self.dev.set_preamp(on).map_err(dev)?;
        self.cfg.preamp = on;
        Ok(())
    }

    fn set_bias_tee(&mut self, on: bool) -> Result<()> {
        AirspyHfLibSource::set_bias_tee(self, on)
    }

    fn describe(&self) -> String {
        let g = match self.cfg.agc {
            Some(h) => format!("AGC {}", if h { "high" } else { "low" }),
            None => format!("gain {} dB", att_for(&self.att_steps, self.cfg.gain).1),
        };
        self.feed.describe(&format!("{} kHz, {g}", self.rate / 1e3))
    }

    fn notes(&self) -> Vec<String> {
        self.feed.loss_note()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serials() {
        assert_eq!(
            parse_serial("AIRSPYHF SN:3B52AB5DADA81A5C").unwrap(),
            0x3b52_ab5d_ada8_1a5c
        );
        assert_eq!(parse_serial("1f").unwrap(), 0x1f);
        assert!(parse_serial("xyz").is_err());
    }

    #[test]
    fn a_radio_without_a_name_is_the_listed_one() {
        let listed = ["AIRSPYHF SN:00000000000000B2".to_owned(), "AIRSPYHF SN:00000000000000A1".to_owned()];
        // the library has another order
        assert_eq!(unnamed(0, &listed, &[0xa1, 0xb2]).unwrap(), 0xb2);
        assert_eq!(unnamed(1, &listed, &[0xa1, 0xb2]).unwrap(), 0xa1);
        // no serial from USB, a radio that the library does not see, none at all
        assert_eq!(unnamed(0, &[String::new()], &[0xa1]).unwrap(), 0xa1);
        assert_eq!(unnamed(0, &listed, &[0xa1]).unwrap(), 0xa1);
        assert_eq!(unnamed(0, &listed, &[]).unwrap(), 0);
        assert!(unnamed(2, &listed, &[0xa1, 0xb2]).is_err());
    }

    #[test]
    fn missing_library_is_an_error_not_a_crash() {
        assert_eq!(crate::choice::driver_choices("airspyhf").len(), 2);
        if lib::load_problem().is_some() {
            assert!(open(&Args::parse(""), 768e3).is_err());
            assert!(crate::open("airspyhf", "use=vendor", 768e3).is_err());
        }
    }
}
