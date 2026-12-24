// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! `use=vendor`: the Fobos SDR through RigExpert's own library (crate
//! `rusty-air-sdr-fobos`, loaded at run time). The radio is found by its
//! serial among the radios the library lists; the agile library is asked
//! first, then the stock one (each lists only its firmware).

use super::source::{Post, Radio, Streamer};
use super::{Config, FobosSource};
use crate::feed::{Feed, Reader, lock};
use rusty_air_sdr_core::{Complex32, Error, Result};
use rusty_air_sdr_fobos::{Device, Flavour, INSTALL_HINT, lib};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Ok when one of RigExpert's libraries loads.
pub fn status() -> std::result::Result<(), String> {
    if lib(Flavour::Agile).is_some() || lib(Flavour::Stock).is_some() {
        Ok(())
    } else {
        Err(format!("Not installed: {INSTALL_HINT}"))
    }
}

fn readable(s: &str) -> bool {
    !s.is_empty() && s.chars().any(|c| c != 'X')
}

fn err(e: String) -> Error {
    Error::Device(format!("Fobos SDR (RigExpert library): {e}"))
}

/// Finds and opens the radio: by serial (its end), else the `index`-th of
/// all the libraries list.
fn find(serial: Option<&str>, index: usize) -> Result<Device> {
    let libs: Vec<_> = [Flavour::Agile, Flavour::Stock]
        .into_iter()
        .filter_map(lib)
        .collect();
    if libs.is_empty() {
        return Err(Error::Unsupported(format!(
            "Fobos SDR: RigExpert's library is not installed; {INSTALL_HINT}, or pick the built-in driver"
        )));
    }
    let mut seen = 0;
    let mut busy = false;
    for l in libs {
        let serials = l.serials();
        for (i, s) in serials.iter().enumerate() {
            busy |= !readable(s);
            let hit = match serial {
                Some(want) => readable(s) && crate::usb::serial_matches(s, want),
                None => seen == index,
            };
            seen += 1;
            if hit {
                return l.open(i as u32).map_err(|e| {
                    err(format!("cannot open the radio ({e}): it is in use by another program, unplugged, or has no WinUSB / libusb access"))
                });
            }
        }
    }
    Err(Error::Device(match (seen, busy) {
        (0, _) => {
            "Fobos SDR: RigExpert's library sees no radio (unplugged, or no WinUSB / libusb access)"
                .to_owned()
        }
        (_, true) => "Fobos SDR: the radio is not free (another program has it)".to_owned(),
        _ => "Fobos SDR: RigExpert's library does not list this radio".to_owned(),
    }))
}

pub fn open(serial: Option<&str>, index: usize, cfg: Config) -> Result<FobosSource> {
    let dev = Arc::new(find(serial, index)?);
    let (hw, fw, product, sn) = dev.board();
    let flavour = dev.lib().flavour;
    let tail = rusty_air_sdr_core::serial_tail(&sn);
    let name = format!(
        "{} {tail} (RigExpert library)",
        if product.is_empty() {
            "Fobos SDR"
        } else {
            &product
        }
    )
    .replace("  ", " ");
    let mut rates = dev.rates();
    if rates.is_empty() {
        rates = super::agile::RATES_3.to_vec();
        rates.sort_by(f64::total_cmp);
    }
    let radio = VendorRadio {
        dev: Arc::clone(&dev),
        hw,
        fw,
        rates,
        flavour,
    };
    FobosSource::start(Box::new(radio), Box::new(VendorStreamer { dev }), name, cfg)
}

struct VendorRadio {
    dev: Arc<Device>,
    hw: String,
    fw: String,
    rates: Vec<f64>,
    flavour: Flavour,
}

impl Radio for VendorRadio {
    fn rates(&self) -> Vec<f64> {
        self.rates.clone()
    }

    fn info(&self) -> String {
        format!(
            "hardware {}, firmware {}, through {}",
            self.hw,
            self.fw,
            self.dev.lib().path
        )
    }

    fn set_rate(&mut self, hz: f64) -> Result<f64> {
        self.dev.set_rate(hz).map_err(err)
    }

    fn set_direct(&mut self, on: bool) -> Result<()> {
        self.dev.set_direct(on).map_err(err)
    }

    fn set_freq(&mut self, hz: f64) -> Result<f64> {
        self.dev.set_freq(hz).map_err(err)
    }

    fn set_gain(&mut self, lna: u8, vga: u8) -> Result<()> {
        self.dev.set_gain(lna, vga).map_err(err)
    }

    fn set_clock(&mut self, external: bool) -> Result<()> {
        match self.dev.set_clock(external).map_err(err)? {
            false if external => Err(err("this library version has no clock switch".into())),
            _ => Ok(()),
        }
    }

    // the library starts and stops its stream in read_async
    fn start(&mut self) -> Result<()> {
        Ok(())
    }

    fn stop(&mut self) {}

    // closed when the last handle goes (after the stream thread has ended)
    fn close(&mut self) {}

    fn agile(&self) -> bool {
        self.flavour == Flavour::Agile
    }

    fn band_swap(&self) -> bool {
        false
    }
}

struct VendorStreamer {
    dev: Arc<Device>,
}

impl Streamer for VendorStreamer {
    fn open(&mut self, feed: Arc<Feed>, post: Arc<Mutex<Post>>) -> Result<Reader> {
        let dev = Arc::clone(&self.dev);
        Reader::spawn(feed, "rusty-air-sdr-fobos-lib", move |feed| {
            let alive = Mutex::new(Instant::now());
            let stop = AtomicBool::new(false);
            let mut out: Vec<Complex32> = Vec::new();
            std::thread::scope(|s| {
                // ends the stream when the source stops or when it stalls
                s.spawn(|| {
                    while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                        let quiet = lock(&alive).elapsed();
                        if feed.stopping() || quiet > Duration::from_secs(3) {
                            if !feed.stopping() {
                                feed.fail("no samples for 3.0 s");
                            }
                            stop.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                });
                let r = dev.stream(&stop, &alive, &mut |iq: &[f32]| {
                    out.clear();
                    lock(&post).push(iq, &mut out);
                    feed.push(&out);
                });
                if !feed.stopping() {
                    feed.fail(match r {
                        Ok(()) => "the library's stream ended".to_owned(),
                        Err(e) => format!("the library's stream ended: {e}"),
                    });
                }
                stop.store(true, std::sync::atomic::Ordering::Relaxed);
            });
        })
    }
}
