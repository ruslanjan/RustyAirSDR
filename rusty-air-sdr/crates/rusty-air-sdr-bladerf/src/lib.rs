// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Nuand bladeRF 1 (x40, x115) and bladeRF 2.0 micro (xA4, xA9) through
//! Nuand's libbladeRF, which the user installs (loaded at run time; not
//! shipped). Port of `legacy/core/src/source/source_bladerf.cpp`.
//!
//! Arguments: `serial=`, `port=0|1` (bladeRF 2.0: RX1, RX2), `gain=` (dB),
//! `gainmode=manual|agc|slow|fast|hybrid`, `bias=on` (bladeRF 2.0),
//! `xb200=on` (bladeRF 1 with the XB-200 transverter), `fpga=<file>`,
//! `ppm=`, `rate=`, `freq=`.
//!
//! Receive only. The gain is the board's overall receive gain; the bladeRF
//! has no separate RF amplifier switch, and the XB-300 amplifier board is
//! never attached.

pub mod api;
pub mod fpga;
mod source;

use std::ffi::c_int;

pub use source::BladeRfSource;

/// What the driver arguments ask for.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Empty: the first bladeRF the library finds.
    pub serial: String,
    /// The receive input: 0 = RX1, 1 = RX2 (bladeRF 2.0).
    pub port: usize,
    pub rate: Option<f64>,
    pub gain_db: Option<f64>,
    /// None: manual when a gain is given, else the board's AGC.
    pub gain_mode: Option<c_int>,
    pub center: Option<f64>,
    pub bias: bool,
    pub xb200: bool,
    pub fpga: Option<String>,
    pub ppm: f64,
}

/// `gainmode=` as libbladeRF's gain mode.
pub fn gain_mode(text: &str) -> Option<c_int> {
    match text {
        "manual" | "mgc" => Some(api::GAIN_MGC),
        "agc" | "auto" => Some(api::GAIN_DEFAULT),
        "slow" => Some(api::GAIN_SLOWATTACK),
        "fast" => Some(api::GAIN_FASTATTACK),
        "hybrid" => Some(api::GAIN_HYBRID),
        _ => None,
    }
}

/// A radio the library offers: the driver arguments that open it, and its
/// name.
#[derive(Debug, Clone, PartialEq)]
pub struct Radio {
    pub args: String,
    pub name: String,
}

/// The radios libbladeRF sees; empty when it is not installed. One entry
/// per receive input of a bladeRF 2.0, so the user picks the one the
/// antenna is on.
pub fn list() -> Vec<Radio> {
    let Some(a) = api::api() else {
        return Vec::new();
    };
    let mut v = Vec::new();
    for d in api::devices(a) {
        let serial = api::text(&d.serial);
        let product = api::text(&d.product);
        v.extend(entries(&serial, &product));
    }
    v
}

/// The picker entries of one radio.
pub fn entries(serial: &str, product: &str) -> Vec<Radio> {
    let two = product.contains("2.0");
    let base = if product.is_empty() {
        "bladeRF"
    } else {
        product
    };
    let tail = rusty_air_sdr_core::serial_tail(serial);
    let name = if tail.is_empty() {
        base.to_owned()
    } else {
        format!("{base} {tail}")
    };
    let sarg = if serial.is_empty() {
        String::new()
    } else {
        format!("serial={serial}")
    };
    if !two {
        return vec![Radio { args: sarg, name }];
    }
    (0..2)
        .map(|p| Radio {
            args: if sarg.is_empty() {
                format!("port={p}")
            } else {
                format!("{sarg},port={p}")
            },
            name: format!("{name} RX{}", p + 1),
        })
        .collect()
}

/// USB ids of the bladeRF (1 and 2.0, and the bladeRF 1's old id), to
/// tell its owner what is missing when libbladeRF is not installed.
pub const USB_IDS: [(u16, u16); 3] = [(0x2cf0, 0x5246), (0x2cf0, 0x5250), (0x1d50, 0x6066)];

/// True when libbladeRF was found.
pub fn installed() -> bool {
    api::api().is_some()
}

/// What to tell the owner of a bladeRF when libbladeRF is missing.
pub fn install_note(name: &str) -> String {
    format!("{name} is connected. {INSTALL_HINT}")
}

/// How to get libbladeRF.
pub const INSTALL_HINT: &str = "bladeRF radios run through Nuand's libbladeRF: install it (Windows: Nuand's installer from \
     https://www.nuand.com/win_installers/; Linux: the libbladerf2 / bladerf package; macOS: brew install libbladerf), \
     then look for radios again";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_inputs_on_the_2_0() {
        let e = entries("0123456789abcdef", "bladeRF 2.0");
        assert_eq!(e.len(), 2);
        assert_eq!(e[1].args, "serial=0123456789abcdef,port=1");
        assert_eq!(e[1].name, "bladeRF 2.0 cdef RX2");
        let e = entries("1234", "bladeRF");
        assert_eq!(
            e,
            vec![Radio {
                args: "serial=1234".into(),
                name: "bladeRF 1234".into()
            }]
        );
    }

    #[test]
    fn fpga_names_by_size() {
        assert_eq!(fpga::image_names(40), ["hostedx40.rbf"]);
        assert_eq!(fpga::image_names(49), ["hostedxA4.rbf"]);
        assert!(fpga::image_names(0).len() > 2);
    }

    #[test]
    fn gain_modes() {
        assert_eq!(gain_mode("manual"), Some(api::GAIN_MGC));
        assert_eq!(gain_mode("agc"), Some(api::GAIN_DEFAULT));
        assert_eq!(gain_mode("x"), None);
    }

    #[test]
    fn channels() {
        assert_eq!(api::channel_rx(0), 0);
        assert_eq!(api::channel_rx(1), 2);
        assert_eq!(api::channel_rx(7), 2);
    }

    #[test]
    fn missing_library_fails_cleanly() {
        // no libbladeRF in the test environment (or switched off): opening
        // must give an error, never a crash
        if installed() {
            return;
        }
        let e = BladeRfSource::open(&Options::default(), 2.4e6)
            .err()
            .expect("no library");
        assert!(e.to_string().contains("libbladeRF"), "{e}");
        assert!(list().is_empty());
    }
}
