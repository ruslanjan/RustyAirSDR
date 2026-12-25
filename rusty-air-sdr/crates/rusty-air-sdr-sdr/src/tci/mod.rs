// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! TCI client, receive only (port of `core/src/source/source_tci.cpp`): the
//! Transceiver Control Interface of ExpertSDR3 (spec 1.9 to 2.1) over a
//! WebSocket (port 50001). Text messages hold commands `name:arg,arg;`;
//! binary messages hold stream blocks: a 64-byte header (16 little-endian
//! u32: receiver, sample rate, format, codec, crc, length, type, channels,
//! reserved) and the samples. Type 0 is IQ, type 1 receiver audio.
//! Formats: 0 int16, 1 int24, 2 int32, 3 float32.
//!
//! Some servers give no IQ: wfview has no IQ stream at all, and AetherSDR
//! refuses `iq_start` with `iq_stop` when its radio has none (an IC-7300,
//! say). Both are asked for at connect; when no IQ comes, the receiver
//! audio (48 kHz) is turned into IQ centred on the dial (see [`AudioIq`]),
//! so the audio band of the radio's mode is what the app sees.
//!
//! Only these commands are sent: `iq_samplerate`, `dds`, `vfo`,
//! `iq_start`, `iq_stop`, `audio_samplerate`, `audio_stream_sample_type`,
//! `audio_stream_channels`, `audio_start`, `audio_stop`, and `start` once
//! when the server says `stop;`. No transmit command is ever sent.
//!
//! Arguments: `host=name:port`, `rx=` (receiver, 0 by default).

use crate::args::Args;
use crate::feed::{Feed, Reader, lock};
use crate::net::{self, WsClient, WsMsg, WsWriter};
use rusty_air_sdr_core::{Complex32, Error, Hz, Result, Source};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

mod audio;
pub use audio::{AudioIq, audio_block, lower_sideband};

pub const DEFAULT_PORT: u16 = 50001;
pub const RATES: [f64; 4] = [48_000.0, 96_000.0, 192_000.0, 384_000.0];
pub const HEADER: usize = 64;

/// The commands of a text message: (name lower case, arguments).
pub fn parse_commands(text: &str) -> Vec<(String, Vec<String>)> {
    text.split(';')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(|c| match c.split_once(':') {
            Some((n, a)) => (
                n.trim().to_ascii_lowercase(),
                a.split(',').map(|x| x.trim().to_owned()).collect(),
            ),
            None => (c.to_ascii_lowercase(), Vec::new()),
        })
        .collect()
}

/// The smallest TCI rate at or above `want` (384 kHz when none is).
pub fn pick_rate(want: f64) -> f64 {
    RATES
        .iter()
        .copied()
        .find(|&r| r >= want * 0.999)
        .unwrap_or(RATES[3])
}

/// Stream types of a binary message (TCI `type` field).
pub const IQ_STREAM: u32 = 0;
pub const RX_AUDIO_STREAM: u32 = 1;

/// The header fields of a stream block that are used here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockHead {
    pub receiver: u32,
    pub rate: u32,
    pub format: u32,
    pub kind: u32,
    pub channels: u32,
}

/// The header of a stream block; None when the message is not one.
pub fn block_head(m: &[u8]) -> Option<BlockHead> {
    if m.len() < HEADER {
        return None;
    }
    let w = |k: usize| u32::from_le_bytes([m[4 * k], m[4 * k + 1], m[4 * k + 2], m[4 * k + 3]]);
    let h = BlockHead {
        receiver: w(0),
        rate: w(1),
        format: w(2),
        kind: w(6),
        channels: w(7),
    };
    (h.format <= 3).then_some(h)
}

