// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! One SoapySDR radio as a source: made from its device arguments, set up,
//! a CF32 receive stream read by a thread into a [`Feed`]. Receive only: no
//! transmit stream is ever set up. Port of `SoapySource` in
//! `legacy/core/src/source/source_soapy.cpp`.

use crate::api::{Api, api};
use crate::feed::Feed;
use crate::ffi::{self, Range};
use crate::logic::{self, Element};
use crate::opts::Options;
use crate::stream::{Handles, bounded, read_loop};
use rusty_air_sdr_core::{Complex32, Error, GainStage, Hz, Result, Source, SourceControls};
use std::ffi::CString;
use std::sync::Arc;

/// The gain slider's top: the slider's 0..50 covers the radio's whole span.
const SLIDER_TOP: f64 = 50.0;

/// The keys under which drivers offer antenna power.
const BIAS_KEYS: [&str; 4] = ["biastee", "bias_tee", "biasT_ctrl", "biastee_rx"];

/// A SoapySDR radio as a source.
pub struct SoapySource {
    api: &'static Api,
    h: Handles,
    ch: usize,
    feed: Arc<Feed>,
    reader: Option<std::thread::JoinHandle<()>>,
    driver: String,
    rate: f64,
    rates: Vec<Range>,
    freqs: Vec<Range>,
    center: Hz,
    /// The gain elements but the amplifiers.
    elements: Vec<Element>,
    /// Their values now, in the same order.
    values: Vec<f64>,
    amp: Option<Element>,
    amp_on: bool,
    has_agc: bool,
    agc: bool,
    bias_key: Option<String>,
    bias: bool,
    has_ppm: bool,
    /// The FM and DAB notches the module offers (`notch::NOTCH_KEYS`), on or off now.
    notch: [Option<bool>; 2],
    notes: Vec<String>,
}

// SAFETY: the pointers are used by the owning thread and the reader only
unsafe impl Send for SoapySource {}

mod notch;

fn cstr(s: &str) -> Result<CString> {
    CString::new(s).map_err(|_| Error::Format(format!("SoapySDR: argument {s:?} holds a NUL")))
}

impl SoapySource {
    pub fn open(o: &Options, want_rate: f64) -> Result<SoapySource> {
        let Some(api) = api() else {
            return Err(Error::Unsupported(crate::INSTALL_HINT.into()));
        };
        let a = cstr(&o.dev_args)?;
        // SAFETY: makes the device from a NUL-terminated argument text
        let dev = unsafe { (api.make)(a.as_ptr()) };
        if dev.is_null() {
            let e = api.last_error();
            let hint = logic::busy_hint(&e).map_or(String::new(), |h| format!(" ({h})"));
            return Err(Error::Device(format!(
                "SoapySDR: cannot open {}: {e}{hint}",
                o.dev_args
            )));
        }
        let mut s = SoapySource {
            api,
            h: Handles {
                dev,
                stream: std::ptr::null_mut(),
            },
            ch: o.channel,
            feed: Arc::new(Feed::new(String::new(), 1 << 22)),
            reader: None,
            driver: api.driver_key(dev),
            rate: 0.0,
            rates: Vec::new(),
            freqs: Vec::new(),
            center: o.center.unwrap_or(100e6),
            elements: Vec::new(),
            values: Vec::new(),
            amp: None,
            amp_on: false,
            has_agc: false,
            agc: false,
            bias_key: None,
            bias: false,
            has_ppm: false,
            notch: [None; 2],
            notes: Vec::new(),
        };
        // from here on, Drop unmakes the device on every error
        s.feed = Arc::new(Feed::new(format!("SoapySDR {}", s.driver), 1 << 22));
        s.setup(o, o.rate.unwrap_or(want_rate))?;
        s.start()?;
        Ok(s)
    }

