// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! libairspyhf (Airspy HF+ and HF+ Discovery, BSD-3-Clause), loaded at run
//! time. The declarations follow `airspyhf.h`; the library is not shipped.
//! The library does the IQ correction, the IF shift and the fine tuning
//! itself and hands out float IQ. Only the user enables the preamp ("HF LNA").
//! Closing the handle turns it off.

use super::{IqSink, SendPtr, buf_text, candidates, close_within, open_lib};
use crate::load::sym;
use rusty_air_sdr_core::maker_lib::here;
use rusty_air_sdr_core::Complex32;
use std::ffi::{c_char, c_int, c_void};
use std::sync::{Mutex, OnceLock};

const ENV: &str = "RUSTY_AIR_SDR_LIBAIRSPYHF";

/// How to get the library.
pub const INSTALL_HINT: &str = here(
    "Install your distribution's libairspyhf1 or airspyhf package.",
    "Run: brew install airspyhf.",
    "Put airspyhf.dll and the DLLs that came with it next to the app.",
);

/// `airspyhf_device_t` (opaque).
#[repr(C)]
pub struct Dev {
    _p: [u8; 0],
}

/// `airspyhf_transfer_t`.
#[repr(C)]
pub struct Transfer {
    pub device: *mut Dev,
    pub ctx: *mut c_void,
    pub samples: *mut Complex32,
    pub sample_count: c_int,
    /// Lost since the transfer before this one.
    pub dropped_samples: u64,
}

type Callback = unsafe extern "C" fn(*mut Transfer) -> c_int;
type DevU8 = unsafe extern "C" fn(*mut Dev, u8) -> c_int;

struct Api {
    _lib: libloading::Library,
    path: String,
    list_devices: unsafe extern "C" fn(*mut u64, c_int) -> c_int,
    open: unsafe extern "C" fn(*mut *mut Dev) -> c_int,
    open_sn: unsafe extern "C" fn(*mut *mut Dev, u64) -> c_int,
    close: unsafe extern "C" fn(*mut Dev) -> c_int,
    get_samplerates: unsafe extern "C" fn(*mut Dev, *mut u32, u32) -> c_int,
    set_samplerate: unsafe extern "C" fn(*mut Dev, u32) -> c_int,
    set_freq: unsafe extern "C" fn(*mut Dev, u32) -> c_int,
    set_freq_double: Option<unsafe extern "C" fn(*mut Dev, f64) -> c_int>,
    set_calibration: Option<unsafe extern "C" fn(*mut Dev, i32) -> c_int>,
    get_calibration: Option<unsafe extern "C" fn(*mut Dev, *mut i32) -> c_int>,
    is_low_if: Option<unsafe extern "C" fn(*mut Dev) -> c_int>,
    set_hf_agc: Option<DevU8>,
    set_hf_agc_threshold: Option<DevU8>,
    set_hf_att: Option<DevU8>,
    get_att_steps: Option<unsafe extern "C" fn(*mut Dev, *mut c_void, u32) -> c_int>,
    set_hf_lna: Option<DevU8>,
    set_bias_tee: Option<unsafe extern "C" fn(*mut Dev, i8) -> c_int>,
    get_bias_tee_count: Option<unsafe extern "C" fn(*mut Dev, *mut i32) -> c_int>,
    start: unsafe extern "C" fn(*mut Dev, Callback, *mut c_void) -> c_int,
    stop: unsafe extern "C" fn(*mut Dev) -> c_int,
    is_streaming: unsafe extern "C" fn(*mut Dev) -> c_int,
    version_string_read: Option<unsafe extern "C" fn(*mut Dev, *mut c_char, u8) -> c_int>,
}