/// The sample values of a stream block in format `fmt` (-1 to 1).
fn values(d: &[u8], fmt: u32) -> impl Iterator<Item = f32> + '_ {
    let bytes = [2usize, 3, 4, 4][fmt as usize];
    d.chunks_exact(bytes).map(move |q| match fmt {
        0 => f32::from(i16::from_le_bytes([q[0], q[1]])) / 32768.0,
        1 => (i32::from_le_bytes([0, q[0], q[1], q[2]]) >> 8) as f32 / 8_388_608.0,
        2 => i32::from_le_bytes([q[0], q[1], q[2], q[3]]) as f32 / 2_147_483_648.0,
        _ => {
            let f = f32::from_le_bytes([q[0], q[1], q[2], q[3]]);
            if f.is_finite() { f } else { 0.0 }
        }
    })
}

/// The IQ samples of a stream block for receiver `rx`; None when it is not one.
pub fn iq_block(m: &[u8], rx: u32, out: &mut Vec<Complex32>) -> Option<u32> {
    let h = block_head(m)?;
    if h.kind != IQ_STREAM || h.receiver != rx || !(h.channels == 2 || h.channels == 0) {
        return None;
    }
    let mut v = values(&m[HEADER..], h.format);
    while let (Some(i), Some(q)) = (v.next(), v.next()) {
        out.push(Complex32::new(i, q));
    }
    Some(h.rate)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TciInfo {
    pub device: String,
    pub program: String,
    pub vfo_lo: f64,
    pub vfo_hi: f64,
    pub stopped: bool,
    pub ready: bool,
    pub modulation: String,
    /// The server streams receiver audio, not IQ (wfview, or a radio
    /// without an IQ output such as an IC-7300).
    pub audio: bool,
}

impl TciInfo {
    fn absorb(&mut self, cmds: &[(String, Vec<String>)], rx: u32) {
        for (n, a) in cmds {
            let first = a.first().map(String::as_str).unwrap_or("");
            match n.as_str() {
                "ready" => self.ready = true,
                "device" => self.device = first.to_owned(),
                "protocol" => self.program = a.join(" "),
                "vfo_limits" if a.len() >= 2 => {
                    self.vfo_lo = a[0].parse().unwrap_or(0.0);
                    self.vfo_hi = a[1].parse().unwrap_or(0.0);
                }
                "modulation" if a.len() >= 2 && first.parse() == Ok(rx) => {
                    self.modulation = a[1].clone();
                }
                "stop" => self.stopped = true,
                "start" => self.stopped = false,
                _ => {}
            }
        }
    }
}

struct Shared {
    host: String,
    port: u16,
    rx: u32,
    ws: WsWriter,
    freq: Mutex<f64>,
    rate: AtomicU64,
    info: Mutex<TciInfo>,
}

fn handshake(sh: &Shared, feed: &Feed) -> std::result::Result<WsClient, String> {
    let mut ws = WsClient::connect(&sh.host, sh.port, "/", feed)?;
    let t0 = Instant::now();
    let mut info = TciInfo::default();
    let audio = lock(&sh.info).audio;
    while !info.ready {
        if t0.elapsed() > net::CONNECT_TIMEOUT {
            return Err("sent no ready: not a TCI server".into());
        }
        if let WsMsg::Text(t) = ws.recv(feed, net::CONNECT_TIMEOUT)? {
            info.absorb(&parse_commands(&t), sh.rx);
        }
    }
    info.audio = audio;
    *lock(&sh.info) = info;
    Ok(ws)
}

fn tune_cmds(rx: u32, hz: i64) -> [String; 2] {
    [format!("dds:{rx},{hz};"), format!("vfo:{rx},0,{hz};")]
}

/// What a session asks the server to stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Want {
    Iq,
    Audio,
    /// Both, until the first IQ block (IQ) or a refusal or a second of
    /// audio without IQ (audio) decides.
    Either,
}

/// Sends the commands that start a session; false when the connection dropped.
fn start(sh: &Shared, want: Want) -> bool {
    let rate = f64::from_bits(sh.rate.load(Ordering::Relaxed));
    let hz = lock(&sh.freq).round() as i64;
    let rx = sh.rx;
    let mut cmds = Vec::new();
    if want != Want::Audio {
        cmds.push(format!("iq_samplerate:{};", rate as u32));
    }
    cmds.extend(tune_cmds(rx, hz));
    if lock(&sh.info).stopped {
        cmds.push("start;".into());
    }
    if want != Want::Audio {
        cmds.push(format!("iq_start:{rx};"));
    }
    if want != Want::Iq {
        cmds.push("audio_samplerate:48000;".into());
        cmds.push("audio_stream_sample_type:float32;".into());
        cmds.push("audio_stream_channels:2;".into());
        cmds.push(format!("audio_start:{rx};"));
    }
    cmds.iter().all(|c| sh.ws.send_text(c))
}

