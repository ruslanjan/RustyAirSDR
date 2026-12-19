// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
// Ported from the DRA decoder dradec.c of maliwen2015/ffmpeg_cavs_dra (MIT, Copyright (c) 2021 maliwen2015).

//! The 13 windows of DRA (9 long ones of 2048 points, 4 short ones of 256), made of a rising half and a falling half; each half is a
//! long (1024-point), short (128) or brief (32) curve, padded with zeros outside and the flat level inside. That gives back dradec.c's
//! tables value for value (test `c_tables_rebuilt`).
//!
//! One correction: dradec.c's tables for SHORT_SHORT2BRIEF (10) and SHORT_BRIEF2BRIEF (11) hold each other's curves (10 rises with the
//! brief curve, 11 with the short one). With the block sequence of a frame (DRAGetShortWindowType: ... 9, 10, 11, 12, 9 ...) that
//! overlaps a short half with a brief half twice, so time-domain aliasing does not cancel next to every brief block. Here 10 is
//! short-rise / brief-fall and 11 brief-rise / brief-fall, as the names say (test `short_sequences_overlap_perfectly`).

use super::win_tables::*;
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Curve {
    Long,
    Short,
    Brief,
}
use Curve::*;

/// (rise, fall) of each window type 0..=12, corrected.
const SHAPES: [(Curve, Curve); 13] = [
    (Long, Long),   // 0 LONG_LONG2LONG
    (Long, Short),  // 1 LONG_LONG2SHORT
    (Short, Long),  // 2 LONG_SHORT2LONG
    (Short, Short), // 3 LONG_SHORT2SHORT
    (Long, Brief),  // 4 LONG_LONG2BRIEF
    (Brief, Long),  // 5 LONG_BRIEF2LONG
    (Brief, Brief), // 6 LONG_BRIEF2BRIEF
    (Short, Brief), // 7 LONG_SHORT2BRIEF
    (Brief, Short), // 8 LONG_BRIEF2SHORT
    (Short, Short), // 9 SHORT_SHORT2SHORT
    (Short, Brief), // 10 SHORT_SHORT2BRIEF
    (Brief, Brief), // 11 SHORT_BRIEF2BRIEF
    (Brief, Short), // 12 SHORT_BRIEF2SHORT
];

fn half(c: Curve, rise: bool, h: usize, out: &mut Vec<f32>) {
    let seg: &[f32] = match (c, rise) {
        (Long, true) => &LONG_RISE,
        (Long, false) => &LONG_FALL,
        (Short, true) => &SHORT_RISE,
        (Short, false) => &SHORT_FALL,
        (Brief, true) => &BRIEF_RISE,
        (Brief, false) => &BRIEF_FALL,
    };
    let z = (h - seg.len()) / 2;
    let flat = h - z - seg.len();
    if rise {
        out.extend(std::iter::repeat_n(0.0, z));
        out.extend_from_slice(seg);
        out.extend(std::iter::repeat_n(FLAT, flat));
    } else {
        out.extend(std::iter::repeat_n(FLAT, flat));
        out.extend_from_slice(seg);
        out.extend(std::iter::repeat_n(0.0, z));
    }
}

fn make(shapes: &[(Curve, Curve); 13]) -> Vec<Vec<f32>> {
    shapes
        .iter()
        .enumerate()
        .map(|(t, &(r, f))| {
            let n = if t < 9 { 2048 } else { 256 };
            let mut w = Vec::with_capacity(n);
            half(r, true, n / 2, &mut w);
            half(f, false, n / 2, &mut w);
            w
        })
        .collect()
}

/// The window of type `t` (0..=12).
pub fn window(t: usize) -> &'static [f32] {
    static W: OnceLock<Vec<Vec<f32>>> = OnceLock::new();
    &W.get_or_init(|| make(&SHAPES))[t]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c_tables_rebuilt() {
        let mut c = SHAPES;
        c.swap(10, 11);
        let d: Vec<u8> = make(&c).iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(super::super::huff::fnv(d), C_WINDOW_FNV);
    }

    /// Princen-Bradley: where two blocks overlap, fall(prev)^2 + rise(next)^2 is the same constant, for every pair of short windows
    /// that DRAGetShortWindowType puts next to each other.
    #[test]
    fn short_sequences_overlap_perfectly() {
        let pairs = [(9, 9), (9, 10), (10, 11), (11, 12), (12, 9), (11, 11), (12, 10)];
        let k = FLAT as f64 * FLAT as f64;
        for (a, b) in pairs {
            let (wa, wb) = (window(a), window(b));
            for j in 0..128 {
                let s = (wa[128 + j] as f64).powi(2) + (wb[j] as f64).powi(2);
                assert!((s / k - 1.0).abs() < 1e-5, "windows {a} -> {b} at {j}: {}", s / k);
            }
        }
    }
}
