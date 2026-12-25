// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! SimTX (<https://simtx.net>), a free multiplayer radio simulator: the IQ that a SimTX game server
//! simulates at a place in its world (port of OnAir's `source_simtx.cpp`). An anonymous receiver
//! session with an ad-hoc site, TLS to the game server (argon.simtx.net:5556 by default). A retune
//! is one ReceiverRetune frame; a new sample rate is a new source (the engine opens it again).
//! Nothing is transmitted: SimTX is a game, and nothing here touches a radio.
//!
//! Arguments: `host=name:port` (default argon.simtx.net:5556), `call=` (the callsign other
//! players see; empty: RustyAirSDR), `lat=` and `lon=` (degrees; both 0 or missing: the centre of
//! Budapest, never the user's own location), `antenna=` (DIPOLE, VERTICAL, YAGI_3EL, ...),
//! `height=` (antenna height, m), `freq=` (Hz, the first centre), `plain=1` (no TLS, a development
//! server on this computer only).
//!
//! Also here: [`stations::StationPoller`] (who transmits in SimTX now) and the protocol
//! ([`proto`]). SimTX's own app can also serve its receiver as rtl_tcp (Start RX: 127.0.0.1:1234;
//! the public argon.simtx.net:1240): the rtl_tcp source takes that without this driver.

pub mod conn;
pub mod proto;
pub mod stations;

use crate::args::Args;
use crate::feed::{self, Feed, Reader, lock};
use conn::{Conn, is_wait};
use proto::{Kind, Next};
use rusty_air_sdr_core::{Complex32, Error, Hz, Result, Source};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// No frame for this long: the session is taken as lost (the server sends a block every 40 ms).
const STALL: Duration = Duration::from_secs(4);

/// The simulated antennas a receiver can have: the protocol's name and the name to show.
pub const ANTENNAS: [(&str, &str); 9] = [
    ("DIPOLE", "Dipole"),
    ("INVERTED_V", "Inverted V"),
    ("VERTICAL", "Vertical"),
    ("MONOPOLE", "Monopole"),
    ("YAGI_3EL", "Yagi (3 elements)"),
    ("YAGI_5EL", "Yagi (5 elements)"),
    ("LOOP", "Loop"),
    ("LONGWIRE", "Long wire"),
    ("BEVERAGE", "Beverage"),
];

/// A rate the server takes (24 k to 2.4 Msps, whole samples per second); 240 k when none is asked.
pub fn simtx_rate(want: f64) -> u32 {
    let w = if want.is_finite() && want > 0.0 {
        want
    } else {
        240_000.0
    };
    w.clamp(f64::from(proto::MIN_RATE), f64::from(proto::MAX_RATE))
        .round() as u32
}

/// The version sent in the hello.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What a session asks for (all but the centre fixed for the life of the source).
#[derive(Debug, Clone)]
struct Config {
    host: String,
    port: u16,
    plain: bool,
    start: proto::ReceiverStart,
}

impl Config {
    fn from_args(a: &Args, rate: f64) -> Result<Config> {
        let (host, port) = match a.get("host") {
            Some(_) => a.host_port(proto::DEFAULT_PORT)?,
            None => (proto::DEFAULT_HOST.to_owned(), proto::DEFAULT_PORT),
        };
        let mut lat = a.num_or("lat", 0.0)?.clamp(-90.0, 90.0);
        let mut lon = a.num_or("lon", 0.0)?.clamp(-180.0, 180.0);
        if lat == 0.0 && lon == 0.0 {
            (lat, lon) = (proto::DEFAULT_LAT, proto::DEFAULT_LON); // never the user's own location
        }
        let antenna = a.str_or("antenna", "DIPOLE").to_ascii_uppercase();
        if !ANTENNAS.iter().any(|x| x.0 == antenna) {
            return Err(Error::Format(format!("SimTX has no antenna \"{antenna}\"")));
        }
        let sample_rate = simtx_rate(a.num_or("rate", rate)?);
        Ok(Config {
            host,
            port,
            plain: a.flag("plain")?.unwrap_or(false),
            start: proto::ReceiverStart {
                callsign: a.str_or("call", "").to_owned(),
                lat_deg: lat,
                lon_deg: lon,
                antenna,
                antenna_height_m: a.num_or("height", 10.0)?.clamp(1.0, 300.0) as f32,
                center_hz: a.num_or("freq", 100e6)?.max(0.0),
                bandwidth_hz: sample_rate as f32,
                sample_rate,
                ..proto::ReceiverStart::default()
            },
        })
    }