/// Takes the text commands of a message; true when the server refused or
/// stopped the IQ stream of our receiver.
fn absorb_text(sh: &Shared, t: &str) -> bool {
    let cmds = parse_commands(t);
    lock(&sh.info).absorb(&cmds, sh.rx);
    let mut iq_stopped = false;
    for (n, a) in &cmds {
        let first = a.first().map(String::as_str).unwrap_or("");
        if n == "iq_samplerate"
            && !lock(&sh.info).audio
            && let Ok(r) = first.parse::<f64>()
            && r > 0.0
            && r < 1e8
        {
            sh.rate.store(r.to_bits(), Ordering::Relaxed);
        }
        if n == "iq_stop" && first.parse() == Ok(sh.rx) {
            iq_stopped = true;
        }
    }
    iq_stopped
}

fn set_rate(sh: &Shared, r: u32) {
    if r > 0 && r < 100_000_000 {
        sh.rate.store(f64::from(r).to_bits(), Ordering::Relaxed);
    }
}

/// Starts both streams on a new connection and learns which one the server
/// gives: IQ when it sends IQ, receiver audio when it refuses IQ
/// (`iq_stop`, as AetherSDR does without IQ) or sends a second of audio
/// and no IQ (wfview, which has no IQ stream at all). The rate is that of
/// the first block of the stream chosen.
fn negotiate(sh: &Shared, ws: &mut WsClient, feed: &Feed) -> std::result::Result<(), String> {
    if !start(sh, Want::Either) {
        return Err("the connection dropped".into());
    }
    let t0 = Instant::now();
    let mut audio_s = 0.0f64;
    let mut audio_rate = 0u32;
    let mut iq = Vec::new();
    let mut au = Vec::new();
    let rx = sh.rx;
    loop {
        if t0.elapsed() > 2 * net::STALL {
            return Err("sends neither IQ nor receiver audio".into());
        }
        match ws.recv(feed, net::STALL)? {
            WsMsg::Text(t) => {
                if absorb_text(sh, &t) {
                    break;
                }
            }
            WsMsg::Binary(m) => {
                iq.clear();
                au.clear();
                if let Some(r) = iq_block(&m, rx, &mut iq) {
                    set_rate(sh, r);
                    sh.ws.send_text(&format!("audio_stop:{rx};"));
                    return Ok(());
                }
                if let Some(r) = audio_block(&m, rx, &mut au)
                    && r > 0
                {
                    audio_rate = r;
                    audio_s += au.len() as f64 / f64::from(r);
                    if audio_s >= 1.0 {
                        break;
                    }
                }
            }
        }
    }
    // receiver audio
    sh.ws.send_text(&format!("iq_stop:{rx};"));
    lock(&sh.info).audio = true;
    set_rate(sh, if audio_rate > 0 { audio_rate } else { 48_000 });
    Ok(())
}

fn session(
    sh: &Shared,
    feed: &Feed,
    first: Option<WsClient>,
) -> std::result::Result<(), (String, bool)> {
    let first_session = first.is_some();
    let mut ws = match first {
        Some(w) => w,
        None => handshake(sh, feed).map_err(|e| (e, false))?,
    };
    if !first_session {
        sh.ws.set(ws.writer_socket());
        let want = if lock(&sh.info).audio {
            Want::Audio
        } else {
            Want::Iq
        };
        if !start(sh, want) {
            return Err(("the connection dropped".into(), false));
        }
    }
    let audio = lock(&sh.info).audio;
    let mut conv = AudioIq::new();
    let mut out = Vec::new();
    let mut au = Vec::new();
    let mut streamed = false;
    loop {
        match ws.recv(feed, net::STALL).map_err(|e| (e, streamed))? {
            WsMsg::Text(t) => {
                absorb_text(sh, &t);
            }
            WsMsg::Binary(m) => {
                out.clear();
                if audio {
                    au.clear();
                    if audio_block(&m, sh.rx, &mut au).is_some() {
                        conv.lower = lower_sideband(&lock(&sh.info).modulation);
                        conv.push(&au, &mut out);
                    }
                } else {
                    iq_block(&m, sh.rx, &mut out);
                }
                if !out.is_empty() {
                    feed.push(&out);
                    streamed = true;
                }
            }
        }
    }
}

