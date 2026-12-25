// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Microtelecom Perseus HF receiver through libperseus-sdr (LGPL-3.0),
//! loaded at run time. Port of `legacy/core/src/source/source_perseus.cpp`.
//! 10 kHz to 40 MHz, complex 24-bit samples at 48 kS/s to 2 MS/s from the
//! radio's down-converter. The library holds the firmware and FPGA images.
//!
//! Arguments: `index=` (the library's radio number), `atten=0|10|20|30`
//! (dB), `preamp=on`, `dither=on`, `presel=off`, `ppm=`, `rate=`, `freq=`.
//! The +10 dB preamp is only ever switched by the user (`preamp=on` or the
//! amp switch); the gain slider and automatic gain do not move it, nor the
//! attenuator.

use crate::Radio;
use crate::feed::Feed;
use crate::load;
use rusty_air_sdr_core::maker_lib::here;
use rusty_air_sdr_core::{Complex32, Error, Hz, Result, Source, SourceControls};
use std::ffi::{c_char, c_int, c_void};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

pub const MIN_HZ: f64 = 10e3;
pub const MAX_HZ: f64 = 40e6;
const DEFAULT_RATES: [f64; 10] = [48e3, 95e3, 96e3, 125e3, 192e3, 250e3, 500e3, 1e6, 1.6e6, 2e6];
/// The library suggests 6 * 1024 bytes; a multiple of one sample (6 bytes).
const BUF_BYTES: u32 = 6 * 1024 * 6;

type Descr = *mut c_void;
type Callback = unsafe extern "C" fn(*mut c_void, c_int, *mut c_void) -> c_int;

struct Api {
    _lib: libloading::Library,
    init: unsafe extern "C" fn() -> c_int,
    exit: unsafe extern "C" fn() -> c_int,
    open: unsafe extern "C" fn(c_int) -> Descr,
    close: unsafe extern "C" fn(Descr) -> c_int,
    firmware_download: unsafe extern "C" fn(Descr, *mut c_char) -> c_int,
    set_attenuator_n: unsafe extern "C" fn(Descr, c_int) -> c_int,
    set_adc: unsafe extern "C" fn(Descr, c_int, c_int) -> c_int,
    set_ddc_center_freq: unsafe extern "C" fn(Descr, f64, c_int) -> c_int,
    start_async_input: unsafe extern "C" fn(Descr, u32, Callback, *mut c_void) -> c_int,
    stop_async_input: unsafe extern "C" fn(Descr) -> c_int,
    set_sampling_rate: unsafe extern "C" fn(Descr, c_int) -> c_int,
    get_sampling_rates: unsafe extern "C" fn(Descr, *mut c_int, u32) -> c_int,
    error_str: Option<unsafe extern "C" fn() -> *const c_char>,
}

/// The library's USB handling takes turns: `perseus_init` scans the bus;
/// a rescan is exit + init, only while no radio is open here.
struct State {
    count: c_int,
    open: usize,
}

static STATE: Mutex<State> = Mutex::new(State { count: -1, open: 0 });

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

const ENV: &str = "RUSTY_AIR_SDR_PERSEUS_LIB";

fn lib_names() -> Vec<String> {
    load::names("perseus-sdr", &[".0"], &[])
}

fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| {
        let (lib, name) = load::open(ENV, &lib_names()).ok()?;
        macro_rules! req {
            ($n:literal) => {
                // SAFETY: the symbol has this signature in libperseus-sdr
                match unsafe { load::sym(&lib, $n) } {
                    Some(f) => f,
                    None => {
                        log::warn!("{name} lacks {}", String::from_utf8_lossy($n));
                        return None;
                    }
                }
            };
        }
        Some(Api {
            init: req!(b"perseus_init"),
            exit: req!(b"perseus_exit"),
            open: req!(b"perseus_open"),
            close: req!(b"perseus_close"),
            firmware_download: req!(b"perseus_firmware_download"),
            set_attenuator_n: req!(b"perseus_set_attenuator_n"),
            set_adc: req!(b"perseus_set_adc"),
            set_ddc_center_freq: req!(b"perseus_set_ddc_center_freq"),
            start_async_input: req!(b"perseus_start_async_input"),
            stop_async_input: req!(b"perseus_stop_async_input"),
            set_sampling_rate: req!(b"perseus_set_sampling_rate"),
            get_sampling_rates: req!(b"perseus_get_sampling_rates"),
            // SAFETY: as above
            error_str: unsafe { load::sym(&lib, b"perseus_errorstr") },
            _lib: lib,
        })
    })
    .as_ref()
}