fn load() -> Result<Api, String> {
    let names = candidates("airspyhf", &[".0", ".1"], &["airspyhf.dll", "libairspyhf.dll"]);
    let (lib, path) = open_lib("libairspyhf", ENV, &names, INSTALL_HINT)?;
    let need = |n: &str| format!("{path} has no {n} (not a libairspyhf, or too old). {INSTALL_HINT}");
    macro_rules! req {
        ($n:literal) => {
            // SAFETY: the type is the declaration in airspyhf.h
            unsafe { sym(&lib, concat!($n, "\0").as_bytes()) }.ok_or_else(|| need($n))?
        };
    }
    macro_rules! opt {
        ($n:literal) => {
            // SAFETY: as req!
            unsafe { sym(&lib, concat!($n, "\0").as_bytes()) }
        };
    }
    Ok(Api {
        list_devices: req!("airspyhf_list_devices"),
        open: req!("airspyhf_open"),
        open_sn: req!("airspyhf_open_sn"),
        close: req!("airspyhf_close"),
        get_samplerates: req!("airspyhf_get_samplerates"),
        set_samplerate: req!("airspyhf_set_samplerate"),
        set_freq: req!("airspyhf_set_freq"),
        set_freq_double: opt!("airspyhf_set_freq_double"),
        set_calibration: opt!("airspyhf_set_calibration"),
        get_calibration: opt!("airspyhf_get_calibration"),
        is_low_if: opt!("airspyhf_is_low_if"),
        set_hf_agc: opt!("airspyhf_set_hf_agc"),
        set_hf_agc_threshold: opt!("airspyhf_set_hf_agc_threshold"),
        set_hf_att: opt!("airspyhf_set_hf_att"),
        get_att_steps: opt!("airspyhf_get_att_steps"),
        set_hf_lna: opt!("airspyhf_set_hf_lna"),
        set_bias_tee: opt!("airspyhf_set_bias_tee"),
        get_bias_tee_count: opt!("airspyhf_get_bias_tee_count"),
        start: req!("airspyhf_start"),
        stop: req!("airspyhf_stop"),
        is_streaming: req!("airspyhf_is_streaming"),
        version_string_read: opt!("airspyhf_version_string_read"),
        path,
        _lib: lib,
    })
}

static API: OnceLock<Result<Api, String>> = OnceLock::new();

fn api() -> Result<&'static Api, &'static str> {
    API.get_or_init(load).as_ref().map_err(String::as_str)
}

/// Why the library cannot be used, or None when it loads.
pub fn load_problem() -> Option<String> {
    api().err().map(str::to_owned)
}

/// The file the library was loaded from.
pub fn loaded_from() -> Option<&'static str> {
    api().ok().map(|a| a.path.as_str())
}

/// Listing, opening and closing go one at a time; the last list is kept
/// while a radio is open (the library does not list a radio in use).
struct Registry {
    open: usize,
    known: Vec<u64>,
}

static REG: Mutex<Registry> = Mutex::new(Registry { open: 0, known: Vec::new() });

fn reg() -> std::sync::MutexGuard<'static, Registry> {
    REG.lock().unwrap_or_else(|e| e.into_inner())
}

/// The serial numbers of the radios the library sees; empty without it.
pub fn list() -> Vec<u64> {
    let Ok(a) = api() else {
        return Vec::new();
    };
    let mut r = reg();
    if r.open > 0 {
        return r.known.clone();
    }
    let mut sn = [0u64; 16];
    // SAFETY: the buffer holds 16 serials, as told
    let n = unsafe { (a.list_devices)(sn.as_mut_ptr(), sn.len() as c_int) };
    let found: Vec<u64> = sn.iter().take(n.clamp(0, 16) as usize).copied().collect();
    r.known.clone_from(&found);
    found
}

struct Ctx {
    sink: Mutex<IqSink>,
}