/// A TCI server as a source.
pub struct TciSource {
    sh: Arc<Shared>,
    reader: Reader,
}

impl TciSource {
    pub fn open(args: &Args, rate: f64) -> Result<TciSource> {
        let (host, port) = args.host_port(DEFAULT_PORT)?;
        let sh = Arc::new(Shared {
            host: host.clone(),
            port,
            rx: args.num_or("rx", 0.0)?.clamp(0.0, 7.0) as u32,
            ws: WsWriter::default(),
            freq: Mutex::new(args.num_or("freq", 7.1e6)?),
            rate: AtomicU64::new(pick_rate(args.num_or("rate", rate)?).to_bits()),
            info: Mutex::new(TciInfo::default()),
        });
        let probe = Feed::new("probe", 1);
        let fail = |e: String| {
            Error::Device(format!(
                "TCI {host}:{port}: {e} (start the TCI server: ExpertSDR3, wfview, AetherSDR ...)"
            ))
        };
        let mut first = handshake(&sh, &probe).map_err(fail)?;
        sh.ws.set(first.writer_socket());
        if let Err(e) = negotiate(&sh, &mut first, &probe) {
            sh.ws.close();
            return Err(fail(e));
        }
        let dev = lock(&sh.info).device.clone();
        let feed = Feed::new(
            format!("TCI {host}:{port} {dev}").trim().to_owned(),
            1 << 20,
        );
        let s2 = Arc::clone(&sh);
        let mut first = Some(first);
        let reader = Reader::spawn(feed, "rusty-air-sdr-tci", move |feed| {
            net::reconnect_loop(&feed, 5, |f| session(&s2, f, first.take()));
            s2.ws.send_text(&stop_cmd(&s2));
            s2.ws.close();
        })?;
        Ok(TciSource { sh, reader })
    }

    pub fn info(&self) -> TciInfo {
        lock(&self.sh.info).clone()
    }
}

fn stop_cmd(sh: &Shared) -> String {
    if lock(&sh.info).audio {
        format!("audio_stop:{};", sh.rx)
    } else {
        format!("iq_stop:{};", sh.rx)
    }
}

impl Source for TciSource {
    fn sample_rate(&self) -> f64 {
        f64::from_bits(self.sh.rate.load(Ordering::Relaxed))
    }

    fn center_frequency(&self) -> Hz {
        *lock(&self.sh.freq)
    }

    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        let f = if f.is_finite() {
            f.max(0.0).round()
        } else {
            0.0
        };
        *lock(&self.sh.freq) = f;
        for c in tune_cmds(self.sh.rx, f as i64) {
            self.sh.ws.send_text(&c);
        }
        Ok(f)
    }

    /// TCI has no receive gain (the AGC stays the server's).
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
        let info = self.info();
        let what = if info.audio {
            let side = if lower_sideband(&info.modulation) {
                "lower"
            } else {
                "upper"
            };
            format!(
                "{} kHz receiver audio as {side} sideband, no IQ from this server",
                self.sample_rate() / 1e3
            )
        } else {
            format!("{} kHz", self.sample_rate() / 1e3)
        };
        self.reader.feed.describe(&what)
    }
}

impl Drop for TciSource {
    fn drop(&mut self) {
        self.sh.ws.send_text(&stop_cmd(&self.sh));
        self.reader.feed.request_stop();
        self.sh.ws.close();
        self.reader.stop();
    }
}

#[cfg(test)]
mod tests;
