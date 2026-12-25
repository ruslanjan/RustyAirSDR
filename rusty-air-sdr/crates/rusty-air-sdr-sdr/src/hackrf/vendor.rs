// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The HackRF through Great Scott Gadgets' libhackrf: driver "hackrf" with
//! `use=vendor` (the FFI is `rusty_air_sdr_vendor::native::hackrf`). Our
//! own driver ([`HackRfSource`]) stays the default; the Source section's
//! Driver list (see [`crate::choice`]) lets the user fall back on the
//! maker's library. Receive only (transmit always uses our own driver).
//!
//! Arguments as the own driver: `serial=` (its end is enough), `index=`,
//! `lna=`, `vga=`, `gain=`, `amp=on`, `bias=on`, `bbfilter=`, `ppm=`,
//! `rate=`, `freq=`. The RF amplifier is set off at open unless the user
//! wrote `amp=on`, and later only by the user's own switch.

use super::*;
use rusty_air_sdr_vendor::native::hackrf as lib;

/// Whether libhackrf loads, for the Driver list (cached by the loader).
pub fn vendor_status() -> std::result::Result<(), String> {
    match lib::load_problem() {
        None => Ok(()),
        Some(p) => Err(p),
    }
}

fn dev(e: String) -> Error {
    Error::Device(e)
}

/// A HackRF receiving through libhackrf.
pub struct HackRfLibSource {
    dev: lib::Device,
    feed: Arc<Feed>,
    board: i32,
    cfg: RxConfig,
    center: Hz,
    agc: Option<SoftAgc>,
}

fn apply(d: &mut lib::Device, g: GainSetting) -> std::result::Result<(), String> {
    d.set_gains(g.lna.clamp(0, 40) as u32, g.vga.clamp(0, 62) as u32)
}

/// Opens the HackRF that `args` names through libhackrf.
pub fn open(args: &Args, rate: f64) -> Result<HackRfLibSource> {
    if let Some(p) = lib::load_problem() {
        return Err(Error::Device(format!("HackRF: {p}")));
    }
    let cfg = RxConfig::from_args(args, rate)?;
    let serial = match args.get("serial").map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => Some(s.to_owned()),
        None => {
            let i = args.num_or("index", 0.0)?.max(0.0) as usize;
            if i == 0 {
                None
            } else {
                let all = lib::list();
                Some(all.get(i).cloned().ok_or_else(|| {
                    Error::Device(format!(
                        "HackRF: libhackrf sees {} radio(s); there is no index={i}",
                        all.len()
                    ))
                })?)
            }
        }
    };
    let mut d = lib::Device::open(serial.as_deref()).map_err(dev)?;
    let board = d.board_id();
    let version = d.version();
    let tail = serial.as_deref().map(short_serial).unwrap_or("");
    let name = format!("{} {tail} (library)", board_name(board)).replace("  ", " ");
    if !version.is_empty() {
        log::info!("{name}: firmware {version}");
    }
    let agc = cfg.gain.is_none().then(|| {
        SoftAgc::new(
            AutoGainConfig::default(),
            gain_for_total(40, cfg.amp),
            (cfg.rate / 20.0) as usize,
        )
    });
    let gain = GainSetting {
        amp: cfg.amp,
        ..cfg.gain.unwrap_or_else(|| gain_for_total(40, cfg.amp))
    };
    d.set_sample_rate(cfg.rate).map_err(dev)?;
    d.set_filter(cfg.filter.unwrap_or_else(|| auto_filter_hz(cfg.rate, 0.0)))
        .map_err(dev)?;
    let hz = ppm_corrected(cfg.center, cfg.ppm);
    let hz = if hz.is_finite() {
        hz.round().clamp(0.0, 7.25e9) as u64
    } else {
        100_000_000
    };
    d.set_freq(hz).map_err(dev)?;
    apply(&mut d, gain).map_err(dev)?;
    // whatever the radio was left in: off unless the user asked for it
    d.set_amp(cfg.amp).map_err(dev)?;
    if cfg.bias && board_has_bias_tee(board) {
        d.set_bias_tee(true).map_err(dev)?;
    }
    let feed = Feed::new(name, feed::DEFAULT_QUEUE);
    let f = feed.clone();
    let mut conv = feed::cs8_converter();
    let mut buf = Vec::new();
    d.start(Box::new(move |b: &[u8]| {
        buf.clear();
        conv(b, &mut buf);
        f.push(&buf);
    }))
    .map_err(dev)?;
    let center = if cfg.ppm == 0.0 {
        hz as f64
    } else {
        cfg.center
    };
    Ok(HackRfLibSource {
        dev: d,
        feed,
        board,
        cfg,
        center,
        agc,
    })
}

impl HackRfLibSource {
    /// The board id the radio reported (-1 = not known).
    pub fn board(&self) -> i32 {
        self.board
    }

    /// The gain stages in use.
    pub fn gains(&self) -> GainSetting {
        match &self.agc {
            Some(a) => a.gain,
            None => GainSetting {
                amp: self.cfg.amp,
                ..self.cfg.gain.unwrap_or_default()
            },
        }
    }

