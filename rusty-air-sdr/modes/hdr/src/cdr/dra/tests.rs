// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the DRA decoder on the two real CDR clips (issue #138 of OnAir: a Guangzhou station, stereo with sum/difference, and
//! 89.3 MHz, mono; both 24 kHz with DRA+ auxiliary data) and on damaged frames.

use super::huff::fnv;
use super::*;

const GUANGZHOU: &[u8] = include_bytes!("../../../tests/data/dra_guangzhou_stereo.fr");
const FM893: &[u8] = include_bytes!("../../../tests/data/dra_893_mono.fr");

/// FNV-1a of the 16-bit samples dradec.c gives for the clips (frames decoded one after the other, one decoder), with the two fixes
/// that change real sound applied to the C (JIC step index, short/brief windows); see tools/dra/README.md. Without the window fix
/// the C differs in frames 21 and 22 of the Guangzhou clip only (by up to 3404 LSB: the short frame with a cluster boundary).
const GUANGZHOU_C_PCM: u64 = 0x9e95_672f_de27_2da1;
const FM893_C_PCM: u64 = 0x208b_30bd_8068_944a;

fn frames(d: &[u8]) -> Vec<&[u8]> {
    let mut v = Vec::new();
    let mut i = 0;
    while i + 2 <= d.len() {
        let n = u16::from_le_bytes([d[i], d[i + 1]]) as usize;
        v.push(&d[i + 2..i + 2 + n]);
        i += 2 + n;
    }
    v
}

fn decode_all(d: &[u8]) -> (usize, Vec<i16>, Header) {
    let mut dec = DraDecoder::new();
    let mut pcm = Vec::new();
    let mut ok = 0;
    for f in frames(d) {
        if let Ok(fr) = dec.decode(f) {
            fr.pcm_i16(&mut pcm);
            ok += 1;
        }
    }
    (ok, pcm, *dec.header())
}

#[test]
fn guangzhou_clip_is_the_c_decoders_sound() {
    let (ok, pcm, h) = decode_all(GUANGZHOU);
    assert_eq!(ok, 70);
    assert_eq!((h.rate(), h.normal_channels, h.lfe_channels, h.sum_diff, h.aux_data), (24000, 2, 0, true, true));
    assert_eq!(pcm.len(), 70 * 2048);
    assert_eq!(fnv(pcm.iter().flat_map(|s| s.to_le_bytes())), GUANGZHOU_C_PCM);
    let peak = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap();
    assert!((10_000..32_000).contains(&peak), "peak {peak}");
}

#[test]
fn fm893_clip_is_the_c_decoders_sound() {
    let (ok, pcm, h) = decode_all(FM893);
    assert_eq!(ok, 48);
    assert_eq!((h.rate(), h.channels()), (24000, 1));
    assert_eq!(fnv(pcm.iter().flat_map(|s| s.to_le_bytes())), FM893_C_PCM);
}

#[test]
fn header_fields() {
    let f = frames(GUANGZHOU)[0];
    let h = Header::parse(f).unwrap();
    assert_eq!((h.kind, h.words, h.blocks, h.rate_index), (0, 79, 8, 5));
    assert!(Header::parse(&f[1..]).is_none());
    // sample rate index 13..15 does not exist
    let mut g = f.to_vec();
    g[3] = (g[3] & !0x07) | 0x06;
    g[4] |= 0x80;
    assert_eq!(Header::parse(&g), None);
}

#[test]
fn a_frame_shorter_than_its_header_says_is_refused() {
    let f = frames(GUANGZHOU)[0];
    let mut dec = DraDecoder::new();
    assert_eq!(dec.decode(&f[..100]).err(), Some(DraError::Header));
    assert!(dec.decode(f).is_ok());
}

#[test]
fn a_loud_frame_is_refused_and_leaves_silence_behind() {
    let fs = frames(GUANGZHOU);
    let mut dec = DraDecoder::new();
    dec.decode(fs[0]).unwrap();
    dec.peak_limit = 0.01;
    assert_eq!(dec.decode(fs[1]).err(), Some(DraError::Loud));
    assert!(dec.chans[0].overlay.iter().all(|&v| v == 0.0));
    dec.peak_limit = MAX_PEAK;
    assert!(dec.decode(fs[2]).is_ok());
}

#[test]
fn a_format_change_starts_again() {
    let mut dec = DraDecoder::new();
    dec.decode(frames(GUANGZHOU)[5]).unwrap();
    let fr = dec.decode(frames(FM893)[5]).unwrap();
    assert_eq!(fr.channels, 1);
    // nothing of the stereo stream's overlap is left: a fresh decoder gives the same frame
    let a: Vec<f32> = fr.left.to_vec();
    let mut fresh = DraDecoder::new();
    let b = fresh.decode(frames(FM893)[5]).unwrap();
    assert_eq!(&a[..], &b.left[..]);
}

/// xorshift64*, for repeatable damage.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Damaged frames (bits flipped, bytes overwritten, cut short, the header kept or not) never panic, never give samples that are not
/// finite or beyond the peak limit, and a good frame after them decodes.
#[test]
fn damaged_frames_do_not_panic() {
    let mut rng = Rng(0x1234_5678_9ABC_DEF1);
    let all: Vec<&[u8]> = frames(GUANGZHOU).into_iter().chain(frames(FM893)).collect();
    let mut dec = DraDecoder::new();
    let (mut ok, mut loud, mut bad) = (0, 0, 0);
    let rounds = if cfg!(debug_assertions) { 6000 } else { 60000 };
    for r in 0..rounds {
        let mut f = all[rng.below(all.len())].to_vec();
        match r % 4 {
            0 => {
                for _ in 0..1 + rng.below(8) {
                    let b = rng.below(f.len() * 8);
                    f[b / 8] ^= 0x80 >> (b % 8);
                }
            }
            1 => {
                for _ in 0..1 + rng.below(16) {
                    let i = 6 + rng.below(f.len() - 6);
                    f[i] = rng.next() as u8;
                }
            }
            2 => {
                let n = 6 + rng.below(f.len() - 6);
                f.truncate(n);
                let b = 16 + rng.below(n * 8 - 16);
                f[b / 8] ^= 0x80 >> (b % 8);
            }
            _ => {
                for v in f.iter_mut().skip(2) {
                    *v = rng.next() as u8;
                }
            }
        }
        match dec.decode(&f) {
            Ok(fr) => {
                ok += 1;
                let lim = MAX_PEAK * 32768.0;
                assert!(fr.left.iter().chain(fr.right.iter()).all(|v| v.is_finite() && v.abs() <= lim));
            }
            Err(DraError::Loud) => loud += 1,
            Err(_) => bad += 1,
        }
    }
    assert!(ok > 0 && bad > 0, "ok {ok} loud {loud} bad {bad}");
    dec.reset();
    assert!(dec.decode(all[3]).is_ok());
}
