// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! FUNcube Dongle Pro+ (192 kHz) and Pro (96 kHz). The dongle is a USB sound
//! card that records the I/Q pair (left I, right Q) and a HID device that
//! takes the commands (frequency, gains, antenna power). The samples come
//! through the system's sound card driver (`cpal`, as the `audio` driver);
//! the commands go through one of two paths that the user picks in the
//! radio's Driver list (`use=`, see [`crate::choice`] and [`hid`]):
//!
//! - `use=rust` (the default): ours, the HID interface over `nusb`;
//! - `use=vendor`: the system's HID driver (`hidapi`), the fallback when ours
//!   does not work on a computer.
//!
//! Fails safely: a dongle that does not answer, or is in its boot loader, is
//! an error, never a crash; every wait is bounded. Only the commands of
//! [`proto::ALLOWED`] are sent (nothing that resets or reflashes the dongle).
//! The Pro+ LNA is never switched by the overall gain or by automatic gain:
//! only its own slider changes it.
//!
//! Arguments: `use=rust|vendor`, `index=` (from 0), `serial=`, `audio=` (part of the sound
//! card's name or its id, when the dongle's card is not found by itself),
//! `gain=` (dB: Pro+ IF gain 0..59, Pro LNA -5..30), `bias=on`, `ppm=`,
//! `invert=on` (swap the spectrum), `dc=off` (keep the DC spike).

pub mod hid;
pub mod proto;

use crate::args::Args;
use crate::audioif::{AudioIfConfig, AudioIqMode};
use crate::soundcard::SoundCardSource;
use crate::usb;
use proto::{HidLink, cmd};
use rusty_air_sdr_core::{Complex32, Error, GainStage, Hz, Result, Source, SourceControls};

pub const VID: u16 = 0x04d8;
pub const PID_PRO: u16 = 0xfb56;
pub const PID_PRO_PLUS: u16 = 0xfb31;
pub const IDS: [(u16, u16); 2] = [(VID, PID_PRO_PLUS), (VID, PID_PRO)];

/// Which dongle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    ProPlus,
    Pro,
}

impl Model {
    pub fn from_pid(pid: u16) -> Model {
        if pid == PID_PRO {
            Model::Pro
        } else {
            Model::ProPlus
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Model::ProPlus => "FUNcube Dongle Pro+",
            Model::Pro => "FUNcube Dongle Pro",
        }
    }
    /// The sample rate of its sound card.
    pub fn rate(self) -> f64 {
        match self {
            Model::ProPlus => 192_000.0,
            Model::Pro => 96_000.0,
        }
    }
    /// The tuning range, for the error text.
    pub fn range(self) -> &'static str {
        match self {
            Model::ProPlus => "0.15-260 MHz and 410-2050 MHz",
            Model::Pro => "64-1700 MHz, with a gap near 1100-1270 MHz",
        }
    }
    /// The ALSA card id ("V20"): part of the sound card's system name on Linux.
    fn alsa_id(self) -> &'static str {
        match self {
            Model::ProPlus => "card=v20",
            Model::Pro => "card=v10",
        }
    }
}

/// How the commands reach the dongle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Path {
    /// Ours, over `nusb` (`use=rust`).
    Usb,
    /// The system's HID driver (`use=vendor`).
    System,
}

/// The dongle's sound card among `cards` (name, id; [`crate::soundcard::input_device_ids`]):
/// `want` (part of a name or id) when given, else a card named FUNcube (or
/// the model's ALSA card). On Linux the direct device ("hw:") comes first:
/// it gives the dongle's own rate untouched.
pub fn pick_card(cards: &[(String, String)], model: Model, want: Option<&str>) -> Option<String> {
    let lc = |s: &str| s.to_ascii_lowercase();
    let fits = |n: &str, id: &str| match want {
        Some(w) => lc(n).contains(&lc(w)) || lc(id).contains(&lc(w)),
        None => lc(n).contains("funcube") || lc(id).contains(model.alsa_id()),
    };
    let rank = |id: &str| {
        let id = lc(id);
        if id.starts_with("hw:") {
            0
        } else if id.starts_with("plughw:") {
            1
        } else if id.contains(':') {
            3
        } else {
            2
        }
    };
    cards
        .iter()
        .filter(|(n, id)| fits(n, id))
        .min_by_key(|(_, id)| rank(id))
        .map(|(_, id)| id.clone())
}

/// The settings of the gain stages.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gains {
    /// Pro+: 0 off, 1 on. Pro: dB (-5..30).
    pub lna: f32,
    /// Pro+: 0 off, 1 on. Pro: 4 or 12 dB.
    pub mixer: f32,
    /// Pro+: 0..59 dB. Pro: IF gain 1, -3 or 6 dB.
    pub if1: f32,
    /// Pro: IF gain 2, 0..9 dB. Pro+: not used.
    pub if2: f32,
}