impl Api {
    fn err(&self) -> String {
        let t = self.error_str.and_then(|f| {
            // SAFETY: the library returns its last error text or null
            let p = unsafe { f() };
            (!p.is_null()).then(|| unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned())
        });
        t.filter(|s| !s.is_empty()).unwrap_or_else(|| "unknown error".into())
    }
}

/// The library's radio count, rescanning when none is open here.
fn scan(a: &Api) -> c_int {
    let mut s = state();
    if s.open == 0 {
        if s.count >= 0 {
            // SAFETY: no radio is open
            unsafe { (a.exit)() };
        }
        // SAFETY: plain library call
        s.count = unsafe { (a.init)() }.clamp(0, 16);
    }
    s.count.max(0)
}

/// The Perseus radios the library sees.
pub fn list() -> Vec<Radio> {
    let Some(a) = api() else {
        return Vec::new();
    };
    let n = scan(a);
    (0..n)
        .map(|i| Radio {
            driver: "perseus",
            args: format!("index={i}"),
            name: if n > 1 { format!("Perseus {}", i + 1) } else { "Perseus".into() },
        })
        .collect()
}

pub const INSTALL_HINT: &str = here(
    BUILD_HINT,
    BUILD_HINT,
    "A Perseus runs through libperseus-sdr: put perseus-sdr.dll from Microtelecom's software next to the program, then look for radios again",
);
const BUILD_HINT: &str = "A Perseus runs through libperseus-sdr: build and install it from github.com/Microtelecom/libperseus-sdr, then look for radios again";

/// The attenuator step of `atten=` (dB): 0 = 0 dB ... 3 = 30 dB.
pub fn att_step(db: f64) -> c_int {
    (db.clamp(0.0, 30.0) / 10.0).round() as c_int
}

/// 24-bit little-endian I then Q per sample to complex, full scale 1.0.
pub fn convert(buf: &[u8], out: &mut Vec<Complex32>) {
    const K: f32 = 1.0 / 8_388_608.0;
    let v = |p: &[u8]| (i32::from_le_bytes([0, p[0], p[1], p[2]]) >> 8) as f32 * K;
    out.clear();
    out.extend(buf.chunks_exact(6).map(|s| Complex32::new(v(&s[..3]), v(&s[3..]))));
}

/// What the driver arguments ask for.
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub index: i32,
    pub atten_db: f64,
    pub preamp: bool,
    pub dither: bool,
    pub presel: bool,
    pub ppm: f64,
    pub rate: Option<f64>,
    pub center: Option<f64>,
}

impl Options {
    pub fn from_args(a: &crate::Args) -> Result<Options> {
        Ok(Options {
            index: a.num_or("index", 0.0)?.clamp(0.0, 15.0) as i32,
            atten_db: a.num_or("atten", 0.0)?,
            preamp: a.flag_or("preamp", false)?,
            dither: a.flag_or("dither", false)?,
            presel: a.flag_or("presel", true)?,
            ppm: a.num_or("ppm", 0.0)?,
            rate: a.num("rate")?,
            center: a.num("freq")?,
        })
    }
}

struct Ctx {
    feed: Arc<Feed>,
    conv: Mutex<Vec<Complex32>>,
}

unsafe extern "C" fn callback(buf: *mut c_void, bytes: c_int, extra: *mut c_void) -> c_int {
    if buf.is_null() || extra.is_null() || bytes < 6 {
        return 0;
    }
    // SAFETY: extra is the Ctx kept alive until the stream has stopped
    // (or leaked when it does not stop); buf holds `bytes` for the call
    let (c, b) = unsafe { (&*(extra as *const Ctx), std::slice::from_raw_parts(buf as *const u8, bytes as usize)) };
    let mut conv = c.conv.lock().unwrap_or_else(|e| e.into_inner());
    convert(b, &mut conv);
    c.feed.push(&conv);
    0
}

