// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! LimeSDR (LimeSDR-USB, LimeSDR Mini 1.x and 2.0) through LimeSuite's C
//! API, from the LimeSuite library or LimeSuiteNG's legacy API library,
//! which the user installs (loaded at run time; not shipped). Port of
//! `legacy/core/src/source/source_limesdr.cpp`.
//!
//! Arguments: `serial=`, `port=LNAL|LNAH|LNAW` (none: by frequency),
//! `lib=limesuite|limesuiteng`, `rate=`, `gain=` (dB, 0..73), `freq=`,
//! `ppm=`, `extref=` (Hz of a reference on CLK IN; LimeSDR-USB only),
//! `cal=off` (no DC / IQ calibration).
//!
//! Receive only: the transmitter is never enabled. The LNA is a gain stage
//! of the chip (set by the gain slider and the stage sliders), not a
//! switchable amplifier; the LimeSDR has none.

pub mod api;
pub mod board;
pub mod ffi;
pub mod gain;
mod source;
mod stream;

pub use source::{LimeSource, Options};

/// A radio a library offers: the driver arguments that open it, and its name.
#[derive(Debug, Clone, PartialEq)]
pub struct Radio {
    pub args: String,
    pub name: String,
}

/// The radios the installed libraries see, one entry for the automatic
/// input and one per input socket; empty when no library is installed.
pub fn list() -> Vec<Radio> {
    let mut infos: Vec<(bool, String)> = Vec::new();
    for a in api::apis() {
        match a.devices() {
            Ok(list) => {
                for i in list {
                    let serial = board::field(&i, "serial").unwrap_or_default();
                    // a radio both libraries see is listed once, by the first
                    if serial.is_empty() || !infos.iter().any(|(_, o)| board::field(o, "serial").as_deref() == Some(serial.as_str())) {
                        infos.push((a.ng, i));
                    }
                }
            }
            Err(e) => log::warn!("{e}"),
        }
    }
    radios(&infos)
}

/// The radio list entries for device list texts (with the library that saw each).
pub fn radios(infos: &[(bool, String)]) -> Vec<Radio> {
    let boards: Vec<board::Board> = infos.iter().map(|(_, i)| board::board(i)).collect();
    let mut v = Vec::new();
    for ((ng, _), b) in infos.iter().zip(&boards) {
        let same = boards.iter().filter(|o| o.model == b.model).count();
        let tail = rusty_air_sdr_core::serial_tail(&b.serial);
        let name = if same > 1 && !tail.is_empty() { format!("{} {tail}", b.model) } else { b.model.clone() };
        let mut args = if b.serial.is_empty() { String::new() } else { format!("serial={}", b.serial) };
        if *ng {
            args = if args.is_empty() { "lib=limesuiteng".into() } else { format!("{args},lib=limesuiteng") };
        }
        v.push(Radio { args: args.clone(), name: name.clone() });
        for p in board::ports(b) {
            let a = if args.is_empty() { format!("port={p}") } else { format!("{args},port={p}") };
            v.push(Radio { args: a, name: format!("{name} {p}") });
        }
    }
    v
}

/// Why LimeSDRs cannot be used now, for the messages; None when a library is loaded.
pub fn problem() -> Option<String> {
    api::apis().is_empty().then(|| INSTALL_HINT.to_owned())
}

/// What to tell the owner of a LimeSDR when no library is installed.
pub fn install_note(name: &str) -> String {
    format!("{name} needs the LimeSuite library. {INSTALL_HINT}")
}

/// How to get LimeSuite.
pub const INSTALL_HINT: &str = "Install LimeSuite (Linux: the limesuite package, or build https://github.com/myriadrf/LimeSuite; \
     Windows: PothosSDR or LimeSuite's installer; macOS: brew install limesuite). The LimeSDR Mini 2.0 needs LimeSuite 23.11 or \
     newer, or LimeSuiteNG with its legacy API library (limesuiteng-legacyapi). Then look for radios again; RUSTYAIRSDR_LIMESUITE=path \
     names a library in another place";

#[cfg(test)]
mod tests;
