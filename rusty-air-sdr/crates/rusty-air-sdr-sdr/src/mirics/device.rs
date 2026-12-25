// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;

/// The ids this driver lists and opens (the RSP1B only with `experimental=on`).
pub fn ids() -> Vec<(u16, u16)> {
    MODELS.iter().filter(|m| m.3 != Flavour::Rsp1b).map(|m| (m.0, m.1)).collect()
}

/// The name of an SDRplay product id that this driver cannot run.
pub fn unsupported_name(vid: u16, pid: u16) -> Option<&'static str> {
    if vid != SDRPLAY_VID || ids().contains(&(vid, pid)) {
        return None;
    }
    Some(
        UNSUPPORTED_SDRPLAY
            .iter()
            .find(|m| m.0 == pid)
            .map_or("SDRplay radio of an unknown model", |m| m.1),
    )
}

/// The connected SDRplay radios that this driver cannot run.
pub fn unsupported_sdrplay() -> Vec<&'static str> {
    rusty_air_sdr_source::usbhost::list()
        .unwrap_or_default()
        .iter()
        .filter_map(|d| unsupported_name(d.vendor_id, d.product_id))
        .collect()
}

/// What to tell the owner of such a radio.
pub fn unsupported_note(name: &str) -> String {
    format!(
        "{name} is connected, but the built-in Mirics driver runs only the SDRplay RSP1 and its clones. {}",
        crate::sdrplay::problem().unwrap_or_else(|| crate::sdrplay::INSTALL_HINT.to_owned())
    )
}

pub(super) const fn w(reg: u8, value: u32) -> Write {
    Write { reg, value }
}

/// wValue and wIndex of a register write.
pub fn write_setup(x: Write) -> (u16, u16) {
    (
        (((x.value & 0xff) << 8) | u32::from(x.reg)) as u16,
        ((x.value >> 8) & 0xffff) as u16,
    )
}

pub(super) fn finfo(f: Format) -> (Format, &'static str, usize, f64, u32, u32) {
    FORMATS[f as usize]
}

/// The user's format when the rate fits it, else the finest that carries the rate.
pub fn format_for(rate: f64, wish: &str) -> Format {
    let fits = |m: f64| rate <= m * (1.0 + 1e-9);
    FORMATS
        .iter()
        .find(|x| x.1 == wish && fits(x.3))
        .or_else(|| FORMATS.iter().find(|x| fits(x.3)))
        .map_or(Format::S8, |x| x.0)
}

pub fn rate_regs(rate: f64, f: Format) -> RateRegs {
    let rate = rate.clamp(MIN_RATE, MAX_RATE).round() as u64;
    let div = (4..=14u64)
        .step_by(2)
        .find(|d| rate * d * 12 >= 202_000_000)
        .unwrap_or(14);
    let vco = rate * div * 12;
    const REF: u64 = 48_000_000;
    let n = (vco / REF) as u32;
    let frac21 = ((0x20_0000 * (vco % REF)) / REF) as u32;
    RateRegs {
        reg4: frac21 & 0xfffff,
        reg3: 3
            | ((div / 2 - 1) as u32 & 7) << 2
            | ((frac21 >> 20) & 1) << 7
            | (n & 0xf) << 8
            | (finfo(f).5 & 0xf) << 12
            | 1 << 16,
        rate_hz: (f64::from(n) + f64::from(frac21) / 2_097_152.0) * REF as f64
            / (div as f64 * 12.0),
    }
}

pub(super) fn band_for(hz: f64, fl: Flavour) -> BandPlan {
    let plan = if fl == Flavour::Rsp1 { &RSP1 } else { &GENERIC };
    *plan
        .iter()
        .rev()
        .find(|b| hz >= b.0 * 1e6)
        .unwrap_or(&plan[0])
}