#[derive(Clone, Copy)]
struct Dev(Descr);
// SAFETY: the library's calls on one radio are made under this source's
// own &mut, and the stop/close helper thread is the only other user
unsafe impl Send for Dev {}

impl Dev {
    fn ptr(self) -> Descr {
        self.0
    }
}

pub struct PerseusSource {
    api: &'static Api,
    dev: Dev,
    ctx: Option<Arc<Ctx>>,
    feed: Arc<Feed>,
    rates: Vec<f64>,
    rate: f64,
    center: Hz,
    o: Options,
    notes: Vec<String>,
}

impl PerseusSource {
    pub fn open(o: &Options, rate: f64) -> Result<PerseusSource> {
        let Some(api) = api() else {
            return Err(Error::Unsupported(load::problem("libperseus-sdr", ENV, &lib_names(), INSTALL_HINT)));
        };
        if scan(api) <= o.index {
            return Err(Error::Device("Perseus: the radio is not connected (or has no USB access)".into()));
        }
        let mut st = state();
        // SAFETY: index is below the library's count
        let d = unsafe { (api.open)(o.index) };
        if d.is_null() {
            return Err(Error::Device(format!(
                "Perseus: cannot open the radio ({}): in use by another program, unplugged, or no USB access",
                api.err()
            )));
        }
        st.open += 1;
        drop(st);
        let mut s = PerseusSource {
            api,
            dev: Dev(d),
            ctx: None,
            feed: Arc::new(Feed::new("Perseus")),
            rates: DEFAULT_RATES.to_vec(),
            rate: 0.0,
            center: 0.0,
            o: o.clone(),
            notes: Vec::new(),
        };
        // from here on, drop closes the radio whatever fails
        // SAFETY: d is open; null asks for the library's own firmware
        let r = unsafe { (api.firmware_download)(d, std::ptr::null_mut()) };
        if r != 0 {
            return Err(Error::Device(format!("Perseus: the firmware could not be loaded ({})", api.err())));
        }
        let mut buf = [0 as c_int; 32];
        // SAFETY: buf holds 32 entries
        if unsafe { (api.get_sampling_rates)(d, buf.as_mut_ptr(), 32) } == 0 {
            let mut v: Vec<f64> = buf.iter().filter(|&&r| r > 0).map(|&r| f64::from(r)).collect();
            v.sort_by(f64::total_cmp);
            v.dedup();
            if !v.is_empty() {
                s.rates = v;
            }
        }
        let want = o.rate.unwrap_or(if rate > 0.0 { rate } else { 192e3 });
        let top = *s.rates.last().unwrap_or(&2e6);
        let pick = s.rates.iter().copied().find(|&r| r >= want * 0.999).unwrap_or(top);
        if want > top * 1.001 {
            s.notes
                .push(format!("Perseus runs at {:.1} MS/s at most ({:.3} MS/s was asked for)", top / 1e6, want / 1e6));
        }
        // SAFETY: d is open
        if unsafe { (api.set_sampling_rate)(d, pick as c_int) } != 0 {
            return Err(Error::Device(format!("Perseus: the radio does not accept {pick} S/s ({})", api.err())));
        }
        s.rate = pick;
        // SAFETY: d is open; the switches are the user's (`preamp=`, `dither=`)
        unsafe {
            (api.set_adc)(d, c_int::from(o.dither), c_int::from(o.preamp));
            (api.set_attenuator_n)(d, att_step(o.atten_db));
        }
        s.set_center_frequency(o.center.unwrap_or(7.1e6))?;
        let ctx = Arc::new(Ctx { feed: Arc::clone(&s.feed), conv: Mutex::new(Vec::new()) });
        // SAFETY: d is open; ctx outlives the stream (see drop)
        let r = unsafe { (api.start_async_input)(d, BUF_BYTES, callback, Arc::as_ptr(&ctx) as *mut c_void) };
        if r != 0 {
            return Err(Error::Device(format!("Perseus: the sample stream did not start ({})", api.err())));
        }
        s.ctx = Some(ctx);
        Ok(s)
    }
}

