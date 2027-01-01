// SPDX-License-Identifier: GPL-3.0-or-later

//! Password-protected, audio-only player. The listener has no receiver
//! controls, file access, API tokens or dependency on the remote API.
use crate::{bridge::AudioHub, net::{self, Request, TcpServer}, policy::{RateLimiter, token_equal}};
use rusty_air_sdr_net::{hash, ws};
use std::{io::{self, Read, Write}, net::TcpStream, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicUsize, Ordering}}, time::{Duration, Instant}};

const RATE: u32 = 24_000;
const HEADERS: &str = "Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self' wss:; frame-ancestors 'none'; base-uri 'none'; form-action 'none'\r\nReferrer-Policy: no-referrer\r\n";

pub struct AudioStream {
    server: TcpServer,
    listeners: Arc<AtomicUsize>,
}

struct Player {
    hub: Arc<AudioHub>,
    password: String,
    started: Instant,
    attempts: Mutex<RateLimiter>,
    listeners: Arc<AtomicUsize>,
}

/// The password never goes into settings, URLs or HTTP logs.
pub fn generate_password() -> Result<String, String> {
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).map_err(|_| "Could not generate a password.".to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn valid_password(text: &str) -> bool {
    text.trim().chars().count() >= 12 && text.len() <= 256 && !text.chars().any(char::is_control)
}

impl AudioStream {
    pub fn start(hub: Arc<AudioHub>, port: u16, password: &str) -> io::Result<Self> {
        if !valid_password(password) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Use at least 12 characters and at most 256 bytes."));
        }
        let listeners = Arc::new(AtomicUsize::new(0));
        let player = Player {
            hub, password: password.to_owned(), started: Instant::now(),
            // A tunnel can give all peers the same loopback address.
            // Never trust a client-supplied forwarding header for this limit.
            attempts: Mutex::new(RateLimiter::new(0.5, 10.0)),
            listeners: listeners.clone(),
        };
        let server = TcpServer::start("listen", false, port, 16, None, Arc::new(move |mut socket, _, quit| {
            let _ = socket.set_write_timeout(Some(Duration::from_millis(300)));
            let _ = player.serve(&mut socket, quit);
        }))?;
        Ok(Self { server, listeners })
    }

    pub fn port(&self) -> u16 { self.server.port() }
    pub fn listeners(&self) -> usize { self.listeners.load(Ordering::Relaxed) }
}

struct Subscription<'a>(&'a Player, u64);

impl Drop for Subscription<'_> {
    fn drop(&mut self) {
        self.0.hub.close(self.1);
        self.0.listeners.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Player {
    fn serve(&self, s: &mut TcpStream, quit: &AtomicBool) -> io::Result<()> {
        let Ok(req) = net::read_request(s, quit) else { return Ok(()) };
        let (code, kind, bytes): (_, _, &[u8]) = match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/") => (200, "text/html; charset=utf-8", include_bytes!("audio_stream/index.html")),
            ("GET", "/player.css") => (200, "text/css", include_bytes!("audio_stream/player.css")),
            ("GET", "/player.js") => (200, "text/javascript", include_bytes!("audio_stream/player.js")),
            ("GET", "/listen") if req.query.is_empty() && handshake(&req) => {
                let mut key = [0; 28];
                hash::ws_accept_key(req.hdr("sec-websocket-key").as_bytes(), &mut key);
                write!(s, "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n", String::from_utf8_lossy(&key))?;
                return self.stream(s, quit);
            }
            ("GET", "/listen") => (400, "text/plain", b"Invalid upgrade"),
            _ => (404, "text/plain", b"Not found"),
        };
        s.write_all(&net::response(code, bytes, kind, HEADERS))
    }

    fn stream(&self, s: &mut TcpStream, quit: &AtomicBool) -> io::Result<()> {
        s.set_read_timeout(Some(Duration::from_millis(20)))?;
        let mut sub = None;
        let mut data = Vec::new();
        let mut buf = [0; 1024];
        let mut body = [0; ws::MAX_CLIENT_FRAME];
        let began = Instant::now();
        let mut last = began;
        while !quit.load(Ordering::Acquire) {
            if sub.is_none() && began.elapsed() >= Duration::from_secs(5) {
                return close(s, 4401);
            }
            match s.read(&mut buf) {
                Ok(0) => return Ok(()),
                Ok(n) => data.extend_from_slice(&buf[..n]),
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
                Err(e) => return Err(e),
            }
            loop {
                match ws::parse_client(&data, &mut body) {
                    ws::Client::Need => break,
                    ws::Client::Close(code) => return close(s, code),
                    ws::Client::Frame { used, op, len, .. } => {
                        data.drain(..used);
                        let bytes = &body[..len];
                        match op {
                            8 => return close(s, 1000),
                            9 if len <= 125 => send(s, 10, bytes)?,
                            10 if len <= 125 => {}
                            1 if sub.is_none() => {
                                let allowed = self.attempts.lock().unwrap_or_else(|e| e.into_inner())
                                    .allow("stream", self.started.elapsed().as_secs_f64());
                                if !allowed { return close(s, 4429); }
                                if !std::str::from_utf8(bytes).is_ok_and(|p| token_equal(p, &self.password)) {
                                    return close(s, 4401);
                                }
                                let Some(id) = self.hub.open(RATE) else { return close(s, 4403) };
                                self.listeners.fetch_add(1, Ordering::Relaxed);
                                sub = Some(Subscription(self, id));
                                send(s, 1, RATE.to_string().as_bytes())?;
                            }
                            _ => return close(s, 1008),
                        }
                    }
                }
            }
            if let Some(Subscription(_, id)) = &sub {
                let Some(pcm) = self.hub.read(*id) else { break };
                if !pcm.is_empty() {
                    send(s, 2, &pcm)?;
                    last = Instant::now();
                } else if last.elapsed() >= Duration::from_secs(10) {
                    send(s, 9, b"")?;
                    last = Instant::now();
                }
            }
        }
        close(s, 1001)
    }
}

fn handshake(req: &Request) -> bool {
    let origin = req.hdr("origin");
    let host = req.hdr("host");
    let same = ["https://", "http://"].iter().any(|p| origin.strip_prefix(p).is_some_and(|o| o.eq_ignore_ascii_case(host)));
    !host.is_empty() && (origin.is_empty() || same)
        && req.hdr("upgrade").eq_ignore_ascii_case("websocket")
        && req.hdr("connection").split(',').any(|s| s.trim().eq_ignore_ascii_case("upgrade"))
        && req.hdr("sec-websocket-version") == "13" && req.hdr("sec-websocket-key").len() == 24
}

fn send(s: &mut TcpStream, op: u8, payload: &[u8]) -> io::Result<()> {
    let mut frame = vec![0; ws::frame_len(payload.len())];
    let n = ws::frame(op, payload, &mut frame);
    s.write_all(&frame[..n])
}

fn close(s: &mut TcpStream, code: u16) -> io::Result<()> {
    send(s, 8, &code.to_be_bytes())
}

#[cfg(test)]
mod tests;