/// The user's width when it is one of them, else the widest not wider than the rate.
pub fn filter_for(rate: f64, wish: u32) -> u32 {
    if FILTERS.contains(&wish) {
        return wish;
    }
    FILTERS
        .iter()
        .copied()
        .rfind(|&x| f64::from(x) <= rate * (1.0 + 1e-9))
        .unwrap_or(FILTERS[0])
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

pub fn tune_regs(hz: f64, filter: u32, fl: Flavour) -> TuneRegs {
    const SYNTH: u64 = 96_000_000;
    let r = super::rsp1b::row_for(hz, fl);
    let (band, mode, lo_div, up, gpio) = (r.band, r.mode, r.lo_div, r.up, r.gpio);
    // high side 120 MHz first IF, or low side 6 or 7 x 24 MHz (RSP1B 255-420 MHz)
    let (offset, xsel): (i64, u32) = match (r.if1_low, up) {
        (0, true) => (120_000_000, 2),
        (0, false) => (0, 2),
        (k, _) => (-24_000_000 * i64::from(k), 7 - u32::from(k)),
    };
    let vco = (hz.max(0.0).round() as i64 + offset).max(0) as u64 * lo_div;
    let rem = vco % SYNTH;
    let n = (vco / SYNTH) as u32;
    let mut thresh = SYNTH / lo_div;
    let g = gcd(thresh, rem / lo_div);
    if let Some(t) = thresh.checked_div(g) {
        thresh = t;
    }
    let a = thresh.div_ceil(4095);
    let thresh = ((thresh + a / 2) / a).max(1);
    let units = rem * thresh * 4096 / SYNTH;
    let (frac, afc) = ((units >> 12) as u32, (units & 4095) as u32);
    let bw = FILTERS
        .iter()
        .position(|&x| x == filter_for(1e12, filter))
        .unwrap_or(7) as u32;
    let mut reg0 = mode << 4;
    if band == Band::Am {
        reg0 |= u32::from(up) << 9 | 1 << 11;
    }
    reg0 |= 1 << 10 | 3 << 12 | (bw & 7) << 14 | xsel << 17;
    let reg5 = 5 | (thresh as u32 & 0xfff) << 4 | 0x28 << 16;
    let reg2 = 2 | (frac & 0xfff) << 4 | (n & 0x3f) << 16;
    let reg3 = 3 | (afc & 0xfff) << 4;
    TuneRegs {
        writes: vec![
            w(8, gpio),
            w(9, 0x0e),
            w(9, reg3),
            w(9, reg0),
            w(9, reg5),
            w(9, reg2),
        ],
        tuned_hz: SYNTH as f64 * (f64::from(n) + units as f64 / (thresh as f64 * 4096.0))
            / lo_div as f64
            - offset as f64,
        band,
        xsel,
        expander: r.expander,
        reg0,
    }
}

/// The stages for an overall gain; `lna` / `mixer`: "auto", "on" or "off".
pub fn gain_for(total: f64, lna: &str, mixer: &str) -> Gain {
    let g = total.clamp(0.0, MAX_GAIN_DB).round() as i32;
    let (la, ma) = (lna != "on" && lna != "off", mixer != "on" && mixer != "off");
    let (l, m) = match (la, ma) {
        (true, true) => (g >= 43, g >= 19),
        (true, false) => {
            let m = mixer == "on";
            (g - if m { 19 } else { 0 } >= 24, m)
        }
        (false, true) => {
            let l = lna == "on";
            (l, g - if l { 24 } else { 0 } >= 19)
        }
        (false, false) => (lna == "on", mixer == "on"),
    };
    Gain {
        lna: l,
        mixer: m,
        if_db: (g - if l { 24 } else { 0 } - if m { 19 } else { 0 }).clamp(0, 59),
    }
}

pub fn gain_regs(g: Gain, band: Band) -> [Write; 2] {
    let mut r1 = 1 | ((59 - g.if_db.clamp(0, 59)) as u32) << 4;
    if band == Band::Am {
        r1 |= if g.lna { 0 } else { 3 } << 10;
    } else {
        r1 |= u32::from(!g.lna) << 13;
    }
    r1 |= u32::from(!g.mixer) << 12 | 2 << 14;
    [w(9, r1), super::rsp1b::dc_word(2)]
}

impl Config {
    pub fn from_args(a: &Args, rate: f64, flavour: Flavour) -> Result<Config> {
        let r = a.num_or("rate", rate)?.clamp(MIN_RATE, MAX_RATE);
        let flavour = match a.str_or("frontend", "") {
            "rsp1" => Flavour::Rsp1,
            "rsp1b" => Flavour::Rsp1b,
            "generic" => Flavour::Generic,
            _ => flavour,
        };
        Ok(Config {
            rate: r,
            format: format_for(r, a.str_or("format", "auto")),
            filter: a.num_or("bbfilter", 0.0)? as u32,
            gain: a.num_or("gain", 40.0)?,
            lna: a.str_or("lna", "auto").to_owned(),
            mixer: a.str_or("mixer", "auto").to_owned(),
            flavour,
            ppm: a.num_or("ppm", 0.0)?,
            center: a.num_or("freq", 100e6)?,
            fe: super::rsp1b::FrontEnd::from_args(a)?,
        })
    }
}

fn send(c: &mut dyn Control, x: Write, what: &str) -> Result<()> {
    let (v, i) = write_setup(x);
    c.vendor_out(REQ_WRITE_REG, v, i, &[]).map_err(|e| {
        Error::Device(format!(
            "Mirics: could not write the {what} registers: {e}"
        ))
    })
}

impl MiricsSource {
    pub fn open(args: &Args, rate: f64) -> Result<MiricsSource> {
        let mut wanted = ids();
        if args.flag_or("experimental", false)? {
            wanted.push((SDRPLAY_VID, 0x3050));
        }
        let found = crate::usb::find(&wanted);
        if (found.is_empty() || args.get("unsupported").is_some())
            && let Some(name) = unsupported_sdrplay().first()
        {
            return Err(Error::Unsupported(unsupported_note(name)));
        }
        let f = crate::usb::pick(
            &found,
            args.get("serial"),
            args.num_or("index", 0.0)? as usize,
            "Mirics MSi2500",
        )?;
        let (_, _, model, flavour) = MODELS
            .iter()
            .find(|m| m.0 == f.vid && m.1 == f.pid)
            .copied()
            .unwrap_or(MODELS[0]);
        let cfg = Config::from_args(args, rate, flavour)?;
        let dev = UsbDev::open(f, 0, model)?;
        let mut ctl = dev.clone();
        // the radio may still stream for a program that ended without stopping it
        let _ = ctl.vendor_out(REQ_STOP, 0, 0, &[]);
        dev.set_alt(0)?;
        dev.set_alt(ALT_BULK)?;
        let stream = dev.bulk_in(ENDPOINT, 32, 16_384)?;
        Self::start(Box::new(ctl), stream, model.to_owned(), cfg)
    }

    pub fn start(
        mut ctl: Box<dyn Control>,
        stream: Box<dyn feed::ByteStream>,
        name: String,
        cfg: Config,
    ) -> Result<MiricsSource> {
        let c = ctl.as_mut();
        send(c, ADC_STOP, "stop")?;
        for x in INIT_REGS {
            // an expander board keeps register 8 at its own word: MISO an
            // input, the expander's chip select high
            let x = match (cfg.flavour, x.reg) {
                (Flavour::Rsp1b, 8) => w(8, super::rsp1b::GPIO),
                _ => x,
            };
            send(c, x, "start")?;
        }
        let rr = rate_regs(cfg.rate, cfg.format);
        send(c, w(7, finfo(cfg.format).4), "sample rate")?;
        send(c, w(4, rr.reg4), "sample rate")?;
        send(c, w(3, rr.reg3), "sample rate")?;
        let feed = Feed::new(name, (rr.rate_hz / 2.0) as usize);
        let f2 = Arc::clone(&feed);
        let mut unp = Unpacker::new(cfg.format);
        let conv: feed::Converter = Box::new(move |b: &[u8], o: &mut Vec<Complex32>| {
            let before = unp.lost;
            unp.feed(b, o);
            if unp.lost > before {
                f2.lost.fetch_add(unp.lost - before, Ordering::Relaxed);
            }
        });
        let reader = Reader::bytes(feed, "rusty-air-sdr-mirics", stream, conv, Duration::from_secs(3))?;
        let mut s = MiricsSource {
            ctl,
            reader,
            rate: rr.rate_hz,
            center: cfg.center,
            fe: cfg.fe.clone(),
            cfg,
            stages: None,
        };
        if s.cfg.flavour == Flavour::Rsp1b {
            s.learn_filter_cal();
        }
        s.program()?;
        s.ctl.vendor_out(REQ_START, 0, 0, &[]).map_err(|e| {
            Error::Device(format!(
                "Mirics: could not start the samples: {e}"
            ))
        })?;
        Ok(s)
    }

    /// The tuner and the gain for `self.center`.
    pub(super) fn program(&mut self) -> Result<()> {
        let gain = self.gain();
        let c = self.ctl.as_mut();
        let filt = filter_for(self.rate, self.cfg.filter);
        let hz = crate::hackrf::ppm_corrected(self.center, self.cfg.ppm).max(0.0);
        let t = tune_regs(hz, filt, self.cfg.flavour);
        let rsp1b = self.cfg.flavour == Flavour::Rsp1b;
        // the front end first, settled before the tuner calibrates
        let word = self.fe.word(t.expander);
        if rsp1b && super::rsp1b::send_word(c, &mut self.fe, word)? {
            std::thread::sleep(Duration::from_micros(200));
        }
        for x in t.writes {
            send(c, x, "tuning")?;
        }
        if rsp1b {
            let hold = super::rsp1b::filter_hold(t.xsel != 2, self.fe.filter_cal);
            send(c, hold, "tuning")?;
        }
        // the gain follows every retune: the band decides what the LNA bit means
        let [g1, _] = gain_regs(gain, t.band);
        for x in [g1, super::rsp1b::dc_word(t.xsel)] {
            send(c, x, "gain")?;
        }
        Ok(())
    }
}

impl Drop for MiricsSource {
    fn drop(&mut self) {
        let _ = self.ctl.vendor_out(REQ_STOP, 0, 0, &[]);
        if self.cfg.flavour == Flavour::Rsp1b {
            // bias-T and amplifier off when the radio is let go
            let off = self.fe.off_word();
            let _ = super::rsp1b::send_word(self.ctl.as_mut(), &mut self.fe, off);
        }
        self.reader.stop();
        let _ = send(self.ctl.as_mut(), ADC_STOP, "stop");
    }
}

impl Source for MiricsSource {
    fn sample_rate(&self) -> f64 {
        self.rate
    }

    fn center_frequency(&self) -> Hz {
        self.center
    }

    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        if !(100e3..=2e9).contains(&f) {
            return Err(Error::Unsupported(
                "the Mirics tuner covers 0.1 MHz to 2000 MHz".into(),
            ));
        }
        self.center = f;
        self.program()?;
        Ok(f)
    }

    fn gain_control(&self) -> Option<rusty_air_sdr_core::GainControl> {
        let g = self.gain();
        let total = g.if_db + i32::from(g.lna) * 24 + i32::from(g.mixer) * 19;
        Some(rusty_air_sdr_core::GainControl {
            auto: false,
            ..rusty_air_sdr_core::GainControl::db(0.0, MAX_GAIN_DB as f32, 1.0, Some(total as f32))
        })
    }

    /// dB, 0..102; None = 40 dB (the tuner has no automatic gain).
    fn set_gain(&mut self, db: Option<f32>) -> Result<()> {
        let before = (self.cfg.gain, self.stages, self.fe.att);
        self.cfg.gain = db.map_or(40.0, f64::from);
        self.stages = None;
        // the overall gain rules every stage again, the RSP1B's pad too
        self.fe.att = 0;
        self.program().inspect_err(|_| (self.cfg.gain, self.stages, self.fe.att) = before)
    }

    fn gain_stages(&self) -> Vec<GainStage> {
        self.stage_list()
    }

    fn controls(&self) -> rusty_air_sdr_core::SourceControls {
        let rsp1b = self.cfg.flavour == Flavour::Rsp1b;
        rusty_air_sdr_core::SourceControls {
            bias_tee: rsp1b,
            amp: rsp1b,
            amp_on: rsp1b && self.fe.amp,
            fm_notch: rsp1b,
            dab_notch: rsp1b,
            ppm: true,
            bits: if self.cfg.format == Format::S8 { 8 } else { 0 },
            ..Default::default()
        }
    }

    fn set_bias_tee(&mut self, on: bool) -> Result<()> {
        self.set_front(|f| f.bias = on)
    }

    /// The RSP1B's amplifier. Only the user's own switch calls this.
    fn set_amp(&mut self, on: bool) -> Result<()> {
        self.set_front(|f| f.amp = on)
    }

    /// The RSP1B's FM and DAB notches; `fmnotch=on` / `dabnotch=on` keep one on.
    fn apply_radio_settings(&mut self, s: &rusty_air_sdr_core::RadioSettings) -> Result<()> {
        if self.cfg.flavour != Flavour::Rsp1b {
            return Ok(());
        }
        let fm = s.fm_notch || self.cfg.fe.fm_notch;
        let dab = s.dab_notch || self.cfg.fe.dab_notch;
        if (self.fe.fm_notch, self.fe.dab_notch) == (fm, dab) {
            return Ok(());
        }
        self.set_front(|f| (f.fm_notch, f.dab_notch) = (fm, dab))
    }

    fn set_ppm(&mut self, ppm: f64) -> Result<()> {
        self.cfg.ppm = ppm;
        self.program()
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
        self.reader.feed.describe(&format!(
            "{:?}, {:.3} Msps",
            self.cfg.format,
            self.rate / 1e6
        ))
    }
}
