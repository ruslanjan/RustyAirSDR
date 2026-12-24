// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Radio drivers that are not in `rusty-air-sdr-source`: USB radios (HackRF, Airspy,
//! HydraSDR RFOne, Airspy HF+, RX888, Mirics, FUNcube Dongle, Fobos SDR, PlutoSDR)
//! over `nusb`, radios through their makers' libraries loaded at run time
//! (USRP through UHD, LimeSDR through LimeSuite in `rusty-air-sdr-lime`,
//! librtlsdr, libhackrf, libairspy, libairspyhf, libhydrasdr, libiio and
//! libfobos with `use=vendor`, lab receivers in
//! `rusty-air-sdr-vendor`, any radio through SoapySDR), and network radios (SpyServer,
//! KiwiSDR, OpenWebRX, SDR++ server, TCI, HPSDR, IQ streams), and the SimTX game world. A radio is
//! named by a [`SourceKind::Device`]: a driver key and an argument text
//! (see [`args::Args`]).
//!
//! Owned by the platform package `sdr` (see `docs/PLATFORM_PLAN.md`). The
//! engine calls [`open`]; the app lists [`list_devices`] in the source picker.
//! Keep these four function signatures: other crates call them.
//!
//! [`SourceKind::Device`]: rusty_air_sdr_core::SourceKind::Device

pub mod airspy;
pub mod airspyhf;
pub mod args;
pub mod audioif;
pub mod bladerf;
pub mod bluefile;
pub mod choice;
pub mod claims;
pub mod feed;
pub mod funcube;
pub mod fobos;
pub mod gain;
pub mod hackrf;
pub mod hpsdr;
pub mod hydrasdr;
pub mod iqstream;
pub mod kiwisdr;
pub mod limesdr;
pub mod mirics;
pub mod net;
pub mod openwebrx;
pub mod pluto;
pub mod realiq;
pub mod rtlsdr;
pub mod rx888;
pub mod sdrplay;
pub mod sdrpp;
pub mod simtx;
pub mod soapy;
pub mod soundcard;
pub mod spyserver;
pub mod tci;
pub mod usb;
pub mod vendor;
pub mod usrp;

use args::Args;
pub use choice::{DriverChoice, driver_choices};
use rusty_air_sdr_core::{Error, Result, Sink, Source};

/// A radio that [`list_devices`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Driver key, as in `SourceKind::Device::driver` ("hackrf").
    pub driver: String,
    /// The argument text that opens this radio ("serial=0000000000000000a06063c8234e925f").
    pub args: String,
    /// Name for the source picker ("HackRF One 925f").
    pub name: String,
}

/// The drivers that need a closed library of a radio's maker: SDRplay's API
/// and the lab receivers of `rusty-air-sdr-vendor`. The F-Droid build
/// (feature `fdroid`, docs/FDROID.md) leaves them out, because F-Droid takes
/// only programs that need no non-free library.
pub const CLOSED_LIBRARY_DRIVERS: &[&str] =
    &["sdrplay", "perseus", "rsa", "signalhound-bb", "signalhound-sp", "signalhound-sm", "g33ddc"];

/// The drivers that the Android app leaves out: SimTX, a closed online game
/// service (docs/FDROID.md). The desktop programs keep it.
pub const ANDROID_LEFT_OUT: &[&str] = &["simtx"];

/// This build leaves the driver out (see [`CLOSED_LIBRARY_DRIVERS`] and
/// [`ANDROID_LEFT_OUT`]).
pub fn left_out(driver: &str) -> bool {
    (cfg!(feature = "fdroid") && CLOSED_LIBRARY_DRIVERS.contains(&driver))
        || (cfg!(target_os = "android") && ANDROID_LEFT_OUT.contains(&driver))
}

/// The driver keys that [`open`] knows.
pub fn drivers() -> &'static [&'static str] {
    static KEYS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    KEYS.get_or_init(|| ALL_DRIVERS.iter().copied().filter(|d| !left_out(d)).collect())
}