/// The default gains (and the gains of `set_gain(None)`): Pro+ IF 30 dB, Pro LNA 20 dB.
pub const AUTO_IF_DB: f32 = 30.0;
pub const AUTO_PRO_LNA_DB: f32 = 20.0;

/// A FUNcube Dongle.
pub struct FunCubeSource {
    model: Model,
    path: Path,
    link: Box<dyn HidLink>,
    audio: Box<dyn Source>,
    firmware: String,
    center: Hz,
    ppm: f64,
    gains: Gains,
    bias: bool,
    notes: Vec<String>,
}

fn dev_err(model: Model, what: &str, e: &str) -> Error {
    Error::Device(format!("{}: {what}: {e}", model.name()))
}

impl FunCubeSource {
    pub fn open(a: &Args, _rate: f64) -> Result<FunCubeSource> {
        let path = if crate::choice::chosen(a)? == crate::choice::VENDOR {
            Path::System
        } else {
            Path::Usb
        };
        let found = usb::find(&IDS);
        let f = usb::pick(
            &found,
            a.get("serial"),
            a.num_or("index", 0.0)? as usize,
            "FUNcube Dongle",
        )?;
        let model = Model::from_pid(f.pid);
        let link: Box<dyn HidLink> = match path {
            Path::Usb => Box::new(hid::UsbHid::open(f).map_err(|e| dev_err(model, "control", &e))?),
            Path::System => open_system(f, &found, model)?,
        };
        let card = pick_card(&crate::soundcard::input_device_ids(), model, a.get("audio")).ok_or_else(|| {
            dev_err(
                model,
                "sound card",
                "the dongle's sound card is not among the recording devices; check that the system sees it, or name it with audio=",
            )
        })?;
        let cfg = AudioIfConfig {
            mode: AudioIqMode::StereoIq,
            invert: a.flag_or("invert", false)?,
            dc: a.flag_or("dc", true)?,
            rate: model.rate(),
            ..AudioIfConfig::default()
        };
        let audio = SoundCardSource::open_with(cfg, Some(card), model.name().to_owned(), 0.0)
            .map_err(|e| dev_err(model, "sound card", &e.to_string()))?;
        let mut s = FunCubeSource::with_parts(link, Box::new(audio), model, path)?;
        s.ppm = a.num_or("ppm", 0.0)?.clamp(-500.0, 500.0);
        s.set_bias_tee(a.flag_or("bias", false)?)?;
        // without a gain the default one, not what the program before left
        s.set_gain(match a.get("gain") {
            Some(_) => Some(a.num_or("gain", 0.0)? as f32),
            None => None,
        })?;
        if let Some(fr) = a.get("freq") {
            let hz = a.num_or("freq", 0.0)?;
            if hz > 0.0 {
                s.set_center_frequency(hz)
                    .map_err(|e| Error::Device(format!("{e} (freq={fr})")))?;
            }
        }
        Ok(s)
    }

    /// The driver on a HID link and a sample source (the tests give fakes):
    /// checks the firmware and reads the gains the dongle has.
    pub fn with_parts(
        mut link: Box<dyn HidLink>,
        audio: Box<dyn Source>,
        model: Model,
        path: Path,
    ) -> Result<FunCubeSource> {
        let firmware = match proto::query(link.as_mut()).map_err(|e| dev_err(model, "query", &e))? {
            proto::Firmware::App(t) => t,
            proto::Firmware::BootLoader => {
                return Err(dev_err(
                    model,
                    "firmware",
                    "the dongle is in its boot loader (no working firmware); load its firmware with the FUNcube tools first",
                ));
            }
        };
        let mut s = FunCubeSource {
            model,
            path,
            link,
            audio,
            firmware,
            center: 0.0,
            ppm: 0.0,
            gains: Gains {
                lna: 0.0,
                mixer: 0.0,
                if1: 0.0,
                if2: 0.0,
            },
            bias: false,
            notes: Vec::new(),
        };
        s.gains = s.read_gains();
        if let Ok(a) = proto::send(s.link.as_mut(), cmd::GET_FREQ_HZ, &[]) {
            s.center = f64::from(u32::from_le_bytes([a[0], a[1], a[2], a[3]]));
        }
        Ok(s)
    }

