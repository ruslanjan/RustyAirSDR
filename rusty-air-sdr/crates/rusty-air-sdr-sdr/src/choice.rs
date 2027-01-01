// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Which driver runs a radio, for radios that have two: our own Rust driver
//! and the radio maker's library (loaded at run time when the user has
//! installed it). The user picks one with the `use=` option of the radio's
//! arguments: `use=rust` (the default) or `use=vendor`. The app shows the
//! choice as a "Driver" list beside the arguments when [`driver_choices`]
//! has more than one entry, so a user can switch to the maker's library in
//! case ours does not work with their radio.
//!
//! A driver with both kinds adds one row to [`TWO_DRIVERS`] and reads
//! [`chosen`] in its `open`.

use crate::args::Args;
use rusty_air_sdr_core::{Error, Result};

/// The value of `use=` for our own driver (the default).
pub const RUST: &str = "rust";
/// The value of `use=` for the radio maker's library.
pub const VENDOR: &str = "vendor";

/// One driver a radio can run on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverChoice {
    /// The value of `use=`: [`RUST`] or [`VENDOR`].
    pub key: &'static str,
    /// Its name in the Driver list ("Built-in (Rust)", "RigExpert library").
    pub label: String,
    /// False when it cannot run here (the maker's library is not installed).
    pub available: bool,
    /// Why it is not available, or what it is: the hover text, and on the phone a line of text.
    pub note: String,
}

/// A radio with both a Rust driver and the maker's library.
pub struct TwoDrivers {
    /// The driver key ("fobos").
    pub driver: &'static str,
    /// The name of the maker's library in the Driver list.
    pub vendor_label: &'static str,
    /// Whether the maker's library loads, and if not, what to install. Called
    /// once per frame while the radio's fields show: the answer must be
    /// cached (a `OnceLock`), not a fresh library load every time.
    pub vendor_status: fn() -> std::result::Result<(), String>,
}

/// The radios that offer the choice.
pub const TWO_DRIVERS: &[TwoDrivers] = &[
    TwoDrivers {
        driver: "rtlsdr",
        vendor_label: "librtlsdr (osmocom / RTL-SDR Blog)",
        vendor_status: crate::rtlsdr::vendor_status,
    },
    TwoDrivers {
        driver: "hackrf",
        vendor_label: "libhackrf (Great Scott Gadgets)",
        vendor_status: crate::hackrf::vendor::vendor_status,
    },
    TwoDrivers {
        driver: "airspy",
        vendor_label: "libairspy (Airspy)",
        vendor_status: crate::hydrasdr::airspy_vendor_status,
    },
    TwoDrivers {
        driver: "airspyhf",
        vendor_label: "libairspyhf (Airspy)",
        vendor_status: crate::airspyhf::vendor::vendor_status,
    },
    TwoDrivers {
        driver: "funcube",
        vendor_label: "System HID driver",
        vendor_status: crate::funcube::hid::system_status,
    },
    TwoDrivers {
        driver: "hydrasdr",
        vendor_label: "HydraSDR library (libhydrasdr)",
        vendor_status: crate::hydrasdr::vendor_status,
    },
    TwoDrivers {
        driver: "pluto",
        vendor_label: "libiio (Analog Devices)",
        vendor_status: crate::pluto::native::status,
    },
    TwoDrivers {
        driver: "fobos",
        vendor_label: "RigExpert library",
        vendor_status: crate::fobos::vendor_status,
    },
];

/// The drivers that `driver` can run on: empty for a radio with one only.
pub fn driver_choices(driver: &str) -> Vec<DriverChoice> {
    choices_in(TWO_DRIVERS, driver)
}

fn choices_in(table: &[TwoDrivers], driver: &str) -> Vec<DriverChoice> {
    let Some(t) = table.iter().find(|t| t.driver == driver) else {
        return Vec::new();
    };
    let vendor = (t.vendor_status)();
    vec![
        DriverChoice {
            key: RUST,
            label: "Built-in (Rust)".to_owned(),
            available: true,
            note: "Our own driver, no library needed".to_owned(),
        },
        DriverChoice {
            key: VENDOR,
            label: t.vendor_label.to_owned(),
            available: vendor.is_ok(),
            note: vendor.err().unwrap_or_else(|| {
                "The radio maker's library, as installed on this computer".to_owned()
            }),
        },
    ]
}

/// The driver the arguments ask for: [`RUST`] when `use=` is missing.
pub fn chosen(a: &Args) -> Result<&'static str> {
    match a.get("use").map(str::to_ascii_lowercase).as_deref() {
        None | Some("rust" | "builtin" | "native") => Ok(RUST),
        Some("vendor" | "lib" | "library") => Ok(VENDOR),
        Some(v) => Err(Error::Format(format!(
            "argument use={v}: use rust or vendor"
        ))),
    }
}

/// The key of `use=` in an argument text, for the app's Driver list.
pub fn chosen_in(args: &str) -> &'static str {
    chosen(&Args::parse(args)).unwrap_or(RUST)
}

/// `args` with `use=` set to `key` (other options kept, in their order).
/// [`RUST`] removes the option, since it is the default.
pub fn with_use(args: &str, key: &str) -> String {
    crate::args::with_option(args, "use", (key != RUST).then_some(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn missing() -> std::result::Result<(), String> {
        Err("install it".to_owned())
    }

    #[test]
    fn choices_only_for_listed_radios() {
        assert!(driver_choices("spyserver").is_empty());
        for d in ["rtlsdr", "hackrf", "airspy", "airspyhf"] {
            let c = driver_choices(d);
            assert_eq!(c.len(), 2, "{d}");
            // our own driver first: it is the default
            assert_eq!((c[0].key, c[0].available), (RUST, true), "{d}");
        }
        assert_eq!(driver_choices("fobos").len(), 2);
        let t = [TwoDrivers {
            driver: "x",
            vendor_label: "X library",
            vendor_status: missing,
        }];
        let c = choices_in(&t, "x");
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].key, c[0].available), (RUST, true));
        assert_eq!(
            (c[1].key, c[1].available, c[1].note.as_str()),
            (VENDOR, false, "install it")
        );
        assert!(choices_in(&t, "y").is_empty());
    }

    #[test]
    fn use_option() {
        assert_eq!(chosen(&Args::parse("serial=12")).ok(), Some(RUST));
        assert_eq!(chosen(&Args::parse("use=Vendor")).ok(), Some(VENDOR));
        assert!(chosen(&Args::parse("use=c")).is_err());
        assert_eq!(chosen_in("use=c"), RUST);
        assert_eq!(
            with_use("serial=12, use=rust", VENDOR),
            "serial=12,use=vendor"
        );
        assert_eq!(with_use("serial=12,use=vendor", RUST), "serial=12");
        assert_eq!(with_use("", VENDOR), "use=vendor");
    }
}
