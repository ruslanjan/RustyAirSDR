// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The built-in driver (`use=rust`): where the radio is (USB or TCP), the
//! IIOD connections to it, and the context check before the set-up of
//! [`PlutoSource::start`].

use super::{DEFAULT_HOST, PlutoSource, RX, dev_err, iiod, link, xml};
use crate::args::Args;
use crate::feed::ByteStream;
use rusty_air_sdr_core::{Error, Result};

/// Where the built-in driver reaches the radio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Usb {
        serial: Option<String>,
        fallback: bool,
    },
    Net {
        host: String,
        port: u16,
    },
}

/// Reads `uri=`, `host=` and `serial=`; `usb_found`: a Pluto is on USB now.
pub fn place(args: &Args, usb_found: bool) -> Result<Place> {
    let uri = args.get("uri").map(str::trim).unwrap_or("");
    let host = if let Some(h) = uri.strip_prefix("ip:") {
        Some(h.to_owned())
    } else {
        args.get("host").map(str::to_owned)
    };
    if let Some(h) = host.filter(|h| !h.trim().is_empty()) {
        let (h, p) = crate::args::split_host_port(h.trim());
        let port = match p {
            Some(p) => p
                .parse()
                .map_err(|_| Error::Format(format!("PlutoSDR: bad port \"{p}\"")))?,
            None => iiod::PORT,
        };
        return Ok(Place::Net {
            host: h.to_owned(),
            port,
        });
    }
    let serial = args
        .get("serial")
        .map(str::to_owned)
        .filter(|s| !s.is_empty());
    if serial.is_some() || uri.starts_with("usb") || usb_found {
        let fallback = serial.is_none() && !uri.starts_with("usb");
        return Ok(Place::Usb { serial, fallback });
    }
    Ok(Place::Net {
        host: DEFAULT_HOST.into(),
        port: iiod::PORT,
    })
}

impl super::Ctl for iiod::Iiod {
    fn read(
        &mut self,
        dev: &str,
        chan: Option<(&str, bool)>,
        attr: &str,
    ) -> std::result::Result<String, String> {
        self.read_attr(dev, chan, attr)
    }
    fn write(
        &mut self,
        dev: &str,
        chan: Option<(&str, bool)>,
        attr: &str,
        v: &str,
    ) -> std::result::Result<(), String> {
        self.write_attr(dev, chan, attr, v)
    }
}

/// Opens the command connection, reads the context, then hands the stream
/// connection to [`PlutoSource::start`].
fn start_iiod(
    name: String,
    detail: String,
    rate: f64,
    ctl_link: Box<dyn iiod::Link>,
    data_link: impl FnOnce() -> Result<Box<dyn iiod::Link>> + 'static,
) -> Result<PlutoSource> {
    let mut io = iiod::Iiod::new(ctl_link);
    let text = io
        .print()
        .map_err(|e| dev_err(&name, "not an IIO server", e))?;
    let ctx = xml::Context::parse(&text).map_err(|e| dev_err(&name, "not an IIO server", e))?;
    let rx = ctx.device(RX).ok_or_else(|| {
        Error::Device(format!(
            "{name}: this IIO device is not a PlutoSDR (no {RX})"
        ))
    })?;
    let (Some((bi, ci)), Some((bq, _))) =
        (rx.channel("voltage0", false), rx.channel("voltage1", false))
    else {
        return Err(Error::Device(format!(
            "{name}: the receiver has no I/Q channels"
        )));
    };
    if ci.storage_bytes() != Some(2) {
        return Err(Error::Device(format!(
            "{name}: unknown sample format \"{}\"",
            ci.format
        )));
    }
    let (rx_id, mask) = (rx.id.clone(), rx.mask(&[bi, bq]));
    let model = ctx.attr("hw_model").unwrap_or("PlutoSDR").to_owned();
    let detail = format!("{model}, {detail}");
    let n2 = name.clone();
    PlutoSource::start(
        name,
        detail,
        Box::new(io),
        rate,
        Box::new(move |samples| {
            let mut d = iiod::Iiod::new(data_link()?);
            d.open(&rx_id, samples, &mask)
                .map_err(|e| dev_err(&n2, "cannot open the sample stream", e))?;
            Ok((
                Box::new(d.into_stream(&rx_id, samples * 4)) as Box<dyn ByteStream>,
                None,
            ))
        }),
    )
}

fn open_net(host: &str, port: u16, rate: f64) -> Result<PlutoSource> {
    let name = format!("PlutoSDR {host}");
    let ctl =
        link::TcpLink::connect(host, port).map_err(|e| dev_err(&name, "cannot connect", e))?;
    let (h, n) = (host.to_owned(), name.clone());
    start_iiod(
        name,
        format!("network {host}:{port}"),
        rate,
        Box::new(ctl),
        move || {
            Ok(Box::new(
                link::TcpLink::connect(&h, port).map_err(|e| dev_err(&n, "cannot connect", e))?,
            ) as Box<dyn iiod::Link>)
        },
    )
}

fn open_usb(f: &crate::usb::Found, rate: f64) -> Result<PlutoSource> {
    let tail = rusty_air_sdr_core::serial_tail(&f.serial);
    let name = format!("PlutoSDR {tail}").trim_end().to_owned();
    let iio = link::UsbIio::open(f, &name)?;
    let ctl = iio.pipe(0, 1, 16 * 1024)?;
    start_iiod(name, "USB".into(), rate, Box::new(ctl), move || {
        Ok(Box::new(iio.pipe(1, 8, 256 * 1024)?) as Box<dyn iiod::Link>)
    })
}

pub fn open(args: &Args, rate: f64) -> Result<PlutoSource> {
    let found = crate::usb::find(&link::USB_IDS);
    match place(args, !found.is_empty())? {
        Place::Net { host, port } => open_net(&host, port, rate),
        Place::Usb { serial, fallback } => {
            let usb = crate::usb::pick(&found, serial.as_deref(), 0, "PlutoSDR")
                .and_then(|f| open_usb(f, rate));
            match usb {
                Err(e) if fallback => open_net(DEFAULT_HOST, iiod::PORT, rate)
                    .map_err(|e2| Error::Device(format!("{e}; over the network: {e2}"))),
                r => r,
            }
        }
    }
}