    fn setup(&mut self, o: &Options, want: f64) -> Result<()> {
        let (api, dev, ch) = (self.api, self.h.dev, self.ch);
        // SAFETY: plain calls on the open device, here and below
        let n = unsafe { (api.num_channels)(dev, ffi::RX) };
        if n == 0 {
            return Err(Error::Unsupported(format!(
                "SoapySDR {}: this radio has no receive channel",
                self.driver
            )));
        }
        if ch >= n {
            return Err(Error::Format(format!(
                "SoapySDR: channel={ch}, but the radio has {n} receive channel(s)"
            )));
        }
        if let Some(ant) = &o.antenna {
            let c = cstr(ant)?;
            if unsafe { (api.set_antenna)(dev, ffi::RX, ch, c.as_ptr()) } != 0 {
                let names = api.antennas(dev, ch).join(", ");
                return Err(Error::Format(format!(
                    "SoapySDR: the radio has no antenna {ant} (it has {names}): {}",
                    api.last_error()
                )));
            }
        }
        self.rates = api.ranges(api.rate_ranges, dev, ch);
        let r = logic::choose_rate(&self.rates, want);
        if unsafe { (api.set_rate)(dev, ffi::RX, ch, r) } != 0 {
            return Err(Error::Device(format!(
                "SoapySDR: the radio refused {:.3} Msps: {}",
                r / 1e6,
                api.last_error()
            )));
        }
        let got = unsafe { (api.get_rate)(dev, ffi::RX, ch) };
        self.rate = if got > 0.0 { got } else { r };
        if (self.rate - want).abs() > 1.0 {
            self.notes.push(format!(
                "this radio does not offer {:.3} Msps; {:.3} Msps is used",
                want / 1e6,
                self.rate / 1e6
            ));
        }
        let bws = api.ranges(api.bw_ranges, dev, ch);
        if let Some(bw) = o.bw.or_else(|| logic::choose_bandwidth(&bws, self.rate)) {
            let _ = unsafe { (api.set_bw)(dev, ffi::RX, ch, bw) };
        }
        if unsafe { (api.has_dc_mode)(dev, ffi::RX, ch) } {
            let _ = unsafe { (api.set_dc_mode)(dev, ffi::RX, ch, true) };
        }
        self.freqs = api.ranges(api.freq_ranges, dev, ch);
        self.read_gains(o.amp);
        self.has_agc = unsafe { (api.has_gain_mode)(dev, ffi::RX, ch) };
        self.apply_overall(o.gain_db.map(|g| g as f32))?;
        let f = self.center;
        self.tune(f)?;
        self.has_ppm = unsafe { (api.has_ppm)(dev, ffi::RX, ch) };
        if self.has_ppm && o.ppm != 0.0 {
            let _ = unsafe { (api.set_ppm)(dev, ffi::RX, ch, o.ppm) };
        }
        self.bias_key = BIAS_KEYS
            .iter()
            .find(|k| !api.read_setting(dev, k).is_empty())
            .map(|k| (*k).to_owned());
        if o.bias {
            self.set_bias(true)?;
        }
        self.read_notches();
        Ok(())
    }

    /// The gain elements; an amplifier is set off, or on only when the
    /// arguments say `amp=on`.
    fn read_gains(&mut self, amp_on: bool) {
        let (api, dev, ch) = (self.api, self.h.dev, self.ch);
        for name in api.gains(dev, ch) {
            let Ok(c) = CString::new(name.as_str()) else {
                continue;
            };
            // SAFETY: a plain call on the open device
            let range = unsafe { (api.gain_elem_range)(dev, ffi::RX, ch, c.as_ptr()) };
            let e = Element { name, range };
            if logic::is_amp(&e.name) {
                if self.amp.is_none() {
                    self.amp = Some(e);
                }
            } else if range.maximum > range.minimum {
                self.elements.push(e);
            }
        }
        if self.amp.is_some() {
            // the radio may keep the amp on from another program: set it as asked
            if let Err(e) = self.set_amp_elem(amp_on) {
                log::warn!("{e}");
            }
        }
    }

    fn set_elem(&self, name: &str, v: f64) -> Result<()> {
        let c = cstr(name)?;
        // SAFETY: a plain call on the open device
        if unsafe { (self.api.set_gain_elem)(self.h.dev, ffi::RX, self.ch, c.as_ptr(), v) } != 0 {
            return Err(Error::Device(format!(
                "SoapySDR: the radio refused gain {name} = {v}: {}",
                self.api.last_error()
            )));
        }
        Ok(())
    }

    fn set_amp_elem(&mut self, on: bool) -> Result<()> {
        let Some(e) = self.amp.clone() else {
            return Err(Error::Unsupported("RF amplifier".into()));
        };
        self.set_elem(&e.name, if on { e.range.maximum } else { e.range.minimum })?;
        self.amp_on = on;
        Ok(())
    }

    fn set_agc(&mut self, on: bool) {
        if self.has_agc {
            // SAFETY: a plain call on the open device
            let _ = unsafe { (self.api.set_gain_mode)(self.h.dev, ffi::RX, self.ch, on) };
        }
        self.agc = on && self.has_agc;
    }