impl Drop for PerseusSource {
    fn drop(&mut self) {
        self.feed.stopping.store(true, Ordering::Relaxed);
        let (a, dev, ctx) = (self.api, self.dev, self.ctx.take());
        let (tx, rx) = std::sync::mpsc::channel();
        // stop and close on a helper: a radio that stops answering must not
        // hold the app; then the callback's Ctx is leaked, never freed under it
        let ok = std::thread::Builder::new()
            .name("Perseus stop".into())
            .spawn(move || {
                // SAFETY: dev is open; nothing else uses it now
                unsafe {
                    if ctx.is_some() {
                        (a.stop_async_input)(dev.ptr());
                    }
                    (a.close)(dev.ptr());
                }
                state().open -= 1;
                drop(ctx);
                let _ = tx.send(());
            })
            .is_ok();
        if ok && rx.recv_timeout(Duration::from_secs(3)).is_err() {
            log::error!("Perseus: the radio does not answer; replug it");
        }
    }
}

impl Source for PerseusSource {
    fn sample_rate(&self) -> f64 {
        self.rate
    }

    fn center_frequency(&self) -> Hz {
        self.center
    }

    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        let f = f.max(0.0);
        let hz = if self.o.ppm == 0.0 { f } else { f / (1.0 + self.o.ppm * 1e-6) };
        // SAFETY: dev is open
        if unsafe { (self.api.set_ddc_center_freq)(self.dev.0, hz, c_int::from(self.o.presel)) } != 0 {
            return Err(Error::Device(format!("Perseus: the library refused {:.6} MHz ({})", f / 1e6, self.api.err())));
        }
        self.center = f;
        Ok(f)
    }

    /// The attenuator is a setting (`atten=`): the gain slider does not move
    /// it, so the radio's relays do not click on automatic gain.
    fn gain_control(&self) -> Option<rusty_air_sdr_core::GainControl> {
        Some(rusty_air_sdr_core::GainControl::fixed())
    }

    fn set_gain(&mut self, _db: Option<f32>) -> Result<()> {
        Ok(())
    }

    fn read(&mut self, out: &mut [Complex32]) -> Result<usize> {
        self.feed.read(out)
    }

    fn is_realtime(&self) -> bool {
        true
    }

    fn describe(&self) -> String {
        self.feed.describe(&format!(
            "{:.0} kS/s, attenuator {:.0} dB, preamp {}",
            self.rate / 1e3,
            f64::from(att_step(self.o.atten_db)) * 10.0,
            if self.o.preamp { "on" } else { "off" }
        ))
    }

    fn controls(&self) -> SourceControls {
        SourceControls { ppm: true, amp: true, ..Default::default() }
    }

    /// The +10 dB preamp: only the user's own switch calls this.
    fn set_amp(&mut self, on: bool) -> Result<()> {
        // SAFETY: dev is open
        if unsafe { (self.api.set_adc)(self.dev.0, c_int::from(self.o.dither), c_int::from(on)) } != 0 {
            return Err(Error::Device(format!("Perseus: the preamp switch was refused ({})", self.api.err())));
        }
        self.o.preamp = on;
        Ok(())
    }

    fn set_ppm(&mut self, ppm: f64) -> Result<()> {
        self.o.ppm = ppm;
        self.set_center_frequency(self.center).map(|_| ())
    }

    fn sample_rates(&self) -> Vec<f64> {
        self.rates.clone()
    }

    fn notes(&self) -> Vec<String> {
        let mut v = self.notes.clone();
        if !(MIN_HZ..=MAX_HZ).contains(&self.center) {
            v.push("the Perseus is specified for 10 kHz to 40 MHz; the signal may be weak or absent".into());
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_24_bit() {
        let mut out = Vec::new();
        convert(&[0xff, 0xff, 0x7f, 0x00, 0x00, 0x80, 1, 0, 0], &mut out);
        assert_eq!(out.len(), 1);
        assert!((out[0].re - 1.0).abs() < 1e-6);
        assert!((out[0].im + 1.0).abs() < 1e-6);
    }

    #[test]
    fn attenuator_steps() {
        assert_eq!(att_step(0.0), 0);
        assert_eq!(att_step(10.0), 1);
        assert_eq!(att_step(30.0), 3);
        assert_eq!(att_step(99.0), 3);
    }
}
