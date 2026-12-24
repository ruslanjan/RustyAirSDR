// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Ettus USRPs (B200, B210, B200mini, B205mini on USB; USRP2, N2xx, X3xx,
//! N3xx, E3xx on the network) through UHD, which the user installs (loaded
//! at run time; not shipped). Port of the receive side of
//! `legacy/core/src/source/source_usrp.cpp`. Receive only: this crate never
//! looks up UHD's transmit functions. A USRP has no switchable RF amplifier.
//!
//! Arguments: UHD's own device arguments (`serial=`, `addr=`, `type=`,
//! `name=`, `recv_buff_size=` ...) pass through to UHD, and these are ours:
//! `channel=` (0 = RF A, 1 = RF B of a B210), `antenna=` (RX2, TX/RX ...),
//! `rate=`, `gain=` (dB), `freq=`, `bw=` (Hz), `ppm=`, `wire=sc16|sc8`,
//! `clock=internal|external|gpsdo`, `time=none|external|gpsdo|mimo`.

pub mod api;
mod feed;
pub mod ffi;
pub mod images;
mod setup;
mod source;
mod stream;
#[cfg(test)]
mod tests;

pub use source::{Options, UsrpSource};
use std::sync::Mutex;

/// What the user does to get UHD.
pub const INSTALL_HINT: &str = "Install UHD from Ettus (files.ettus.com/binaries/uhd, or your package manager: \
     libuhd on Linux, uhd on Homebrew), then run uhd_images_downloader once";

/// The note for a USRP that cannot be used because UHD is missing.
pub fn install_note(what: &str) -> String {
    format!("{what} needs UHD, which is not installed. {INSTALL_HINT}")
}

/// A radio UHD offers: the driver arguments that open it, and its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Radio {
    pub args: String,
    pub name: String,
}

/// The value of `key` in a UHD device address ("type=b200,serial=31,product=B210").
pub fn field<'a>(addr: &'a str, key: &str) -> &'a str {
    addr.split(',')
        .filter_map(|p| p.split_once('='))
        .find(|(k, _)| k.trim() == key)
        .map_or("", |(_, v)| v.trim())
}

/// The list entry of a device address that `uhd_usrp_find` returned. The
/// arguments are one `key=value` (the serial, else the network address), so
/// that the app knows the radio again among saved arguments.
pub fn radio_of(addr: &str) -> Radio {
    let serial = field(addr, "serial");
    let product = match (field(addr, "product"), field(addr, "type")) {
        ("", "") => "USRP".to_owned(),
        ("", t) => format!("USRP {t}"),
        (p, _) => format!("USRP {p}"),
    };
    let (args, tag) = match (serial, field(addr, "addr")) {
        ("", "") => (String::new(), String::new()),
        ("", a) => (format!("addr={a}"), a.to_owned()),
        (s, _) => (
            format!("serial={s}"),
            rusty_air_sdr_core::serial_tail(s).to_owned(),
        ),
    };
    Radio {
        name: if tag.is_empty() {
            product
        } else {
            format!("{product} {tag}")
        },
        args,
    }
}

/// The radios open in this program: UHD's search skips a USB USRP that is
/// in use, so these are added to the list.
static IN_USE: Mutex<Vec<Radio>> = Mutex::new(Vec::new());

pub(crate) fn mark_in_use(r: &Radio, on: bool) {
    let mut v = feed::lock(&IN_USE);
    v.retain(|x| x != r);
    if on {
        v.push(r.clone());
    }
}

/// The USB USRPs (B2xx) UHD finds now, and those open in this program;
/// empty when UHD is not installed. Network USRPs are not searched for
/// (the search broadcasts on every network and waits): they are opened by
/// `addr=`. Can take about a second (UHD loads a B2xx's firmware).
pub fn list() -> Vec<Radio> {
    let Some(a) = api::api() else {
        return Vec::new();
    };
    // UHD loads a B2xx's firmware while it searches
    let mut hint = vec![("type".to_owned(), "b200".to_owned())];
    images::add(&mut hint, None);
    let hint: Vec<String> = hint.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let mut v: Vec<Radio> = a
        .find(&hint.join(","))
        .iter()
        .map(|s| radio_of(s))
        .collect();
    for r in feed::lock(&IN_USE).iter() {
        if !v.iter().any(|x| x.args == r.args) {
            v.push(r.clone());
        }
    }
    v
}

/// UHD's device arguments for `pairs` (ours already taken out): a network
/// USRP gets the larger socket buffers UHD's manual recommends, a B2xx more
/// USB frames, unless the user set them.
pub fn device_args(pairs: &[(String, String)]) -> String {
    let mut v: Vec<String> = pairs.iter().map(|(k, val)| format!("{k}={val}")).collect();
    let has = |k: &str| pairs.iter().any(|(x, _)| x == k);
    let ty = pairs
        .iter()
        .find(|(k, _)| k == "type")
        .map_or("", |(_, v)| v.as_str());
    let net =
        has("addr") || has("resource") || ["usrp2", "x300", "n3xx", "e3xx", "mpmd"].contains(&ty);
    if net {
        if cfg!(target_os = "linux") && !has("recv_buff_size") {
            v.push("recv_buff_size=50000000".into());
        }
        if !has("num_recv_frames") {
            v.push("num_recv_frames=512".into());
        }
    } else if ty == "b200" && !has("num_recv_frames") {
        v.push("num_recv_frames=128".into());
    }
    v.join(",")
}