    /// The gains the dongle reports (a value it does not report: the default).
    fn read_gains(&mut self) -> Gains {
        let l = self.link.as_mut();
        let mut get = |c| proto::get_byte(l, c).ok();
        match self.model {
            Model::ProPlus => Gains {
                lna: get(cmd::GET_LNA_GAIN).map_or(1.0, |v| f32::from(u8::from(v != 0))),
                mixer: get(cmd::GET_MIXER_GAIN).map_or(1.0, |v| f32::from(u8::from(v != 0))),
                if1: get(cmd::GET_IF_GAIN).map_or(AUTO_IF_DB, |v| f32::from(v.min(59))),
                if2: 0.0,
            },
            Model::Pro => Gains {
                lna: get(cmd::GET_LNA_GAIN)
                    .and_then(proto::pro_lna_db)
                    .unwrap_or(AUTO_PRO_LNA_DB),
                mixer: get(cmd::GET_MIXER_GAIN).map_or(12.0, |v| if v == 0 { 4.0 } else { 12.0 }),
                if1: get(cmd::GET_IF_GAIN).map_or(6.0, |v| if v == 0 { -3.0 } else { 6.0 }),
                if2: get(cmd::GET_IF_GAIN2).map_or(0.0, |v| 3.0 * f32::from(v.min(3))),
            },
        }
    }

    fn set(&mut self, c: u8, v: u8, what: &str) -> Result<()> {
        proto::set_byte(self.link.as_mut(), c, v).map_err(|e| dev_err(self.model, what, &e))
    }

    fn key(&self, stage: &str) -> String {
        match self.model {
            Model::ProPlus => format!("fcdpp.{stage}"),
            Model::Pro => format!("fcd.{stage}"),
        }
    }

    pub fn model(&self) -> Model {
        self.model
    }

    pub fn gains(&self) -> Gains {
        self.gains
    }
}

/// Opens the system HID path of dongle `f` (its place among the dongles of its model).
fn open_system(f: &usb::Found, found: &[usb::Found], model: Model) -> Result<Box<dyn HidLink>> {
    #[cfg(all(
        feature = "hid",
        any(windows, target_os = "linux", target_os = "macos")
    ))]
    {
        let same: Vec<&usb::Found> = found.iter().filter(|d| d.pid == f.pid).collect();
        let i = same
            .iter()
            .position(|d| d.info.place == f.info.place)
            .unwrap_or(0);
        Ok(Box::new(hid::SysHid::open(f.vid, f.pid, i).map_err(
            |e| dev_err(model, "control (system driver)", &e),
        )?))
    }
    #[cfg(not(all(
        feature = "hid",
        any(windows, target_os = "linux", target_os = "macos")
    )))]
    {
        let _ = (f, found);
        Err(dev_err(
            model,
            "control",
            "this build has no system HID path; choose Driver: Built-in (Rust)",
        ))
    }
}

impl Source for FunCubeSource {
    fn sample_rate(&self) -> f64 {
        self.audio.sample_rate()
    }