    /// The overall gain spread over the elements (amplifiers left alone);
    /// None = the radio's own AGC when it has one, else 60 % of the span.
    fn apply_overall(&mut self, db: Option<f32>) -> Result<()> {
        if db.is_none() && self.has_agc {
            self.set_agc(true);
            return Ok(());
        }
        self.set_agc(false);
        let t = db.map_or(0.6, |d| (f64::from(d) / SLIDER_TOP).clamp(0.0, 1.0));
        if self.elements.is_empty() {
            // SAFETY: a plain call on the open device
            let g = unsafe { (self.api.gain_range)(self.h.dev, ffi::RX, self.ch) };
            if g.maximum > g.minimum && self.amp.is_none() {
                // SAFETY: as above
                let _ = unsafe {
                    (self.api.set_gain)(
                        self.h.dev,
                        ffi::RX,
                        self.ch,
                        g.minimum + t * (g.maximum - g.minimum),
                    )
                };
            }
            return Ok(());
        }
        let split = logic::split(&self.elements, t * logic::overall_span(&self.elements));
        self.values.clear();
        for (name, v) in split {
            self.set_elem(&name, v)?;
            self.values.push(v);
        }
        Ok(())
    }

    fn tune(&mut self, f: Hz) -> Result<Hz> {
        if !self.freqs.is_empty()
            && !self
                .freqs
                .iter()
                .any(|r| (r.minimum..=r.maximum).contains(&f))
        {
            let lo = self
                .freqs
                .iter()
                .map(|r| r.minimum)
                .fold(f64::MAX, f64::min);
            let hi = self.freqs.iter().map(|r| r.maximum).fold(0.0, f64::max);
            return Err(Error::Unsupported(format!(
                "SoapySDR {}: this radio tunes {:.3} to {:.3} MHz",
                self.driver,
                lo / 1e6,
                hi / 1e6
            )));
        }
        let none = ffi::Kwargs::empty();
        // SAFETY: a plain call on the open device; the empty arguments live past it
        if unsafe { (self.api.set_freq)(self.h.dev, ffi::RX, self.ch, f, &none) } != 0 {
            return Err(Error::Device(format!(
                "SoapySDR: the radio did not tune to {:.6} MHz: {}",
                f / 1e6,
                self.api.last_error()
            )));
        }
        // SAFETY: as above
        let got = unsafe { (self.api.get_freq)(self.h.dev, ffi::RX, self.ch) };
        self.center = if got > 0.0 { got } else { f };
        Ok(self.center)
    }

    fn set_bias(&mut self, on: bool) -> Result<()> {
        let Some(k) = self.bias_key.clone() else {
            return Err(Error::Unsupported("antenna power on this radio".into()));
        };
        let (kc, vc) = (cstr(&k)?, cstr(if on { "true" } else { "false" })?);
        // SAFETY: a plain call on the open device
        if unsafe { (self.api.write_setting)(self.h.dev, kc.as_ptr(), vc.as_ptr()) } != 0 {
            return Err(Error::Device(format!(
                "SoapySDR: antenna power: {}",
                self.api.last_error()
            )));
        }
        self.bias = on;
        Ok(())
    }

    fn start(&mut self) -> Result<()> {
        let (api, dev) = (self.api, self.h.dev);
        let fmt = cstr("CF32")?;
        let chans = [self.ch];
        let none = ffi::Kwargs::empty();
        // SAFETY: sets up a receive stream of one channel; the arguments
        // live past the call
        let stream =
            unsafe { (api.setup_stream)(dev, ffi::RX, fmt.as_ptr(), chans.as_ptr(), 1, &none) };
        if stream.is_null() {
            return Err(Error::Device(format!(
                "SoapySDR: the radio did not set up its receive stream: {}",
                api.last_error()
            )));
        }
        self.h.stream = stream;
        // SAFETY: a plain call on the stream just set up
        let e = unsafe { (api.activate)(dev, stream, 0, 0, 0) };
        if e != 0 {
            return Err(Error::Device(format!(
                "SoapySDR: the radio did not start: {}",
                api.err(e)
            )));
        }
        let (feed, h) = (Arc::clone(&self.feed), self.h);
        let t = std::thread::Builder::new()
            .name("rusty-air-sdr-soapy".into())
            .spawn(move || read_loop(api, h, &feed))?;
        self.reader = Some(t);
        Ok(())
    }
}