    /// The RF amplifier (+14 dB). Only the user's own switch calls this.
    pub fn set_amp(&mut self, on: bool) -> Result<()> {
        self.dev.set_amp(on).map_err(dev)?;
        self.cfg.amp = on;
        if let Some(g) = self.cfg.gain.as_mut() {
            g.amp = on;
        }
        if let Some(a) = self.agc.as_mut() {
            a.gain.amp = on;
        }
        Ok(())
    }

    /// Antenna power (One and Pro only).
    pub fn set_bias_tee(&mut self, on: bool) -> Result<()> {
        if !board_has_bias_tee(self.board) {
            return Err(Error::Unsupported(format!(
                "{} has no antenna power",
                board_name(self.board)
            )));
        }
        self.dev.set_bias_tee(on).map_err(dev)
    }
}

impl Source for HackRfLibSource {
    fn sample_rate(&self) -> f64 {
        self.cfg.rate
    }

    fn center_frequency(&self) -> Hz {
        self.center
    }

    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        let hz = ppm_corrected(f, self.cfg.ppm);
        let hz = if hz.is_finite() {
            hz.round().clamp(0.0, 7.25e9) as u64
        } else {
            0
        };
        self.dev.set_freq(hz).map_err(dev)?;
        self.center = if self.cfg.ppm == 0.0 { hz as f64 } else { f };
        Ok(self.center)
    }

    fn gain_control(&self) -> Option<rusty_air_sdr_core::GainControl> {
        let value = self.cfg.gain.map(|g| (g.lna + g.vga) as f32);
        Some(rusty_air_sdr_core::GainControl::db(0.0, 102.0, 2.0, value))
    }

    fn set_gain(&mut self, db: Option<f32>) -> Result<()> {
        match db {
            None => {
                let start = self.gains();
                self.agc = Some(SoftAgc::new(
                    AutoGainConfig::default(),
                    start,
                    (self.cfg.rate / 20.0) as usize,
                ));
                self.cfg.gain = None;
            }
            Some(db) => {
                let db = if db.is_finite() { db.round() as i32 } else { 0 };
                let g = gain_for_total(db, self.cfg.amp);
                apply(&mut self.dev, g).map_err(dev)?;
                self.agc = None;
                self.cfg.gain = Some(g);
            }
        }
        Ok(())
    }

    /// The LNA and the VGA; the amplifier is not a stage (it stays as it is).
    fn gain_stages(&self) -> Vec<GainStage> {
        let g = self.gains();
        vec![
            GainStage::new("hackrf.lna", "LNA", (0.0, 40.0), 8.0, "dB", g.lna as f32),
            GainStage::new("hackrf.vga", "VGA", (0.0, 62.0), 2.0, "dB", g.vga as f32),
        ]
    }

    fn set_gain_stage(&mut self, key: &str, value: f32) -> Result<()> {
        let stages = self.gain_stages();
        let Some(st) = stages.iter().find(|s| s.key == key) else {
            return Err(Error::Unsupported(format!("HackRF: gain stage {key}")));
        };
        let v = st.snap(value) as i32;
        let mut g = self.gains();
        if key == "hackrf.lna" {
            g.lna = v;
        } else {
            g.vga = v;
        }
        apply(&mut self.dev, g).map_err(dev)?;
        self.agc = None;
        self.cfg.gain = Some(g);
        Ok(())
    }

    fn read(&mut self, out: &mut [Complex32]) -> Result<usize> {
        let n = self.feed.read(out)?;
        if n == 0 && !self.dev.is_streaming() {
            self.feed
                .fail("libhackrf stopped the stream (the radio unplugged, or a USB error)");
        }
        if let Some(a) = self.agc.as_mut()
            && let Some(g) = a.feed(&out[..n])
            && let Err(e) = apply(&mut self.dev, g)
        {
            log::warn!("{}: automatic gain: {e}", self.feed.name);
        }
        Ok(n)
    }

    fn is_realtime(&self) -> bool {
        true
    }

    fn controls(&self) -> rusty_air_sdr_core::SourceControls {
        rusty_air_sdr_core::SourceControls {
            amp: true,
            amp_on: self.cfg.amp,
            bits: 8,
            ..Default::default()
        }
    }

    fn set_amp(&mut self, on: bool) -> Result<()> {
        HackRfLibSource::set_amp(self, on)
    }

    fn describe(&self) -> String {
        let g = self.gains();
        self.feed.describe(&format!(
            "{:.1} Msps, LNA {} VGA {}{}{}",
            self.cfg.rate / 1e6,
            g.lna,
            g.vga,
            if g.amp { " amp" } else { "" },
            if self.agc.is_some() { " auto" } else { "" }
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_library_is_an_error_not_a_crash() {
        assert_eq!(crate::choice::driver_choices("hackrf").len(), 2);
        if lib::load_problem().is_some() {
            assert!(open(&Args::parse(""), 10e6).is_err());
            assert!(crate::open("hackrf", "use=vendor", 10e6).is_err());
        }
    }
}
