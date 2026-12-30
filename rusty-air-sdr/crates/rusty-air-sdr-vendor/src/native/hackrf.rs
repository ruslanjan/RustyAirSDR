// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! libhackrf (Great Scott Gadgets, BSD-3-Clause), loaded at run time. The
//! declarations follow `hackrf.h`; the library is not shipped. Receive
//! only: no transmit call is even looked up. The RF amplifier is set only to
//! the value the driver passes (the user's own switch), and is set off at
//! open unless the user asked for it.

use super::{ByteSink, SendPtr, buf_text, candidates, close_within, open_lib, text};
use crate::load::sym;
use rusty_air_sdr_core::maker_lib::here;
use std::ffi::{c_char, c_int, c_void};
use std::sync::{Mutex, OnceLock};

const ENV: &str = "RUSTY_AIR_SDR_LIBHACKRF";

/// How to get the library.
pub const INSTALL_HINT: &str = here(
    "Install your distribution's libhackrf0 or hackrf package.",
    "Run: brew install hackrf.",
    "Put hackrf.dll and the DLLs that came with it next to the app.",
);

/// `hackrf_device` (opaque).
#[repr(C)]
pub struct Dev {
    _p: [u8; 0],
}

/// `hackrf_transfer`.
#[repr(C)]
pub struct Transfer {
    pub device: *mut Dev,
    pub buffer: *mut u8,
    pub buffer_length: c_int,
    pub valid_length: c_int,
    pub rx_ctx: *mut c_void,
    pub tx_ctx: *mut c_void,
}

/// `hackrf_device_list_t`.
#[repr(C)]
struct DeviceList {
    serial_numbers: *mut *mut c_char,
    usb_board_ids: *mut c_int,
    usb_device_index: *mut c_int,
    devicecount: c_int,
    usb_devices: *mut *mut c_void,
    usb_devicecount: c_int,
}

/// `hackrf_sample_block_cb_fn`.
type Callback = unsafe extern "C" fn(*mut Transfer) -> c_int;
type DevU32 = unsafe extern "C" fn(*mut Dev, u32) -> c_int;
type DevU8 = unsafe extern "C" fn(*mut Dev, u8) -> c_int;

struct Api {
    _lib: libloading::Library,
    path: String,
    device_list: unsafe extern "C" fn() -> *mut DeviceList,
    device_list_free: unsafe extern "C" fn(*mut DeviceList),
    open_by_serial: unsafe extern "C" fn(*const c_char, *mut *mut Dev) -> c_int,
    close: unsafe extern "C" fn(*mut Dev) -> c_int,
    set_sample_rate: unsafe extern "C" fn(*mut Dev, f64) -> c_int,
    set_baseband_filter_bandwidth: DevU32,
    compute_baseband_filter_bw: Option<unsafe extern "C" fn(u32) -> u32>,
    set_freq: unsafe extern "C" fn(*mut Dev, u64) -> c_int,
    set_lna_gain: DevU32,
    set_vga_gain: DevU32,
    set_amp_enable: DevU8,
    set_antenna_enable: DevU8,
    start_rx: unsafe extern "C" fn(*mut Dev, Callback, *mut c_void) -> c_int,
    stop_rx: unsafe extern "C" fn(*mut Dev) -> c_int,
    is_streaming: unsafe extern "C" fn(*mut Dev) -> c_int,
    error_name: Option<unsafe extern "C" fn(c_int) -> *const c_char>,
    board_id_read: Option<unsafe extern "C" fn(*mut Dev, *mut u8) -> c_int>,
    version_string_read: Option<unsafe extern "C" fn(*mut Dev, *mut c_char, u8) -> c_int>,
}

fn load() -> Result<Api, String> {
    let names = candidates("hackrf", &[".0"], &["hackrf.dll", "libhackrf.dll"]);
    let (lib, path) = open_lib("libhackrf", ENV, &names, INSTALL_HINT)?;
    let need = |n: &str| format!("{path} has no {n} (not a libhackrf, or too old). {INSTALL_HINT}");
    macro_rules! req {
        ($n:literal) => {
            // SAFETY: the type is the declaration in hackrf.h
            unsafe { sym(&lib, concat!($n, "\0").as_bytes()) }.ok_or_else(|| need($n))?
        };
    }
    macro_rules! opt {
        ($n:literal) => {
            // SAFETY: as req!
            unsafe { sym(&lib, concat!($n, "\0").as_bytes()) }
        };
    }
    let init: unsafe extern "C" fn() -> c_int = req!("hackrf_init");
    let api = Api {
        device_list: req!("hackrf_device_list"),
        device_list_free: req!("hackrf_device_list_free"),
        open_by_serial: req!("hackrf_open_by_serial"),
        close: req!("hackrf_close"),
        set_sample_rate: req!("hackrf_set_sample_rate"),
        set_baseband_filter_bandwidth: req!("hackrf_set_baseband_filter_bandwidth"),
        compute_baseband_filter_bw: opt!("hackrf_compute_baseband_filter_bw"),
        set_freq: req!("hackrf_set_freq"),
        set_lna_gain: req!("hackrf_set_lna_gain"),
        set_vga_gain: req!("hackrf_set_vga_gain"),
        set_amp_enable: req!("hackrf_set_amp_enable"),
        set_antenna_enable: req!("hackrf_set_antenna_enable"),
        start_rx: req!("hackrf_start_rx"),
        stop_rx: req!("hackrf_stop_rx"),
        is_streaming: req!("hackrf_is_streaming"),
        error_name: opt!("hackrf_error_name"),
        board_id_read: opt!("hackrf_board_id_read"),
        version_string_read: opt!("hackrf_version_string_read"),
        path,
        _lib: lib,
    };
    // once for the whole program; hackrf_exit is never called (the library
    // stays loaded until the program ends)
    // SAFETY: no arguments
    let rc = unsafe { init() };
    if rc != 0 {
        return Err(format!("hackrf_init failed: {}", api.error_text(rc)));
    }
    Ok(api)
}