    fn center_frequency(&self) -> Hz {
        self.center
    }

    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        let k = 1.0 + self.ppm * 1e-6;
        let want = f * k;
        if !want.is_finite() || !(1.0..=4.0e9).contains(&want) {
            return Err(dev_err(
                self.model,
                "tune",
                &format!("{f} Hz is not a frequency it can take"),
            ));
        }
        match proto::set_freq(self.link.as_mut(), want.round() as u32) {
            Ok(got) => {
                self.notes.clear();
                self.center = f64::from(got) / k;
                Ok(self.center)
            }
            Err(e) => {
                self.notes = vec![format!(
                    "{} did not tune {:.3} MHz (it covers {})",
                    self.model.name(),
                    f / 1e6,
                    self.model.range()
                )];
                Err(dev_err(
                    self.model,
                    &format!("tune {:.3} MHz", f / 1e6),
                    &format!("{e}; it covers {}", self.model.range()),
                ))
            }
        }
    }

    /// Pro+: the IF gain (0..59 dB); the LNA and mixer switches keep their
    /// state. Pro: the LNA gain (-5..30 dB). None: Pro+ IF 30 dB, Pro LNA 20 dB.
    fn gain_control(&self) -> Option<rusty_air_sdr_core::GainControl> {
        use rusty_air_sdr_core::GainControl;
        let mut control = match self.model {
            Model::ProPlus => GainControl::db(0.0, 59.0, 1.0, Some(self.gains.if1)),
            Model::Pro => {
                let tenths = proto::PRO_LNA.iter().map(|(_, db)| (db * 10.0) as i32).collect();
                GainControl::rtl(tenths, Some(self.gains.lna))
            }
        };
        control.auto = false;
        Some(control)
    }

    fn set_gain(&mut self, db: Option<f32>) -> Result<()> {
        match self.model {
            Model::ProPlus => {
                let v = db
                    .filter(|d| d.is_finite())
                    .unwrap_or(AUTO_IF_DB)
                    .clamp(0.0, 59.0)
                    .round();
                self.set_gain_stage(&self.key("if"), v)
            }
            Model::Pro => {
                let v = db.filter(|d| d.is_finite()).unwrap_or(AUTO_PRO_LNA_DB);
                self.set_gain_stage(&self.key("lna"), v)
            }
        }
    }

    fn read(&mut self, out: &mut [Complex32]) -> Result<usize> {
        self.audio.read(out)
    }

    fn is_realtime(&self) -> bool {
        true
    }

    fn describe(&self) -> String {
        format!(
            "{} ({}, {}), {:.6} MHz; {}",
            self.model.name(),
            match self.path {
                Path::Usb => "our USB control",
                Path::System => "system HID driver",
            },
            self.firmware,
            self.center / 1e6,
            self.audio.describe()
        )
    }

    fn controls(&self) -> SourceControls {
        SourceControls {
            bias_tee: true,
            ppm: true,
            ..SourceControls::default()
        }
    }

    fn set_bias_tee(&mut self, on: bool) -> Result<()> {
        match self.set(cmd::SET_BIAS_TEE, u8::from(on), "antenna power") {
            Ok(()) => {
                self.bias = on;
                Ok(())
            }
            // a board without the bias tee refuses it; off is then already true
            Err(_) if !on => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn set_ppm(&mut self, ppm: f64) -> Result<()> {
        self.ppm = if ppm.is_finite() {
            ppm.clamp(-500.0, 500.0)
        } else {
            0.0
        };
        if self.center > 0.0 {
            self.set_center_frequency(self.center)?;
        }
        Ok(())
    }

    fn sample_rates(&self) -> Vec<f64> {
        vec![self.model.rate()]
    }

    fn gain_stages(&self) -> Vec<GainStage> {
        let g = self.gains;
        let k = |s: &str| self.key(s);
        match self.model {
            Model::ProPlus => vec![
                GainStage::new(&k("lna"), "LNA", (0.0, 1.0), 1.0, "", g.lna),
                GainStage::new(&k("mixer"), "Mixer", (0.0, 1.0), 1.0, "", g.mixer),
                GainStage::new(&k("if"), "IF", (0.0, 59.0), 1.0, "dB", g.if1),
            ],
            Model::Pro => vec![
                GainStage::new(&k("lna"), "LNA", (-5.0, 30.0), 2.5, "dB", g.lna),
                GainStage::new(&k("mixer"), "Mixer", (4.0, 12.0), 8.0, "dB", g.mixer),
                GainStage::new(&k("if1"), "IF 1", (-3.0, 6.0), 9.0, "dB", g.if1),
                GainStage::new(&k("if2"), "IF 2", (0.0, 9.0), 3.0, "dB", g.if2),
            ],
        }
    }

    fn set_gain_stage(&mut self, key: &str, value: f32) -> Result<()> {
        let st = self
            .gain_stages()
            .into_iter()
            .find(|s| s.key == key)
            .ok_or_else(|| Error::Unsupported(format!("gain stage {key}")))?;
        let v = st.snap(value);
        let name = key.split('.').nth(1).unwrap_or("");
        match (self.model, name) {
            (Model::ProPlus, "lna") => {
                self.set(cmd::SET_LNA_GAIN, v as u8, "LNA")?;
                self.gains.lna = v;
            }
            (Model::ProPlus, "mixer") => {
                self.set(cmd::SET_MIXER_GAIN, v as u8, "mixer gain")?;
                self.gains.mixer = v;
            }
            (Model::ProPlus, "if") => {
                self.set(cmd::SET_IF_GAIN, v as u8, "IF gain")?;
                self.gains.if1 = v;
            }
            (Model::Pro, "lna") => {
                let code = proto::pro_lna_code(v);
                self.set(cmd::SET_LNA_GAIN, code, "LNA gain")?;
                self.gains.lna = proto::pro_lna_db(code).unwrap_or(v);
            }
            (Model::Pro, "mixer") => {
                self.set(cmd::SET_MIXER_GAIN, u8::from(v > 8.0), "mixer gain")?;
                self.gains.mixer = v;
            }
            (Model::Pro, "if1") => {
                self.set(cmd::SET_IF_GAIN, u8::from(v > 1.5), "IF gain 1")?;
                self.gains.if1 = v;
            }
            (Model::Pro, "if2") => {
                self.set(cmd::SET_IF_GAIN2, (v / 3.0).round() as u8, "IF gain 2")?;
                self.gains.if2 = v;
            }
            _ => return Err(Error::Unsupported(format!("gain stage {key}"))),
        }
        Ok(())
    }

    fn notes(&self) -> Vec<String> {
        self.notes.clone()
    }
}

#[cfg(test)]
mod tests;