/// Every driver key of this crate, also the ones this build leaves out.
const ALL_DRIVERS: &[&str] = &[
    "hackrf",
    "rtlsdr",
    "airspy",
    "hydrasdr",
    "airspyhf",
    "spyserver",
    "kiwisdr",
    "openwebrx",
    "sdrpp",
    "tci",
    "iqstream",
    "hermeslite2",
    "audio",
    "rx888",
    "mirics",
    "funcube",
    "bladerf",
    "sdrplay",
    "usrp",
    "limesdr",
    "fobos",
    "soapy",
    "bluefile",
    "bandsim",
    "perseus",
    "rsa",
    "signalhound-bb",
    "signalhound-sp",
    "signalhound-sm",
    "g33ddc",
    "pluto",
    "simtx",
];

/// The radios connected now (USB) or announced (network). Never blocks for
/// more than about one second.
pub fn list_devices() -> Vec<DeviceInfo> {
    let mut v = Vec::new();
    for f in usb::find(&hackrf::IDS) {
        v.push(usb_info("hackrf", "HackRF", &f));
    }
    for f in usb::find(&airspy::IDS) {
        if !airspy::hydra::is_hydra(&f) {
            v.push(usb_info("airspy", "Airspy", &f));
        }
    }
    // the HydraSDR RFOne: our driver, or the vendor's library with use=vendor
    // (the Driver list of the Source section)
    for f in airspy::hydra::find() {
        let mut d = usb_info("hydrasdr", "HydraSDR RFOne", &f);
        d.name = hydrasdr::picker_name(&f);
        v.push(d);
    }
    for f in usb::find(&airspyhf::IDS) {
        v.push(usb_info("airspyhf", "Airspy HF+", &f));
    }
    // SDRplay radios through SDRplay's API when it is installed; the
    // built-in Mirics driver then leaves them to it
    let rsps = if left_out("sdrplay") { Vec::new() } else { sdrplay::list() };
    let api_has_rsps = !rsps.is_empty();
    v.extend(rsps);
    for f in usb::find(&mirics::ids()) {
        if api_has_rsps && f.vid == mirics::SDRPLAY_VID {
            continue;
        }
        let model = mirics::MODELS
            .iter()
            .find(|m| m.0 == f.vid && m.1 == f.pid)
            .map_or("Mirics", |m| m.2);
        v.push(usb_info("mirics", model, &f));
    }
    // an SDRplay model this driver cannot run: listed, so that choosing it
    // tells what it needs
    for name in mirics::unsupported_sdrplay().into_iter().filter(|_| !api_has_rsps) {
        v.push(DeviceInfo {
            driver: "mirics".into(),
            args: "unsupported=1".into(),
            name: format!("{name} (not supported here)"),
        });
    }
    // the FUNcube Dongle (its Driver list picks our control path or the system's HID driver)
    for f in usb::find(&funcube::IDS) {
        let model = funcube::Model::from_pid(f.pid).name();
        let bare = usb::Found {
            product: String::new(),
            ..f.clone()
        };
        v.push(usb_info("funcube", model, &bare));
    }
    for f in usb::find(&pluto::link::USB_IDS) {
        v.push(usb_info("pluto", "PlutoSDR", &f));
    }
    if !v.iter().any(|d| d.driver == "pluto")
        && let Some(d) = pluto_on_network()
    {
        v.push(d);
    }
    // bladeRFs through libbladeRF (or, without it, listed with what is missing)
    v.extend(bladerf::list());
    // lab and specialist receivers through their makers' libraries
    v.extend(vendor::list().into_iter().filter(|d| !left_out(&d.driver)));
    // LimeSDRs through the LimeSuite library, when it is installed
    v.extend(limesdr::list());
    v.extend(fobos::list());
    for f in rx888::list() {
        let mut d = usb_info("rx888", "RX888 MkII", &f);
        if f.pid == rx888::PID_BOOT {
            d.name = "RX888 MkII (needs firmware=SDDC_FX3.img)".into();
        }
        v.push(d);
    }
    // USRPs through UHD when it is installed
    v.extend(usrp::list());
    // radios through SoapySDR, when it is installed: the others first, then
    // the ones listed above again, as the alternative driver
    v.extend(soapy::list());
    v
}