unsafe extern "C" fn on_samples(t: *mut Transfer) -> c_int {
    // a panic must not cross into C
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: the library passes a valid transfer for this call
        let Some(t) = (unsafe { t.as_ref() }) else {
            return;
        };
        if t.ctx.is_null() || t.samples.is_null() || t.sample_count <= 0 {
            return;
        }
        // SAFETY: ctx is the Ctx this Device gave airspyhf_start, alive until stop returned
        let ctx = unsafe { &*(t.ctx as *const Ctx) };
        // SAFETY: sample_count pairs of f32 (airspyhf_complex_float_t = Complex32)
        let s = unsafe { std::slice::from_raw_parts(t.samples as *const Complex32, t.sample_count as usize) };
        let mut sink = ctx.sink.lock().unwrap_or_else(|e| e.into_inner());
        sink(s, t.dropped_samples);
    });
    0
}

/// An open Airspy HF+.
pub struct Device {
    dev: SendPtr<Dev>,
    api: &'static Api,
    ctx: Option<*mut Ctx>,
    bias: bool,
}

// SAFETY: libairspyhf's handle may be used from any thread, one call at a
// time (`&mut self`); the context is only touched by the library's thread
// between start and stop, and freed after stop
unsafe impl Send for Device {}

impl Device {
    /// Opens the radio with this serial number (0: the first one).
    pub fn open(serial: u64) -> Result<Device, String> {
        let api = api()?;
        let mut r = reg();
        let mut p: *mut Dev = std::ptr::null_mut();
        // SAFETY: p receives the handle
        let rc = unsafe { if serial == 0 { (api.open)(&mut p) } else { (api.open_sn)(&mut p, serial) } };
        if rc != 0 || p.is_null() {
            return Err(format!(
                "libairspyhf cannot open the Airspy HF+ (not connected, in use by another program, or no access): error {rc}"
            ));
        }
        r.open += 1;
        Ok(Device { dev: SendPtr(p), api, ctx: None, bias: false })
    }

    fn check(what: &str, rc: c_int) -> Result<(), String> {
        if rc == 0 { Ok(()) } else { Err(format!("libairspyhf: {what}: error {rc}")) }
    }

    pub fn version(&mut self) -> String {
        let Some(f) = self.api.version_string_read else {
            return String::new();
        };
        let mut b = [0 as c_char; 256];
        // SAFETY: 255 bytes offered of 256: it stays NUL-terminated
        if unsafe { f(self.dev.0, b.as_mut_ptr(), 255) } != 0 {
            return String::new();
        }
        buf_text(&b)
    }

    /// The rates the radio offers.
    pub fn samplerates(&mut self) -> Vec<u32> {
        let mut n = 0u32;
        // SAFETY: with len 0 the library writes the count into the first word
        if unsafe { (self.api.get_samplerates)(self.dev.0, &mut n, 0) } != 0 || n == 0 {
            return Vec::new();
        }
        let mut v = vec![0u32; n.min(64) as usize];
        // SAFETY: the buffer holds v.len() words, as told
        if unsafe { (self.api.get_samplerates)(self.dev.0, v.as_mut_ptr(), v.len() as u32) } != 0 {
            return Vec::new();
        }
        v.retain(|&r| r > 0);
        v
    }

    pub fn set_samplerate(&mut self, hz: u32) -> Result<(), String> {
        // SAFETY: an open handle
        Self::check(&format!("sample rate {hz}"), unsafe { (self.api.set_samplerate)(self.dev.0, hz) })
    }

    /// The rate in use has a low IF: its lowest LO is lower, and the LO is on
    /// the centre (false when the library cannot tell).
    pub fn is_low_if(&mut self) -> bool {
        // SAFETY: an open handle
        self.api.is_low_if.is_some_and(|f| unsafe { f(self.dev.0) } > 0)
    }

    /// Tunes to the Hz (the library's fine tuning when it has it).
    pub fn set_freq(&mut self, hz: f64) -> Result<(), String> {
        let hz = if hz.is_finite() { hz.clamp(0.0, 4e9) } else { 0.0 };
        // SAFETY: an open handle
        let rc = unsafe {
            match self.api.set_freq_double {
                Some(f) => f(self.dev.0, hz),
                None => (self.api.set_freq)(self.dev.0, hz.round() as u32),
            }
        };
        Self::check("set frequency", rc)
    }