impl Drop for SoapySource {
    fn drop(&mut self) {
        self.feed.request_stop();
        if let Some(t) = self.reader.take() {
            let done = bounded(3, move || {
                let _ = t.join();
            });
            if !done {
                // the reader still holds the stream: leave the radio open
                log::warn!("SoapySDR: the stream did not stop within 3 s; the radio is left open");
                return;
            }
        }
        if self.bias {
            let _ = self.set_bias(false);
        }
        if self.amp_on {
            let _ = self.set_amp_elem(false);
        }
        let (api, h) = (self.api, self.h);
        let closed = bounded(4, move || {
            let h = h;
            // SAFETY: the reader has stopped; the stream and device are
            // closed once, here
            unsafe {
                if !h.stream.is_null() {
                    (api.deactivate)(h.dev, h.stream, 0, 0);
                    (api.close_stream)(h.dev, h.stream);
                }
                (api.unmake)(h.dev);
            }
        });
        if !closed {
            log::warn!("SoapySDR: the radio's driver did not close within 4 s");
        }
    }
}

impl Source for SoapySource {
    fn sample_rate(&self) -> f64 {
        self.rate
    }

    fn center_frequency(&self) -> Hz {
        self.center
    }

    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        self.tune(f)
    }

    /// 0..50 covers the radio's span; None = its AGC.
    fn set_gain(&mut self, db: Option<f32>) -> Result<()> {
        self.apply_overall(db)
    }

    fn gain_stages(&self) -> Vec<GainStage> {
        if self.elements.len() < 2 || self.agc {
            return Vec::new();
        }
        self.elements
            .iter()
            .zip(&self.values)
            .map(|(e, v)| {
                let r = e.range;
                let step = if r.step > 0.0 { r.step } else { 0.5 };
                GainStage::new(
                    &format!("soapy.{}", e.name),
                    &logic::stage_label(&e.name),
                    (r.minimum as f32, r.maximum as f32),
                    step as f32,
                    "dB",
                    *v as f32,
                )
            })
            .collect()
    }

    fn set_gain_stage(&mut self, key: &str, value: f32) -> Result<()> {
        let st = self.gain_stages();
        let (Some(i), Some(s)) = (
            self.elements
                .iter()
                .position(|e| format!("soapy.{}", e.name) == key),
            st.iter().find(|s| s.key == key),
        ) else {
            return Err(Error::Unsupported(format!("SoapySDR: gain stage {key}")));
        };
        let v = f64::from(s.snap(value));
        let name = self.elements[i].name.clone();
        self.set_elem(&name, v)?;
        self.values[i] = v;
        Ok(())
    }

    fn controls(&self) -> SourceControls {
        SourceControls {
            bias_tee: self.bias_key.is_some(),
            ppm: self.has_ppm,
            amp: self.amp.is_some(),
            amp_on: self.amp_on,
            fm_notch: self.notch[0].is_some(),
            dab_notch: self.notch[1].is_some(),
            ..Default::default()
        }
    }

    fn set_bias_tee(&mut self, on: bool) -> Result<()> {
        self.set_bias(on)
    }

    fn apply_radio_settings(&mut self, r: &rusty_air_sdr_core::RadioSettings) -> Result<()> {
        self.set_notches([r.fm_notch, r.dab_notch])
    }

    /// User choice while open, switched off on release.
    fn set_amp(&mut self, on: bool) -> Result<()> {
        self.set_amp_elem(on)
    }

    fn set_ppm(&mut self, ppm: f64) -> Result<()> {
        // SAFETY: a plain call on the open device
        if !self.has_ppm || unsafe { (self.api.set_ppm)(self.h.dev, ffi::RX, self.ch, ppm) } != 0 {
            return Err(Error::Unsupported("frequency correction".into()));
        }
        Ok(())
    }

    fn sample_rates(&self) -> Vec<f64> {
        if self.rates.iter().any(|r| r.maximum > r.minimum) {
            return Vec::new();
        }
        self.rates.iter().map(|r| r.minimum).collect()
    }

    fn read(&mut self, out: &mut [Complex32]) -> Result<usize> {
        self.feed.read(out)
    }

    fn is_realtime(&self) -> bool {
        true
    }

    fn describe(&self) -> String {
        self.feed.describe(&format!("{:.3} Msps", self.rate / 1e6))
    }

    fn notes(&self) -> Vec<String> {
        self.notes.clone()
    }
}