/// A Pluto that answers at its USB network address (192.168.2.1:30431)
/// while its IIO USB interface is not usable (Windows without the driver).
/// Never waits: the answer is the last probe's, and a new probe (300 ms at
/// most) runs on its own thread, so a Pluto shows from the next look on.
fn pluto_on_network() -> Option<DeviceInfo> {
    use std::sync::atomic::{AtomicBool, Ordering};
    static FOUND: AtomicBool = AtomicBool::new(false);
    static PROBING: AtomicBool = AtomicBool::new(false);
    if !PROBING.swap(true, Ordering::AcqRel) {
        let spawned = std::thread::Builder::new()
            .name("rusty-air-sdr-pluto-probe".into())
            .spawn(|| {
                let addr = std::net::SocketAddr::from(([192, 168, 2, 1], pluto::iiod::PORT));
                let ok = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(300)).is_ok();
                FOUND.store(ok, Ordering::Release);
                PROBING.store(false, Ordering::Release);
            });
        if spawned.is_err() {
            PROBING.store(false, Ordering::Release);
        }
    }
    FOUND.load(Ordering::Acquire).then(|| DeviceInfo {
        driver: "pluto".into(),
        args: format!("host={}", pluto::DEFAULT_HOST),
        name: format!("PlutoSDR ({})", pluto::DEFAULT_HOST),
    })
}

fn usb_info(driver: &str, kind: &str, f: &usb::Found) -> DeviceInfo {
    let product = if f.product.is_empty() {
        kind
    } else {
        &f.product
    };
    let tail = rusty_air_sdr_core::serial_tail(&f.serial);
    DeviceInfo {
        driver: driver.to_owned(),
        args: if f.serial.is_empty() {
            String::new()
        } else {
            format!("serial={}", f.serial)
        },
        name: if tail.is_empty() {
            product.to_owned()
        } else {
            format!("{product} {tail}")
        },
    }
}

/// Open a radio for receiving. `rate` is the sample rate the mode wants
/// (`ModeInfo::source_rate`); the driver uses the nearest rate the radio has
/// and reports it in `Source::sample_rate`.
pub fn open(driver: &str, args: &str, rate: f64) -> Result<Box<dyn Source>> {
    if left_out(driver) {
        return Err(Error::Unsupported(format!(
            "radio driver \"{driver}\" is not in this build (the Android app has no SimTX; the F-Droid build has no driver that needs a closed library)"
        )));
    }
    let a = Args::parse(args);
    Ok(match driver {
        "hackrf" => match choice::chosen(&a)? {
            choice::VENDOR => Box::new(hackrf::vendor::open(&a, rate)?),
            _ => Box::new(hackrf::HackRfSource::open(&a, rate)?),
        },
        "rtlsdr" => rtlsdr::open(&a, rate)?,
        "airspy" => match choice::chosen(&a)? {
            choice::VENDOR => Box::new(hydrasdr::open_airspy(&a, rate)?),
            _ => Box::new(airspy::AirspySource::open(&a, rate)?),
        },
        "hydrasdr" => match choice::chosen(&a)? {
            choice::VENDOR => Box::new(hydrasdr::open(&a, rate)?),
            _ => Box::new(airspy::AirspySource::open_hydra(&a, rate)?),
        },
        "airspyhf" => match choice::chosen(&a)? {
            choice::VENDOR => Box::new(airspyhf::vendor::open(&a, rate)?),
            _ => Box::new(airspyhf::AirspyHfSource::open(&a, rate)?),
        },
        "spyserver" => Box::new(spyserver::SpyServerSource::open(&a, rate)?),
        "kiwisdr" => Box::new(kiwisdr::KiwiSource::open(&a, rate)?),
        "openwebrx" => Box::new(openwebrx::OpenWebRxSource::open(&a, rate)?),
        "sdrpp" => Box::new(sdrpp::SdrppSource::open(&a, rate)?),
        "tci" => Box::new(tci::TciSource::open(&a, rate)?),
        "iqstream" => Box::new(iqstream::IqStreamSource::open(&a, rate)?),
        "hermeslite2" | "hpsdr" => Box::new(hpsdr::HpsdrSource::open(&a, rate)?),
        "mirics" => Box::new(mirics::MiricsSource::open(&a, rate)?),
        "sdrplay" => Box::new(sdrplay::open(&a, rate)?),
        "soapy" => Box::new(soapy::open(args, rate)?),
        "rx888" => Box::new(rx888::Rx888Source::open(&a, rate)?),
        "funcube" => Box::new(funcube::FunCubeSource::open(&a, rate)?),
        "bladerf" => Box::new(bladerf::open(&a, rate)?),
        "usrp" => Box::new(usrp::open(&a, rate)?),
        "limesdr" => Box::new(limesdr::open(&a, rate)?),
        "fobos" => Box::new(fobos::open(&a, rate)?),
        "audio" => Box::new(soundcard::SoundCardSource::open(&a, rate)?),
        "bluefile" => Box::new(bluefile::BlueFileSource::open(&a, rate)?),
        "bandsim" => Box::new(open_band_sim(&a, rate)?),
        d if vendor::DRIVERS.contains(&d) => vendor::open(d, args, rate)?,
        "pluto" => Box::new(pluto::PlutoSource::open(&a, rate)?),
        "simtx" => Box::new(simtx::SimTxSource::open(&a, rate)?),
        _ => {
            return Err(Error::Unsupported(format!(
                "radio driver \"{driver}\" is not available"
            )));
        }
    })
}