    /// The calibration stored in the radio, in ppb (0 when none or unknown).
    pub fn calibration(&mut self) -> i32 {
        let Some(f) = self.api.get_calibration else {
            return 0;
        };
        let mut v = 0i32;
        // SAFETY: v receives the value
        if unsafe { f(self.dev.0, &mut v) } == 0 { v } else { 0 }
    }

    /// The frequency calibration in ppb (for this session only: never
    /// written to the radio's flash).
    pub fn set_calibration(&mut self, ppb: i32) -> Result<(), String> {
        let Some(f) = self.api.set_calibration else {
            return if ppb == 0 { Ok(()) } else { Err("libairspyhf: this library has no calibration".into()) };
        };
        // SAFETY: an open handle
        Self::check("calibration", unsafe { f(self.dev.0, ppb) })
    }

    fn u8_call(&mut self, what: &str, f: Option<DevU8>, v: u8) -> Result<(), String> {
        let Some(f) = f else {
            return Err(format!("libairspyhf: this library has no {what} (too old)"));
        };
        // SAFETY: an open handle
        Self::check(what, unsafe { f(self.dev.0, v) })
    }

    /// The radio's AGC: None off, Some(high threshold).
    pub fn set_agc(&mut self, agc: Option<bool>) -> Result<(), String> {
        self.u8_call("AGC", self.api.set_hf_agc, u8::from(agc.is_some()))?;
        if let Some(high) = agc {
            self.u8_call("AGC threshold", self.api.set_hf_agc_threshold, u8::from(high))?;
        }
        Ok(())
    }

    /// The attenuation of each step of the attenuator in dB. Empty when the
    /// library cannot tell (too old).
    pub fn att_steps(&mut self) -> Vec<f32> {
        let Some(f) = self.api.get_att_steps else {
            return Vec::new();
        };
        let mut n = 0u32;
        // SAFETY: with len 0 the library writes the count, a uint32_t
        if unsafe { f(self.dev.0, (&raw mut n).cast(), 0) } != 0 || !(1..=256).contains(&n) {
            return Vec::new();
        }
        let mut v = vec![0f32; n as usize];
        // SAFETY: the buffer holds n floats, as told
        if unsafe { f(self.dev.0, v.as_mut_ptr().cast(), n) } != 0 {
            return Vec::new();
        }
        v
    }

    /// The attenuator step, an index in the list of [`Device::att_steps`].
    pub fn set_att(&mut self, step: u8) -> Result<(), String> {
        self.u8_call("attenuator", self.api.set_hf_att, step)
    }

    /// The +6 dB preamp. The driver passes only the user's own choice.
    pub fn set_preamp(&mut self, on: bool) -> Result<(), String> {
        self.u8_call("preamp", self.api.set_hf_lna, u8::from(on))
    }

    /// True when the radio has antenna power (the HF+ Discovery does).
    pub fn has_bias_tee(&mut self) -> bool {
        let (Some(count), Some(_)) = (self.api.get_bias_tee_count, self.api.set_bias_tee) else {
            return false;
        };
        let mut n = 0i32;
        // SAFETY: n receives the count
        (unsafe { count(self.dev.0, &mut n) }) == 0 && n > 0
    }

    pub fn set_bias_tee(&mut self, on: bool) -> Result<(), String> {
        let Some(f) = self.api.set_bias_tee else {
            return Err("libairspyhf: this library cannot switch antenna power".into());
        };
        // before the call: also after a failed one it goes off at the end
        self.bias |= on;
        // SAFETY: an open handle
        Self::check("antenna power", unsafe { f(self.dev.0, i8::from(on)) })?;
        self.bias = on;
        Ok(())
    }

