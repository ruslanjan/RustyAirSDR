// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use rusty_air_sdr_core::AudioBlock;

const PASS: &str = "long test password";
const UPGRADE: &str = "Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n";

fn connect(port: u16, password: &str) -> TcpStream {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    write!(s, "GET /listen HTTP/1.1\r\nHost: radio.example\r\nOrigin: https://radio.example\r\n{UPGRADE}\r\n").unwrap();
    let mut header = Vec::new();
    while !header.ends_with(b"\r\n\r\n") {
        let mut b = [0];
        s.read_exact(&mut b).unwrap();
        header.push(b[0]);
    }
    assert!(header.starts_with(b"HTTP/1.1 101"));
    let mask = [1u8, 2, 3, 4];
    let mut msg = vec![0x81, 128 | password.len() as u8];
    msg.extend(mask);
    msg.extend(password.bytes().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    s.write_all(&msg).unwrap();
    s
}

fn frame(s: &mut TcpStream) -> (u8, Vec<u8>) {
    let mut h = [0; 2];
    s.read_exact(&mut h).unwrap();
    let mut n = h[1] as usize;
    if n == 126 {
        let mut size = [0; 2];
        s.read_exact(&mut size).unwrap();
        n = u16::from_be_bytes(size) as usize;
    }
    let mut msg = vec![0; n];
    s.read_exact(&mut msg).unwrap();
    (h[0] & 15, msg)
}

#[test]
fn only_the_player_is_public() {
    let hub = Arc::new(AudioHub::default());
    for weak in ["", "         ", "short", &"x".repeat(257)] {
        assert!(AudioStream::start(hub.clone(), 0, weak).is_err());
    }
    assert!(valid_password(&generate_password().unwrap()));
    let stream = AudioStream::start(hub.clone(), 0, PASS).unwrap();
    let get = |path: &str, extra: &str| net::http_roundtrip(stream.port(),
        format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n{extra}\r\n").as_bytes()).unwrap();
    for path in ["/", "/player.css", "/player.js"] {
        let (code, header, body) = get(path, "");
        assert_eq!(code, 200);
        assert!(header.contains("no-store"));
        assert!(!String::from_utf8_lossy(&body).contains(PASS));
    }
    assert_eq!(get("/api/v1/status", "").0, 404);
    assert_eq!(get("/listen", &format!("{UPGRADE}Origin: https://elsewhere.test\r\n")).0, 400);
    assert_eq!(get("/listen?password=test", UPGRADE).0, 400);
    assert_eq!(frame(&mut connect(stream.port(), "bad")), (8, 4401u16.to_be_bytes().to_vec()));
    assert_eq!(hub.listeners(), 0);
}

#[test]
fn signed_in_listeners_get_the_same_audio_and_stop_disconnects_them() {
    let hub = Arc::new(AudioHub::default());
    let stream = AudioStream::start(hub.clone(), 0, PASS).unwrap();
    let mut listeners = [connect(stream.port(), PASS), connect(stream.port(), PASS)];
    for s in &mut listeners {
        assert_eq!(frame(s), (1, b"24000".to_vec()));
    }
    assert_eq!(stream.listeners(), 2);
    let block = AudioBlock { rate: RATE, channels: 1, samples: vec![0.5; 480] };
    hub.push(&block);
    for s in &mut listeners {
        let (op, pcm) = frame(s);
        assert_eq!((op, pcm.len()), (2, 960));
        assert_eq!(&pcm[2..4], &16384i16.to_le_bytes());
    }
    drop(stream);
    assert_eq!(hub.listeners(), 0);
    for s in &mut listeners {
        assert_eq!(frame(s).0, 8);
    }
}