/// The simulated radio of `rusty_air_sdr_source::band_sim`: "signals=MHz:dBFS[:kHz]/...",
/// "noise=dBFS", "center=MHz", "rate=Hz". With no signals, the demo set in
/// 390-600 MHz.
fn open_band_sim(a: &Args, rate: f64) -> Result<rusty_air_sdr_source::BandSimSource> {
    let sig = rusty_air_sdr_source::parse_signals(a.str_or("signals", rusty_air_sdr_source::DEMO_SIGNALS))?;
    let rate = a.num_or("rate", if rate > 0.0 { rate } else { 2.4e6 })?;
    let centre = a.num_or("center", 400.0)? * 1e6;
    let noise = a.num_or("noise", -75.0)? as f32;
    Ok(rusty_air_sdr_source::BandSimSource::new(rate, centre, &sig, noise))
}

/// Open a radio for transmitting (HackRF, ...).
pub fn open_sink(driver: &str, args: &str, rate: f64) -> Result<Box<dyn Sink>> {
    let a = Args::parse(args);
    Ok(match driver {
        "hackrf" => Box::new(hackrf::HackRfSink::open(&a, rate)?),
        "bluefile" => Box::new(bluefile::BlueFileSink::open(&a, rate)?),
        _ => {
            return Err(Error::Unsupported(format!(
                "radio driver \"{driver}\" cannot transmit"
            )));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_library_drivers_follow_the_fdroid_feature() {
        let fdroid = cfg!(feature = "fdroid");
        for d in CLOSED_LIBRARY_DRIVERS {
            assert!(ALL_DRIVERS.contains(d), "{d}");
            assert_eq!(drivers().contains(d), !fdroid, "{d}");
            assert_eq!(left_out(d), fdroid, "{d}");
        }
        assert!(drivers().contains(&"rtlsdr") && !left_out("mirics"));
        assert_eq!(left_out("simtx"), cfg!(target_os = "android"));
        if fdroid {
            assert!(matches!(open("sdrplay", "", 2.4e6), Err(Error::Unsupported(_))));
        }
    }

    #[test]
    fn unknown_driver_is_an_error() {
        assert!(matches!(
            open("nope", "", 2.4e6),
            Err(Error::Unsupported(_))
        ));
        assert!(matches!(
            open_sink("nope", "", 2.4e6),
            Err(Error::Unsupported(_))
        ));
        for d in list_devices() {
            assert!(drivers().contains(&d.driver.as_str()));
        }
    }

    #[test]
    fn missing_usb_radio_is_a_device_error() {
        // no radios in CI; on a developer's machine a serial that no radio has
        assert!(matches!(
            open("hackrf", "serial=zzzz", 10e6),
            Err(Error::Device(_))
        ));
        assert!(open_sink("hackrf", "serial=zzzz", 10e6).is_err());
    }
}