    /// Starts the stream; `sink` gets the samples on the library's thread.
    pub fn start(&mut self, sink: IqSink) -> Result<(), String> {
        if self.ctx.is_some() {
            return Ok(());
        }
        let ctx = Box::into_raw(Box::new(Ctx { sink: Mutex::new(sink) }));
        // SAFETY: an open handle; ctx lives until after stop
        let rc = unsafe { (self.api.start)(self.dev.0, on_samples, ctx as *mut c_void) };
        if rc != 0 {
            // SAFETY: the library did not start, so nothing holds ctx
            drop(unsafe { Box::from_raw(ctx) });
            return Self::check("start", rc);
        }
        self.ctx = Some(ctx);
        Ok(())
    }

    /// False once the library has stopped the stream.
    pub fn is_streaming(&mut self) -> bool {
        // SAFETY: an open handle
        self.ctx.is_some() && unsafe { (self.api.is_streaming)(self.dev.0) } != 0
    }
}

/// Stops and closes the radio within 4 s.
impl Drop for Device {
    fn drop(&mut self) {
        struct Job {
            dev: SendPtr<Dev>,
            api: &'static Api,
            ctx: Option<SendPtr<Ctx>>,
            bias: bool,
        }
        let job = Job { dev: SendPtr(self.dev.0), api: self.api, ctx: self.ctx.take().map(SendPtr), bias: self.bias };
        close_within("libairspyhf", 4, move || {
            let j = job;
            // SAFETY: an open handle; after stop no callback runs
            unsafe {
                if let Some(ctx) = j.ctx {
                    (j.api.stop)(j.dev.0);
                    drop(Box::from_raw(ctx.0));
                }
                if j.bias
                    && let Some(f) = j.api.set_bias_tee
                {
                    f(j.dev.0, 0);
                }
                if let Some(f) = j.api.set_hf_lna {
                    f(j.dev.0, 0);
                }
                let _r = reg();
                (j.api.close)(j.dev.0);
            }
            let mut r = reg();
            r.open = r.open.saturating_sub(1);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sink_hears_of_lost_samples() {
        let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
        let s2 = seen.clone();
        let sink: IqSink = Box::new(move |s, lost| s2.lock().unwrap().push((s.len(), lost)));
        let ctx = Ctx { sink: Mutex::new(sink) };
        let mut samples = [Complex32::default(); 4];
        for dropped_samples in [0, 8, 0, 4] {
            let mut t = Transfer {
                device: std::ptr::null_mut(),
                ctx: (&raw const ctx).cast_mut().cast(),
                samples: samples.as_mut_ptr(),
                sample_count: 4,
                dropped_samples,
            };
            // SAFETY: ctx and the samples live, with the count told
            assert_eq!(unsafe { on_samples(&mut t) }, 0);
        }
        assert_eq!(*seen.lock().unwrap(), [(4, 0), (4, 8), (4, 0), (4, 4)]);
    }

    /// The library functions by name, so that a new one is looked at. None of
    /// them writes the radio's flash (`airspyhf_flash_configuration`).
    #[test]
    fn only_harmless_library_functions_are_loaded() {
        let src = include_str!("airspyhf.rs");
        let mut names: Vec<&str> = ["req!(\"airspyhf_", "opt!(\"airspyhf_"]
            .iter()
            .flat_map(|m| src.split(m).skip(1).filter_map(|t| t.split(['"', '\\']).next()))
            .filter(|n| !n.is_empty())
            .collect();
        names.sort_unstable();
        names.dedup();
        let want = [
            "close", "get_att_steps", "get_bias_tee_count", "get_calibration", "get_samplerates", "is_low_if",
            "is_streaming", "list_devices", "open", "open_sn", "set_bias_tee", "set_calibration", "set_freq", "set_freq_double",
            "set_hf_agc", "set_hf_agc_threshold", "set_hf_att", "set_hf_lna", "set_samplerate", "start", "stop",
            "version_string_read",
        ];
        assert_eq!(names, want);
    }
}