    fn addr(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

struct Shared {
    cfg: Config,
    /// The centre the user asks for (f64 bits).
    want_hz: AtomicU64,
    /// The rate the server streams at (f64 bits).
    rate: AtomicU64,
    /// The socket of the session now, so that a stop ends a waiting read at once.
    sock: Mutex<Option<TcpStream>>,
}

/// A session that is streaming: the connection and what came with the start.
struct Started {
    conn: Conn,
    framer: proto::Framer,
    /// IQ frames that came before the start was complete.
    pending: Vec<Vec<u8>>,
    format: u32,
    sent_hz: f64,
}

/// Why a start failed; `retry`: the next try may work (a lost connection, a busy server).
struct Failed {
    why: String,
    retry: bool,
}

fn failed(why: impl Into<String>, retry: bool) -> Failed {
    Failed {
        why: why.into(),
        retry,
    }
}

/// Reads the next whole frame within `limit`; Err on a closed connection, a bad frame or the time.
fn read_frame(
    conn: &mut Conn,
    fr: &mut proto::Framer,
    body: &mut Vec<u8>,
    limit: Duration,
    stop: &dyn Fn() -> bool,
) -> std::result::Result<(), String> {
    let since = Instant::now();
    let mut b = [0u8; 65536];
    loop {
        match fr.next(body) {
            Next::Frame => return Ok(()),
            Next::Bad => return Err("the server sent a frame that could not be read".into()),
            Next::More => {}
        }
        if stop() {
            return Err("stopped".into());
        }
        match conn.read(&mut b) {
            Ok(0) => return Err("the server closed the connection".into()),
            Ok(n) => fr.feed(&b[..n]),
            Err(e) if is_wait(&e) => {
                if since.elapsed() > limit {
                    return Err(format!(
                        "nothing from the server for {:.0} s",
                        limit.as_secs_f32()
                    ));
                }
            }
            Err(e) => return Err(format!("the connection failed: {e}")),
        }
    }
}

/// Connects, says hello and starts the receiver at `center_hz`.
fn start(
    cfg: &Config,
    center_hz: f64,
    stop: &dyn Fn() -> bool,
    sock: &Mutex<Option<TcpStream>>,
) -> std::result::Result<(Started, u32), Failed> {
    let mut conn = Conn::open(&cfg.host, cfg.port, cfg.plain).map_err(|e| {
        let fin = e.contains("only allowed") || e.contains("not a server name");
        failed(e, !fin)
    })?;
    *lock(sock) = conn.socket();
    let mut rs = cfg.start.clone();
    rs.center_hz = center_hz.max(0.0);
    let mut hello = proto::preface().to_vec();
    hello.extend(proto::hello_frame(
        proto::Role::Receiver,
        proto::CLIENT_NAME,
        VERSION,
        &[],
        proto::PROTOCOL_REVISION,
        "",
    ));
    hello.extend(proto::receiver_start_frame(&rs));
    conn.write_all(&hello)
        .and_then(|()| conn.flush())
        .map_err(|e| failed(format!("the connection dropped: {e}"), true))?;
    // the hello result, then the session status and the stream descriptor (the start may follow the hello at once)
    let (mut accepted, mut bound, mut described) = (false, false, false);
    let mut fr = proto::Framer::default();
    let mut body = Vec::new();
    let mut pending = Vec::new();
    let mut rate = 0u32;
    let mut format = proto::SampleFormat::Int16 as u32;
    while !(accepted && bound && described) {
        read_frame(&mut conn, &mut fr, &mut body, conn::CONNECT, stop)
            .map_err(|e| failed(format!("during the start: {e}"), true))?;
        let m = proto::parse_server_frame(&body)
            .ok_or_else(|| failed("a frame from the server could not be read", false))?;
        match m.kind {
            Kind::Hello => {
                if m.status != 1 {
                    let t = if m.text.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", m.text)
                    };
                    return Err(failed(
                        format!("{}{t}", proto::hello_status_text(m.status)),
                        m.status == 7,
                    ));
                }
                accepted = true;
            }
            Kind::Status => match m.status {
                proto::state::REJECTED | proto::state::ENDED => {
                    let t = if m.text.is_empty() {
                        String::new()
                    } else {
                        format!(": {}", m.text)
                    };
                    return Err(failed(format!("the receiver was refused{t}"), false));
                }
                proto::state::BOUND => bound = true,
                _ => {}
            },
            Kind::Descriptor => {
                described = true;
                rate = m.sample_rate;
                format = m.format;
            }
            Kind::Error => {
                let t = if m.text.is_empty() {
                    format!("error {}", m.status)
                } else {
                    m.text.clone()
                };
                return Err(failed(t, false));
            }
            Kind::Iq => {
                pending.push(body.clone()); // a block before the descriptor: kept for the stream
                bound = true;
                described = true;
            }
            _ => {}
        }
    }
    let rate = if rate > 0 { rate } else { rs.sample_rate };
    log::info!(
        "SimTX: receiving from {} at {:.6} MHz, {rate} samples/s",
        cfg.addr(),
        rs.center_hz / 1e6
    );
    Ok((
        Started {
            conn,
            framer: fr,
            pending,
            format,
            sent_hz: rs.center_hz,
        },
        rate,
    ))
}

/// One streaming session: IQ into the feed, retunes out, until it ends.
fn stream(sh: &Shared, feed: &Feed, mut st: Started) -> std::result::Result<(), (String, bool)> {
    let mut out = Vec::new();
    let mut last_seq = 0u64;
    let mut req = 0i64;
    let mut streamed = false;
    let stop = || feed.stopping();
    let mut handle =
        |body: &[u8], st: &mut Started, streamed: &mut bool| -> std::result::Result<(), String> {
            let m = proto::parse_server_frame(body)
                .ok_or("a frame from the server could not be read")?;
            match m.kind {
                Kind::Iq => {
                    if m.sequence > 0 && last_seq > 0 && m.sequence > last_seq + 1 {
                        feed.lost
                            .fetch_add(m.sequence - last_seq - 1, Ordering::Relaxed);
                    }
                    if m.sequence > 0 {
                        last_seq = m.sequence;
                    }
                    proto::iq_to_complex(m.samples, m.scale, st.format, &mut out);
                    feed.push(&out);
                    *streamed = true;
                }
                Kind::Descriptor => st.format = m.format,
                Kind::Status
                    if m.status == proto::state::ENDED || m.status == proto::state::REJECTED =>
                {
                    return Err(if m.text.is_empty() {
                        "the session ended".into()
                    } else {
                        format!("the session ended: {}", m.text)
                    });
                }
                Kind::Error => {
                    log::warn!("SimTX: error {} {}", m.status, m.text);
                    if m.request_id == 0 {
                        return Err(format!("the server ended the connection: {}", m.text)); // 0: the connection as a whole
                    }
                }
                _ => {}
            }
            Ok(())
        };
    for b in std::mem::take(&mut st.pending) {
        handle(&b, &mut st, &mut streamed).map_err(|e| (e, streamed))?;
    }
    let mut body = Vec::new();
    let mut last = Instant::now();
    loop {
        if feed.stopping() {
            st.conn.shutdown();
            return Ok(());
        }
        let want = f64::from_bits(sh.want_hz.load(Ordering::Relaxed));
        if (want - st.sent_hz).abs() >= 0.5 {
            req += 1;
            let f = proto::retune_frame(want, req);
            st.conn
                .write_all(&f)
                .and_then(|()| st.conn.flush())
                .map_err(|e| (format!("the connection dropped: {e}"), streamed))?;
            st.sent_hz = want;
        }
        // one poll of the socket at most, so that a retune goes out within about 100 ms
        let mut fr = std::mem::take(&mut st.framer);
        let r = read_frame(&mut st.conn, &mut fr, &mut body, conn::POLL, &stop);
        st.framer = fr;
        match r {
            Ok(()) => {
                handle(&body, &mut st, &mut streamed).map_err(|e| (e, streamed))?;
                last = Instant::now();
            }
            Err(e) if e.starts_with("nothing from the server") => {
                if last.elapsed() > STALL {
                    return Err((
                        format!("no samples for {:.0} s", STALL.as_secs_f32()),
                        streamed,
                    ));
                }
            }
            Err(e) if e == "stopped" => return Ok(()),
            Err(e) => return Err((e, streamed)),
        }
    }
}

/// A SimTX game server as a source.
pub struct SimTxSource {
    sh: Arc<Shared>,
    reader: Reader,
}

impl SimTxSource {
    pub fn open(args: &Args, rate: f64) -> Result<SimTxSource> {
        let cfg = Config::from_args(args, rate)?;
        let addr = cfg.addr();
        let sh = Arc::new(Shared {
            want_hz: AtomicU64::new(cfg.start.center_hz.to_bits()),
            rate: AtomicU64::new(f64::from(cfg.start.sample_rate).to_bits()),
            sock: Mutex::new(None),
            cfg,
        });
        // the first start here, so that a wrong address or a refusal is told at once
        let (first, r) = start(&sh.cfg, sh.cfg.start.center_hz, &|| false, &sh.sock)
            .map_err(|f| Error::Device(format!("SimTX {addr}: {}", f.why)))?;
        sh.rate.store(f64::from(r).to_bits(), Ordering::Relaxed);
        let name = if sh.cfg.host == proto::DEFAULT_HOST {
            "SimTX (game world)".to_owned()
        } else {
            format!("SimTX {addr}")
        };
        let feed = Feed::new(name, feed::DEFAULT_QUEUE);
        let s2 = Arc::clone(&sh);
        let mut first = Some(first);
        let reader = Reader::spawn(feed, "rusty-air-sdr-simtx", move |feed| {
            crate::net::reconnect_loop(&feed, 5, |f| {
                let st = match first.take() {
                    Some(st) => st,
                    None => {
                        let hz = f64::from_bits(s2.want_hz.load(Ordering::Relaxed));
                        let stop = || f.stopping();
                        match start(&s2.cfg, hz, &stop, &s2.sock) {
                            Ok((st, _)) => st,
                            Err(e) if e.retry => return Err((e.why, false)),
                            Err(e) => {
                                f.fail(e.why);
                                return Ok(());
                            }
                        }
                    }
                };
                let r = stream(&s2, f, st);
                if r.is_err() && !f.stopping() {
                    log::warn!("SimTX: lost the connection to {}", s2.cfg.addr());
                }
                r
            });
            if let Some(s) = lock(&s2.sock).take() {
                let _ = s.shutdown(std::net::Shutdown::Both);
            }
        })?;
        Ok(SimTxSource { sh, reader })
    }

