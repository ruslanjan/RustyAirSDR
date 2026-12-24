// SPDX-License-Identifier: Apache-2.0
//! Frames with bit errors and cut frames, as a weak signal gives them, must never panic or stop the decoder: for
//! every stream of tests/data, short runs of frames with 1 to 64 wrong bits (half of the runs only in the headers).

use rusty_air_sdr_ac4::decoder::{Config, Decoder, Frame, LAYOUT_2_0};

const STREAMS: [&[u8]; 6] = [
    include_bytes!("data/androidx_ts_sample_ac4.units"),
    include_bytes!("data/libac4dec_ajoc_full_aspx.units"),
    include_bytes!("data/libac4dec_objs_isf.units"),
    include_bytes!("data/libac4dec_v0_assoc.units"),
    include_bytes!("data/libac4dec_v1_cfg7.units"),
    include_bytes!("data/shaka_ac4_head150.units"),
];
const RUNS_PER_STREAM: usize = 40;

fn units(d: &[u8]) -> Vec<Vec<u8>> {
    let mut v = Vec::new();
    let mut p = 0;
    while p + 4 <= d.len() {
        let l = u32::from_le_bytes(d[p..p + 4].try_into().unwrap()) as usize;
        v.push(d[p + 4..p + 4 + l].to_vec());
        p += 4 + l;
    }
    v
}

/// xorshift64
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn damage(u: &mut Vec<u8>, bits: usize, header_only: bool, r: &mut Rng) {
    if u.is_empty() || r.below(3) == 0 {
        return;
    }
    let span = if header_only {
        u.len().min(24)
    } else {
        u.len()
    };
    for _ in 0..bits {
        let i = r.below(span);
        u[i] ^= 1 << r.below(8);
    }
    if r.below(20) == 0 {
        u.truncate(r.below(u.len()));
    }
}

#[test]
fn damaged_frames_are_safe() {
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    for d in STREAMS {
        let all = units(d);
        for run in 0..RUNS_PER_STREAM {
            let cfg = Config {
                layout: if run % 2 == 0 {
                    LAYOUT_2_0
                } else {
                    Config::default().layout
                },
                ..Config::default()
            };
            let mut dec = Decoder::new(&cfg).unwrap();
            let mut f = Frame::default();
            let bits = [1, 1, 2, 4, 16, 64][r.below(6)];
            let header_only = r.below(2) == 0;
            let start = r.below(all.len());
            let n = 1 + r.below(12);
            for u in all.iter().skip(start).take(n) {
                let mut u = u.clone();
                damage(&mut u, bits, header_only, &mut r);
                dec.decode_frame(Some(&u), &mut f);
            }
            while dec.flush(&mut f) {}
        }
    }
}