impl Api {
    fn error_text(&self, rc: c_int) -> String {
        // SAFETY: a static string or null
        let n = self.error_name.map(|f| unsafe { text(f(rc)) }).unwrap_or_default();
        if n.is_empty() { format!("error {rc}") } else { format!("error {rc} {n}") }
    }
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

static OPEN_CLOSE: Mutex<()> = Mutex::new(());

/// The serial numbers of the HackRFs the library sees; empty without it.
pub fn list() -> Vec<String> {
    let Ok(a) = api() else {
        return Vec::new();
    };
    let _g = OPEN_CLOSE.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: no arguments; the list is freed below
    let l = unsafe { (a.device_list)() };
    if l.is_null() {
        return Vec::new();
    }
    // SAFETY: a list from hackrf_device_list, valid until freed
    let v = unsafe {
        let r = &*l;
        let n = r.devicecount.clamp(0, 64) as usize;
        (0..n)
            .map(|i| if r.serial_numbers.is_null() { String::new() } else { text(*r.serial_numbers.add(i)) })
            .collect()
    };
    // SAFETY: the list from above, freed once
    unsafe { (a.device_list_free)(l) };
    v
}

struct Ctx {
    sink: Mutex<ByteSink>,
}

unsafe extern "C" fn on_samples(t: *mut Transfer) -> c_int {
    // a panic must not cross into C
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: the library passes a valid transfer for this call
        let Some(t) = (unsafe { t.as_ref() }) else {
            return;
        };
        if t.rx_ctx.is_null() || t.buffer.is_null() || t.valid_length <= 0 {
            return;
        }
        // SAFETY: rx_ctx is the Ctx this Device gave start_rx, alive until stop_rx returned
        let ctx = unsafe { &*(t.rx_ctx as *const Ctx) };
        let n = t.valid_length as usize;
        // SAFETY: valid_length bytes of signed 8-bit I/Q
        let b = unsafe { std::slice::from_raw_parts(t.buffer, n) };
        let mut sink = ctx.sink.lock().unwrap_or_else(|e| e.into_inner());
        sink(b);
    });
    0
}

/// An open HackRF.
pub struct Device {
    dev: SendPtr<Dev>,
    api: &'static Api,
    ctx: Option<*mut Ctx>,
    bias: bool,
}

// SAFETY: libhackrf's handle may be used from any thread; `Device` takes
// `&mut self` for every call; the context is only touched by the library's
// thread between start and stop, and freed after stop
unsafe impl Send for Device {}

