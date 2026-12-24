// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The message of a panic goes to the log of the program before the plugin stops. The program shows the last
//! error line of the call as the reason. Nothing here takes memory: a panic can come when there is none.

use core::fmt::{Display, Write};

/// A line of text in a fixed place; what does not fit is left out.
struct Line {
    text: [u8; 400],
    len: usize,
}

impl Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for c in s.chars() {
            let mut b = [0; 4];
            let b = c.encode_utf8(&mut b).as_bytes();
            let Some(to) = self.text.get_mut(self.len..self.len + b.len()) else {
                return Err(core::fmt::Error);
            };
            to.copy_from_slice(b);
            self.len += b.len();
        }
        Ok(())
    }
}

/// Writes "panicked at src/lib.rs:12: index out of bounds" to the log, as an error.
#[allow(dead_code)] // not used without the features `std` and `panic-handler`
fn report(place: Option<&core::panic::Location<'_>>, message: &dyn Display) {
    let mut line = Line { text: [0; 400], len: 0 };
    let _ = match place {
        Some(p) => write!(line, "panicked at {}:{}: {message}", p.file(), p.line()),
        None => write!(line, "panicked at an unknown place: {message}"),
    };
    crate::log(crate::Level::Error, core::str::from_utf8(&line.text[..line.len]).unwrap_or(""));
}

/// Called by `export_mode!` and `export_codec!` before the plugin starts: from now on a panic is reported.
#[cfg(all(feature = "std", not(feature = "panic-handler"), target_arch = "wasm32"))]
pub fn report_panics() {
    extern crate std;
    std::panic::set_hook(std::boxed::Box::new(|info| {
        report(info.location(), &info.payload_as_str().unwrap_or("no message"));
    }));
}

/// There is no hook without the feature `std`; the feature `panic-handler` reports by itself.
#[cfg(not(all(feature = "std", not(feature = "panic-handler"), target_arch = "wasm32")))]
pub fn report_panics() {}

#[cfg(all(feature = "panic-handler", target_arch = "wasm32"))]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    report(info.location(), &info.message());
    core::arch::wasm32::unreachable()
}
