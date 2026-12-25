// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Gains, the `Source` methods and the stop.

use super::*;

impl LimeSource {
    /// The overall gain through `LMS_SetGaindB`, then the stage codes it chose.
    pub(super) fn apply_gain(&mut self) -> Result<()> {
        // SAFETY: a plain call on the open radio
        if unsafe { (self.api.set_gain_db)(self.dev, false, 0, gain::overall(self.gain_db)) } != 0 {
            return Err(self.fail("the gain was refused"));
        }
        self.stages = self.read_stages();
        Ok(())
    }

    fn param_fns(&self) -> Option<(ffi::FnReadParam, ffi::FnWriteParam)> {
        self.api.read_param.zip(self.api.write_param)
    }

    /// Channel A of the chip for the register fields that follow.
    fn select_channel_a(&self) -> bool {
        let Some((_, w)) = self.param_fns() else {
            return false;
        };
        // SAFETY: a plain call on the open radio
        unsafe { w(self.dev, ffi::mac(), 1) == 0 }
    }

    fn read_stages(&self) -> Option<(u16, u16, u16)> {
        let (r, _) = self.param_fns()?;
        if !self.select_channel_a() {
            return None;
        }
        let mut v = [0u16; 3];
        for (p, out) in [ffi::g_lna_rfe(), ffi::g_tia_rfe(), ffi::g_pga_rbb()].into_iter().zip(v.iter_mut()) {
            // SAFETY: writes one u16
            if unsafe { r(self.dev, p, out) } != 0 {
                return None;
            }
        }
        Some((v[0], v[1], v[2]))
    }

    fn write_stage(&mut self, key: &str, value: f32) -> Result<()> {
        let Some((_, w)) = self.param_fns() else {
            return Err(Error::Unsupported("this LimeSuite cannot set the gain stages one by one".into()));
        };
        let (mut lna, mut tia, mut pga) = self.stages.unwrap_or((15, 3, 11));
        let writes: Vec<(ffi::Param, u16)> = match key {
            "lime.lna" => {
                lna = gain::lna_code(value);
                vec![(ffi::g_lna_rfe(), lna)]
            }
            "lime.tia" => {
                tia = gain::tia_code(value);
                vec![(ffi::g_tia_rfe(), tia)]
            }
            "lime.pga" => {
                pga = gain::pga_code(value);
                let (rcc, c) = gain::pga_compensation(pga);
                vec![(ffi::g_pga_rbb(), pga), (ffi::rcc_ctl_pga_rbb(), rcc), (ffi::c_ctl_pga_rbb(), c)]
            }
            _ => return Err(Error::Unsupported(format!("LimeSDR: gain stage {key}"))),
        };
        if !self.select_channel_a() {
            return Err(self.fail("cannot select the receive channel"));
        }
        for (p, v) in writes {
            // SAFETY: a plain call on the open radio
            if unsafe { w(self.dev, p, v) } != 0 {
                return Err(self.fail("the gain stage was refused"));
            }
        }
        self.stages = Some((lna, tia, pga));
        self.gain_db = f64::from(gain::lna_db(lna) + gain::tia_db(tia) + gain::pga_db(pga));
        Ok(())
    }
}

impl Drop for LimeSource {
    fn drop(&mut self) {
        self.stop_reader();
        if self.dev.is_null() {
            return;
        }
        // SAFETY: plain calls on the open radio; the reader is stopped
        unsafe {
            if self.streaming {
                (self.api.stop_stream)(&mut *self.stream);
                (self.api.destroy_stream)(self.dev, &mut *self.stream);
            }
            (self.api.close)(self.dev);
        }
        self.dev = std::ptr::null_mut();
    }
}

impl Source for LimeSource {
    fn sample_rate(&self) -> f64 {
        self.rate
    }

    fn center_frequency(&self) -> Hz {
        self.center
    }

    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        if !(f > 0.0 && f < 4e9) {
            return Err(Error::Unsupported("a LimeSDR tunes up to 3.8 GHz".into()));
        }
        self.tune(f)?;
        Ok(f)
    }

    fn gain_control(&self) -> Option<rusty_air_sdr_core::GainControl> {
        let value = gain::overall(self.gain_db) as f32;
        Some(rusty_air_sdr_core::GainControl {
            auto: false,
            ..rusty_air_sdr_core::GainControl::db(0.0, gain::MAX_DB as f32, 1.0, Some(value))
        })
    }

    /// dB, 0..73, split by LimeSuite over LNA, TIA and PGA; None = 40 dB
    /// (the LimeSDR has no AGC of its own).
    fn set_gain(&mut self, db: Option<f32>) -> Result<()> {
        let before = self.gain_db;
        self.gain_db = db.map_or(gain::DEFAULT_DB, f64::from);
        self.apply_gain().inspect_err(|_| self.gain_db = before)
    }

    fn gain_stages(&self) -> Vec<GainStage> {
        let Some((lna, tia, pga)) = self.stages.filter(|_| self.param_fns().is_some()) else {
            return Vec::new();
        };
        vec![
            GainStage::new("lime.lna", "LNA", (0.0, 30.0), 1.0, "dB", gain::lna_db(lna)),
            GainStage::new("lime.tia", "TIA", (0.0, 12.0), 3.0, "dB", gain::tia_db(tia)),
            GainStage::new("lime.pga", "PGA", (-12.0, 19.0), 1.0, "dB", gain::pga_db(pga)),
        ]
    }

    fn set_gain_stage(&mut self, key: &str, value: f32) -> Result<()> {
        self.write_stage(key, value)
    }

    fn controls(&self) -> SourceControls {
        SourceControls { ppm: true, ..Default::default() }
    }

    /// LimeSuite has no correction in ppm: the LO is asked for the corrected frequency.
    fn set_ppm(&mut self, ppm: f64) -> Result<()> {
        self.ppm = ppm;
        self.tune(self.center)
    }

    fn sample_rates(&self) -> Vec<f64> {
        if self.board.mini { board::MINI_RATES.to_vec() } else { Vec::new() }
    }

    fn read(&mut self, out: &mut [Complex32]) -> Result<usize> {
        self.feed.read(out)
    }

    fn is_realtime(&self) -> bool {
        true
    }

    fn describe(&self) -> String {
        let lib = if self.api.ng { "LimeSuiteNG" } else { "LimeSuite" };
        self.feed.describe(&format!("{:.3} Msps, {lib}", self.rate / 1e6))
    }

    fn notes(&self) -> Vec<String> {
        self.notes.clone()
    }
}