impl Device {
    /// Opens the HackRF with this serial number (None: the first one).
    pub fn open(serial: Option<&str>) -> Result<Device, String> {
        let api = api()?;
        let s = serial
            .map(|s| std::ffi::CString::new(s.trim()).map_err(|_| "HackRF: serial= has a NUL".to_owned()))
            .transpose()?;
        let _g = OPEN_CLOSE.lock().unwrap_or_else(|e| e.into_inner());
        let mut p: *mut Dev = std::ptr::null_mut();
        // SAFETY: a NUL-terminated serial or null (the first radio); p receives the handle
        let rc = unsafe { (api.open_by_serial)(s.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()), &mut p) };
        if rc != 0 || p.is_null() {
            return Err(format!(
                "libhackrf cannot open the HackRF (not connected, in use by another program, or no access): {}",
                api.error_text(rc)
            ));
        }
        Ok(Device { dev: SendPtr(p), api, ctx: None, bias: false })
    }

    fn check(&self, what: &str, rc: c_int) -> Result<(), String> {
        if rc == 0 { Ok(()) } else { Err(format!("libhackrf: {what}: {}", self.api.error_text(rc))) }
    }

    /// The board id (`enum hackrf_board_id`), -1 when not known.
    pub fn board_id(&mut self) -> i32 {
        let Some(f) = self.api.board_id_read else {
            return -1;
        };
        let mut b = 0u8;
        // SAFETY: an open handle; b receives the id
        if unsafe { f(self.dev.0, &mut b) } == 0 { i32::from(b) } else { -1 }
    }

    /// The firmware's version text.
    pub fn version(&mut self) -> String {
        let Some(f) = self.api.version_string_read else {
            return String::new();
        };
        let mut b = [0 as c_char; 256];
        // SAFETY: the buffer is 256 bytes; 255 are offered, so it stays NUL-terminated
        if unsafe { f(self.dev.0, b.as_mut_ptr(), 255) } != 0 {
            return String::new();
        }
        buf_text(&b)
    }

    pub fn set_sample_rate(&mut self, hz: f64) -> Result<(), String> {
        // SAFETY: an open handle
        let rc = unsafe { (self.api.set_sample_rate)(self.dev.0, hz) };
        self.check(&format!("sample rate {hz}"), rc)
    }

    /// The baseband filter nearest `hz` that the radio has.
    pub fn set_filter(&mut self, hz: u32) -> Result<(), String> {
        // SAFETY: a pure function
        let bw = self.api.compute_baseband_filter_bw.map_or(hz, |f| unsafe { f(hz) });
        // SAFETY: an open handle
        let rc = unsafe { (self.api.set_baseband_filter_bandwidth)(self.dev.0, bw) };
        self.check("baseband filter", rc)
    }

    pub fn set_freq(&mut self, hz: u64) -> Result<(), String> {
        // SAFETY: an open handle
        let rc = unsafe { (self.api.set_freq)(self.dev.0, hz) };
        self.check("set frequency", rc)
    }

    /// LNA 0..40 dB (8 dB steps) and VGA 0..62 dB (2 dB steps).
    pub fn set_gains(&mut self, lna: u32, vga: u32) -> Result<(), String> {
        // SAFETY: an open handle
        let rc = unsafe { (self.api.set_lna_gain)(self.dev.0, lna.min(40) / 8 * 8) };
        self.check("LNA gain", rc)?;
        // SAFETY: an open handle
        let rc = unsafe { (self.api.set_vga_gain)(self.dev.0, vga.min(62) / 2 * 2) };
        self.check("VGA gain", rc)
    }

    /// The +14 dB RF amplifier. The driver passes only the user's own choice.
    pub fn set_amp(&mut self, on: bool) -> Result<(), String> {
        // SAFETY: an open handle
        let rc = unsafe { (self.api.set_amp_enable)(self.dev.0, u8::from(on)) };
        self.check("RF amplifier", rc)
    }

    /// Antenna power on the ANT port (One and Pro).
    pub fn set_bias_tee(&mut self, on: bool) -> Result<(), String> {
        // Even a failed enable request may have reached the radio.
        self.bias |= on;
        // SAFETY: an open handle
        let rc = unsafe { (self.api.set_antenna_enable)(self.dev.0, u8::from(on)) };
        self.check("antenna power", rc)?;
        self.bias = on;
        Ok(())
    }

    /// Starts receiving; `sink` gets the signed 8-bit I/Q bytes on the
    /// library's thread.
    pub fn start(&mut self, sink: ByteSink) -> Result<(), String> {
        if self.ctx.is_some() {
            return Ok(());
        }
        let ctx = Box::into_raw(Box::new(Ctx { sink: Mutex::new(sink) }));
        // SAFETY: an open handle; ctx lives until after stop_rx
        let rc = unsafe { (self.api.start_rx)(self.dev.0, on_samples, ctx as *mut c_void) };
        if rc != 0 {
            // SAFETY: the library did not start, so nothing holds ctx
            drop(unsafe { Box::from_raw(ctx) });
            return self.check("start receiving", rc);
        }
        self.ctx = Some(ctx);
        Ok(())
    }

    /// False once the library has stopped the stream (unplugged, USB error).
    pub fn is_streaming(&mut self) -> bool {
        // SAFETY: an open handle; HACKRF_TRUE (1) while streaming
        self.ctx.is_some() && unsafe { (self.api.is_streaming)(self.dev.0) } == 1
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
        close_within("libhackrf", 4, move || {
            let j = job;
            // SAFETY: an open handle; after stop_rx no callback runs
            unsafe {
                // Release power even if startup failed or stop_rx stalls.
                (j.api.set_amp_enable)(j.dev.0, 0);
                if j.bias {
                    (j.api.set_antenna_enable)(j.dev.0, 0);
                }
                if let Some(ctx) = j.ctx {
                    (j.api.stop_rx)(j.dev.0);
                    drop(Box::from_raw(ctx.0));
                }
                let _g = OPEN_CLOSE.lock().unwrap_or_else(|e| e.into_inner());
                (j.api.close)(j.dev.0);
            }
        });
    }
}
