// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! librtlsdr (osmocom rtl-sdr, or the RTL-SDR Blog fork, GPL-2.0-or-later),
//! loaded at run time. The declarations follow `rtl-sdr.h`; the library is
//! not shipped. The Blog fork handles the V4's HF upconverter and its
//! notch filters by itself, which is a reason to pick it.

use super::{ByteSink, SendPtr, buf_text, candidates, close_within, open_lib, text};
use crate::load::sym;
use rusty_air_sdr_core::maker_lib::here;
use std::ffi::{c_char, c_int, c_uchar, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;

const ENV: &str = "RUSTY_AIR_SDR_LIBRTLSDR";

/// How to get the library.
pub const INSTALL_HINT: &str = here(
    "Install your distribution's librtlsdr0 or rtl-sdr package, or the RTL-SDR Blog build.",
    "Run: brew install librtlsdr.",
    "Put rtlsdr.dll and the DLLs that came with it next to the app.",
);

/// `rtlsdr_dev_t` (opaque).
#[repr(C)]
pub struct Dev {
    _p: [u8; 0],
}

type DevInt = unsafe extern "C" fn(*mut Dev, c_int) -> c_int;
type DevU32 = unsafe extern "C" fn(*mut Dev, u32) -> c_int;
/// `rtlsdr_read_async_cb_t`.
type Callback = unsafe extern "C" fn(*mut c_uchar, u32, *mut c_void);

struct Api {
    _lib: libloading::Library,
    path: String,
    get_device_count: unsafe extern "C" fn() -> u32,
    get_device_name: Option<unsafe extern "C" fn(u32) -> *const c_char>,
    get_device_usb_strings:
        Option<unsafe extern "C" fn(u32, *mut c_char, *mut c_char, *mut c_char) -> c_int>,
    open: unsafe extern "C" fn(*mut *mut Dev, u32) -> c_int,
    close: unsafe extern "C" fn(*mut Dev) -> c_int,
    set_center_freq: DevU32,
    get_center_freq: unsafe extern "C" fn(*mut Dev) -> u32,
    set_freq_correction: DevInt,
    get_tuner_type: unsafe extern "C" fn(*mut Dev) -> c_int,
    get_tuner_gains: unsafe extern "C" fn(*mut Dev, *mut c_int) -> c_int,
    set_tuner_gain: DevInt,
    set_tuner_gain_mode: DevInt,
    set_sample_rate: DevU32,
    get_sample_rate: unsafe extern "C" fn(*mut Dev) -> u32,
    set_agc_mode: DevInt,
    set_direct_sampling: DevInt,
    set_offset_tuning: Option<DevInt>,
    reset_buffer: unsafe extern "C" fn(*mut Dev) -> c_int,
    read_async: unsafe extern "C" fn(*mut Dev, Callback, *mut c_void, u32, u32) -> c_int,
    cancel_async: unsafe extern "C" fn(*mut Dev) -> c_int,
    set_bias_tee: Option<DevInt>,
}

fn load() -> Result<Api, String> {
    let names = candidates("rtlsdr", &[".0", ".2"], &["rtlsdr.dll", "librtlsdr.dll"]);
    let (lib, path) = open_lib("librtlsdr", ENV, &names, INSTALL_HINT)?;
    let need = |n: &str| format!("{path} has no {n} (not a librtlsdr?). {INSTALL_HINT}");
    macro_rules! req {
        ($n:literal) => {
            // SAFETY: the type is the declaration in rtl-sdr.h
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
        get_device_count: req!("rtlsdr_get_device_count"),
        get_device_name: opt!("rtlsdr_get_device_name"),
        get_device_usb_strings: opt!("rtlsdr_get_device_usb_strings"),
        open: req!("rtlsdr_open"),
        close: req!("rtlsdr_close"),
        set_center_freq: req!("rtlsdr_set_center_freq"),
        get_center_freq: req!("rtlsdr_get_center_freq"),
        set_freq_correction: req!("rtlsdr_set_freq_correction"),
        get_tuner_type: req!("rtlsdr_get_tuner_type"),
        get_tuner_gains: req!("rtlsdr_get_tuner_gains"),
        set_tuner_gain: req!("rtlsdr_set_tuner_gain"),
        set_tuner_gain_mode: req!("rtlsdr_set_tuner_gain_mode"),
        set_sample_rate: req!("rtlsdr_set_sample_rate"),
        get_sample_rate: req!("rtlsdr_get_sample_rate"),
        set_agc_mode: req!("rtlsdr_set_agc_mode"),
        set_direct_sampling: req!("rtlsdr_set_direct_sampling"),
        set_offset_tuning: opt!("rtlsdr_set_offset_tuning"),
        reset_buffer: req!("rtlsdr_reset_buffer"),
        read_async: req!("rtlsdr_read_async"),
        cancel_async: req!("rtlsdr_cancel_async"),
        set_bias_tee: opt!("rtlsdr_set_bias_tee"),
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

/// Opening and closing go one at a time (libusb's device list is shared).
static OPEN_CLOSE: Mutex<()> = Mutex::new(());

/// A dongle the library sees: its index and its name with the USB strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub index: u32,
    pub name: String,
    pub serial: String,
}

/// The dongles the library sees; empty without it.
pub fn list() -> Vec<Listed> {
    let Ok(a) = api() else {
        return Vec::new();
    };
    let _g = OPEN_CLOSE.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: no arguments
    let n = unsafe { (a.get_device_count)() }.min(32);
    (0..n)
        .map(|i| {
            // SAFETY: a static string or null
            let mut name = a.get_device_name.map(|f| unsafe { text(f(i)) }).unwrap_or_default();
            let mut serial = String::new();
            if let Some(f) = a.get_device_usb_strings {
                let (mut m, mut p, mut s) = ([0 as c_char; 256], [0 as c_char; 256], [0 as c_char; 256]);
                // SAFETY: rtl-sdr.h asks for 256-byte buffers
                if unsafe { f(i, m.as_mut_ptr(), p.as_mut_ptr(), s.as_mut_ptr()) } == 0 {
                    let product = buf_text(&p);
                    if !product.is_empty() {
                        name = product;
                    }
                    serial = buf_text(&s);
                }
            }
            if name.is_empty() {
                name = "RTL-SDR".to_owned();
            }
            Listed { index: i, name, serial }
        })
        .collect()
}

/// `enum rtlsdr_tuner` as a name.
pub fn tuner_name(t: c_int) -> &'static str {
    match t {
        1 => "E4000",
        2 => "FC0012",
        3 => "FC0013",
        4 => "FC2580",
        5 => "R820T",
        6 => "R828D",
        _ => "unknown tuner",
    }
}

/// The R828D tuner (RTL-SDR Blog V4 and a few others).
pub const TUNER_R828D: c_int = 6;
/// The E4000 tuner.
pub const TUNER_E4000: c_int = 1;

struct Ctx {
    sink: Mutex<ByteSink>,
    stopping: AtomicBool,
}

unsafe extern "C" fn on_samples(buf: *mut c_uchar, len: u32, ctx: *mut c_void) {
    // a panic must not cross into C
    let _ = std::panic::catch_unwind(|| {
        if buf.is_null() || ctx.is_null() || len == 0 {
            return;
        }
        // SAFETY: ctx is the Ctx this Device passed to read_async; it lives
        // until the reading thread has returned
        let ctx = unsafe { &*(ctx as *const Ctx) };
        if ctx.stopping.load(Ordering::Relaxed) {
            return;
        }
        // SAFETY: the library passes len bytes for this call
        let b = unsafe { std::slice::from_raw_parts(buf, len as usize) };
        let mut sink = ctx.sink.lock().unwrap_or_else(|e| e.into_inner());
        sink(b);
    });
}

/// The reading thread and its context.
struct Stream {
    ctx: *mut Ctx,
    thread: JoinHandle<()>,
}

/// An open dongle.
pub struct Device {
    dev: SendPtr<Dev>,
    api: &'static Api,
    stream: Option<Stream>,
    ended: Arc<Mutex<Option<String>>>,
    bias: bool,
    gains: Vec<c_int>,
    gain: Option<c_int>,
}

// SAFETY: librtlsdr's handle may be used from any thread; the setters run
// with `&mut self`, beside the library's own reading thread, as in rtl_sdr
unsafe impl Send for Device {}

fn check(what: &str, rc: c_int) -> Result<(), String> {
    if rc >= 0 {
        Ok(())
    } else {
        Err(format!("librtlsdr: {what}: error {rc}"))
    }
}

impl Device {
    /// Opens the dongle at `index` of the library's own list.
    pub fn open(index: u32) -> Result<Device, String> {
        let api = api()?;
        let _g = OPEN_CLOSE.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: no arguments
        let n = unsafe { (api.get_device_count)() };
        if index >= n {
            return Err(format!(
                "librtlsdr sees {n} RTL-SDR dongle(s); there is no #{index} (another program may hold it)"
            ));
        }
        let mut p: *mut Dev = std::ptr::null_mut();
        // SAFETY: p receives the handle
        let rc = unsafe { (api.open)(&mut p, index) };
        if rc < 0 || p.is_null() {
            return Err(format!(
                "librtlsdr cannot open RTL-SDR #{index} (in use by another program, or no access; \
                 on Windows the WinUSB driver from Zadig): error {rc}"
            ));
        }
        let mut d = Device {
            dev: SendPtr(p),
            api,
            stream: None,
            ended: Arc::new(Mutex::new(None)),
            bias: false,
            gains: Vec::new(),
            gain: None,
        };
        d.gains = d.read_gains();
        Ok(d)
    }

    fn read_gains(&mut self) -> Vec<c_int> {
        // SAFETY: with a null buffer the library returns the count only
        let n = unsafe { (self.api.get_tuner_gains)(self.dev.0, std::ptr::null_mut()) };
        if n <= 0 {
            return Vec::new();
        }
        let mut v = vec![0 as c_int; n.min(64) as usize + 8];
        // SAFETY: the buffer has room for every gain (n of them, plus spare)
        let m = unsafe { (self.api.get_tuner_gains)(self.dev.0, v.as_mut_ptr()) };
        v.truncate(m.clamp(0, n.min(64)) as usize);
        v
    }

    /// The tuner (`enum rtlsdr_tuner`).
    pub fn tuner(&mut self) -> c_int {
        // SAFETY: an open handle
        unsafe { (self.api.get_tuner_type)(self.dev.0) }
    }

    /// The tuner's gain steps in tenths of a dB.
    pub fn gains(&self) -> &[c_int] {
        &self.gains
    }

    pub fn set_sample_rate(&mut self, hz: u32) -> Result<u32, String> {
        // SAFETY: an open handle
        check(&format!("sample rate {hz}"), unsafe { (self.api.set_sample_rate)(self.dev.0, hz) })?;
        // SAFETY: an open handle
        let r = unsafe { (self.api.get_sample_rate)(self.dev.0) };
        Ok(if r > 0 { r } else { hz })
    }

    /// Tunes; returns the frequency the library reports.
    pub fn set_freq(&mut self, hz: u32) -> Result<u32, String> {
        // SAFETY: an open handle
        check("set frequency", unsafe { (self.api.set_center_freq)(self.dev.0, hz) })?;
        // SAFETY: an open handle
        let f = unsafe { (self.api.get_center_freq)(self.dev.0) };
        Ok(if f > 0 { f } else { hz })
    }

    /// Frequency correction; the library answers -2 for the value it has.
    pub fn set_ppm(&mut self, ppm: i32) -> Result<(), String> {
        // SAFETY: an open handle
        let rc = unsafe { (self.api.set_freq_correction)(self.dev.0, ppm) };
        if rc == -2 { Ok(()) } else { check("frequency correction", rc) }
    }

    /// Tuner gain in tenths of a dB (a step of [`Device::gains`]), or the
    /// tuner's own automatic gain with None.
    pub fn set_gain(&mut self, tenths: Option<c_int>) -> Result<(), String> {
        let d = self.dev.0;
        let api = self.api;
        rusty_air_sdr_source::rtlusb::change_tuner_gain(&mut self.gain, tenths, |value| {
            // SAFETY: an open handle
            unsafe {
                match value {
                    None => check("automatic gain", (api.set_tuner_gain_mode)(d, 0)),
                    Some(g) => {
                        check("manual gain", (api.set_tuner_gain_mode)(d, 1))?;
                        check("tuner gain", (api.set_tuner_gain)(d, g))
                    }
                }
            }
        })
    }

    /// The RTL2832U's digital AGC.
    pub fn set_rtl_agc(&mut self, on: bool) -> Result<(), String> {
        // SAFETY: an open handle
        check("RTL AGC", unsafe { (self.api.set_agc_mode)(self.dev.0, c_int::from(on)) })
    }

    /// 0 off, 1 the I input, 2 the Q input.
    pub fn set_direct_sampling(&mut self, mode: c_int) -> Result<(), String> {
        // SAFETY: an open handle
        check("direct sampling", unsafe { (self.api.set_direct_sampling)(self.dev.0, mode) })
    }

    /// Offset tuning (E4000 / FC00xx tuners); other tuners refuse it.
    pub fn set_offset_tuning(&mut self, on: bool) -> Result<(), String> {
        let Some(f) = self.api.set_offset_tuning else {
            return if on { Err("librtlsdr: this library has no offset tuning".into()) } else { Ok(()) };
        };
        // SAFETY: an open handle
        check("offset tuning", unsafe { f(self.dev.0, c_int::from(on)) })
    }

    /// True when the library can switch antenna power (newer osmocom and
    /// the RTL-SDR Blog build).
    pub fn has_bias_tee(&self) -> bool {
        self.api.set_bias_tee.is_some()
    }

    pub fn set_bias_tee(&mut self, on: bool) -> Result<(), String> {
        let Some(f) = self.api.set_bias_tee else {
            return Err("librtlsdr: this library cannot switch antenna power (an older build)".into());
        };
        // SAFETY: an open handle
        check("antenna power", unsafe { f(self.dev.0, c_int::from(on)) })?;
        self.bias = on;
        Ok(())
    }

    /// Starts the stream: `sink` gets the raw unsigned 8-bit I/Q bytes on
    /// the library's thread.
    pub fn start(&mut self, sink: ByteSink) -> Result<(), String> {
        if self.stream.is_some() {
            return Ok(());
        }
        // SAFETY: an open handle
        check("reset buffer", unsafe { (self.api.reset_buffer)(self.dev.0) })?;
        let ctx = Box::into_raw(Box::new(Ctx { sink: Mutex::new(sink), stopping: AtomicBool::new(false) }));
        let dev = SendPtr(self.dev.0);
        let c = SendPtr(ctx);
        let api = self.api;
        let ended = Arc::clone(&self.ended);
        let thread = std::thread::Builder::new()
            .name("rusty-air-sdr-librtlsdr".into())
            .spawn(move || {
                let (dev, c) = (dev, c);
                // 15 buffers of 64 KiB (32768 samples): about 14 ms each at 2.4 MS/s
                // SAFETY: an open handle; ctx lives until this thread is joined
                let rc = unsafe { (api.read_async)(dev.0, on_samples, c.0 as *mut c_void, 15, 65_536) };
                // SAFETY: as above
                let asked = unsafe { (*c.0).stopping.load(Ordering::Relaxed) };
                if !asked {
                    *ended.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!(
                        "librtlsdr stopped reading (error {rc}: the dongle unplugged, or a USB error)"
                    ));
                }
            })
            .map_err(|e| {
                // SAFETY: the thread did not start, so nothing holds ctx
                drop(unsafe { Box::from_raw(ctx) });
                format!("librtlsdr: cannot start the reading thread: {e}")
            })?;
        self.stream = Some(Stream { ctx, thread });
        Ok(())
    }

    /// Why the stream stopped by itself, if it did.
    pub fn ended(&self) -> Option<String> {
        self.ended.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Stops the stream and closes the dongle within 4 s.
impl Drop for Device {
    fn drop(&mut self) {
        struct Job {
            dev: SendPtr<Dev>,
            api: &'static Api,
            stream: Option<(SendPtr<Ctx>, JoinHandle<()>)>,
            bias: bool,
        }
        let job = Job {
            dev: SendPtr(self.dev.0),
            api: self.api,
            stream: self.stream.take().map(|s| (SendPtr(s.ctx), s.thread)),
            bias: self.bias,
        };
        close_within("librtlsdr", 4, move || {
            let j = job;
            if let Some((ctx, thread)) = j.stream {
                // SAFETY: ctx is alive until the thread is joined below
                unsafe { (*ctx.0).stopping.store(true, Ordering::Relaxed) };
                // SAFETY: an open handle; cancel may be called from any thread
                unsafe { (j.api.cancel_async)(j.dev.0) };
                if thread.join().is_err() {
                    log::warn!("librtlsdr: the reading thread panicked");
                }
                // SAFETY: the reading thread has returned: no callback runs
                drop(unsafe { Box::from_raw(ctx.0) });
            }
            let _g = OPEN_CLOSE.lock().unwrap_or_else(|e| e.into_inner());
            // SAFETY: an open handle, no stream
            unsafe {
                if j.bias
                    && let Some(f) = j.api.set_bias_tee
                {
                    // antenna power never stays on after the app lets go
                    f(j.dev.0, 0);
                }
                (j.api.close)(j.dev.0);
            }
        });
    }
}

/// The step of `gains` (tenths of a dB) nearest to `db`.
pub fn nearest_gain(gains: &[c_int], db: f32) -> Option<c_int> {
    let want = if db.is_finite() { (db * 10.0).round() as i64 } else { 0 };
    gains.iter().copied().min_by_key(|&g| (i64::from(g) - want).abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_steps() {
        let g = [0, 9, 14, 27, 37, 77, 87, 125, 144, 157, 166, 197, 207, 229, 254, 280, 297, 328, 338, 364, 372, 386, 402, 421, 434, 439, 445, 480, 496];
        assert_eq!(nearest_gain(&g, 30.0), Some(297));
        assert_eq!(nearest_gain(&g, 100.0), Some(496));
        assert_eq!(nearest_gain(&g, -5.0), Some(0));
        assert_eq!(nearest_gain(&[], 10.0), None);
        assert_eq!(tuner_name(TUNER_R828D), "R828D");
    }
}
