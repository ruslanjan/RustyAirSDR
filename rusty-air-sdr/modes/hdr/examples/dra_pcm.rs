// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Decodes DRA frames with the Rust decoder, for comparisons with dradec.c (tools/dra/).
//!
//!     cargo run --release -p rusty-air-sdr-mode-hdr --example dra_pcm -- <in.fr> <out.out> [fresh 0|1] [out.f32]
//!
//! `.fr`: per frame a little-endian u16 length and the frame bytes (from 7F FF). `.out`: per frame one byte "decoded", one byte
//! channels (dradec.c's count: normal + LFE), then if decoded 4096 bytes: 1024 stereo pairs of s16 LE, or 1024 mono samples and zeros.
//! `fresh` 1 starts a new decoder for every frame; `DRA_NO_PEAK_LIMIT=1` turns off the refusal of frames far over full scale
//! (dradec.c has none). `out.f32` gets the samples of decoded frames before clipping (f32 LE, 1024 per
//! output channel, interleaved), for differences smaller than one LSB.

use rusty_air_sdr_mode_hdr::cdr::dra::DraDecoder;
use std::io::Write;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("usage: dra_pcm <in.fr> <out.out> [fresh 0|1] [out.f32]");
        std::process::exit(2);
    }
    let d = std::fs::read(&a[1]).expect("read input");
    let fresh = a.get(3).is_some_and(|s| s == "1");
    let mut out = std::io::BufWriter::new(std::fs::File::create(&a[2]).expect("create output"));
    let mut outf = a.get(4).map(|p| std::io::BufWriter::new(std::fs::File::create(p).expect("create f32 output")));
    let mut dec = DraDecoder::new();
    let (mut n, mut ok, mut loud) = (0, 0, 0);
    let mut i = 0;
    let mut pcm = Vec::new();
    while i + 2 <= d.len() {
        let len = u16::from_le_bytes([d[i], d[i + 1]]) as usize;
        i += 2;
        if i + len > d.len() {
            break;
        }
        let f = &d[i..i + len];
        i += len;
        n += 1;
        if fresh || n == 1 {
            dec = DraDecoder::new();
            if std::env::var("DRA_NO_PEAK_LIMIT").is_ok_and(|v| v == "1") {
                dec.peak_limit = f32::INFINITY;
            }
        }
        match dec.decode(f) {
            Ok(fr) => {
                ok += 1;
                pcm.clear();
                fr.pcm_i16(&mut pcm);
                pcm.resize(2048, 0);
                let mut fl = Vec::with_capacity(2048);
                for k in 0..1024 {
                    fl.push(fr.left[k]);
                    if fr.channels == 2 {
                        fl.push(fr.right[k]);
                    }
                }
                out.write_all(&[1, dec.header().channels() as u8]).unwrap();
                for s in &pcm {
                    out.write_all(&s.to_le_bytes()).unwrap();
                }
                if let Some(o) = outf.as_mut() {
                    for v in &fl {
                        o.write_all(&v.to_le_bytes()).unwrap();
                    }
                }
            }
            Err(e) => {
                if std::env::var("DRA_VERBOSE").is_ok() {
                    eprintln!("frame {}: {e:?}", n - 1);
                }
                if e == rusty_air_sdr_mode_hdr::cdr::dra::DraError::Loud {
                    loud += 1;
                }
                out.write_all(&[0, 0]).unwrap();
            }
        }
    }
    eprintln!("{n} frames, {ok} ok, {loud} refused as too loud");
}