    /// IQ blocks the server dropped (sequence gaps).
    pub fn lost_blocks(&self) -> u64 {
        self.reader.feed.lost.load(Ordering::Relaxed)
    }
}

impl Drop for SimTxSource {
    fn drop(&mut self) {
        self.reader.feed.request_stop();
        if let Some(s) = lock(&self.sh.sock).as_ref() {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
        self.reader.stop();
    }
}

impl Source for SimTxSource {
    fn sample_rate(&self) -> f64 {
        f64::from_bits(self.sh.rate.load(Ordering::Relaxed))
    }

    fn center_frequency(&self) -> Hz {
        f64::from_bits(self.sh.want_hz.load(Ordering::Relaxed))
    }

    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        let f = if f.is_finite() { f.max(0.0) } else { 0.0 };
        self.sh.want_hz.store(f.to_bits(), Ordering::Relaxed); // the reader thread sends the retune
        Ok(f)
    }

    /// The simulated receiver has no gain to set.
    fn gain_control(&self) -> Option<rusty_air_sdr_core::GainControl> {
        Some(rusty_air_sdr_core::GainControl::fixed())
    }

    fn set_gain(&mut self, _db: Option<f32>) -> Result<()> {
        Ok(())
    }

    fn read(&mut self, out: &mut [Complex32]) -> Result<usize> {
        self.reader.feed.read(out)
    }

    fn is_realtime(&self) -> bool {
        true
    }

    fn describe(&self) -> String {
        self.reader.feed.describe(&format!(
            "{:.3} Msps, simulated, nothing is transmitted",
            self.sample_rate() / 1e6
        ))
    }

    fn sample_rates(&self) -> Vec<f64> {
        [24e3, 48e3, 96e3, 192e3, 240e3, 480e3, 960e3, 1.2e6, 2.4e6].to_vec()
    }
}

#[cfg(test)]
mod tests;
