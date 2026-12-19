// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
// Ported from the DRA decoder dradec.c of maliwen2015/ffmpeg_cavs_dra (MIT, Copyright (c) 2021 maliwen2015).

//! Huffman decoding of DRA. Each codebook is kept as its codewords (books.rs); the first use builds the two-level lookup tables of
//! dradec.c from them (an l0-bit first table whose entries are `bits << 9 | symbol`, -1 for no codeword, or -(2 + t) for "look in
//! second table t with the next l1 bits").

use super::bits::Bits;
use super::books::*;
use std::sync::OnceLock;

pub struct Book {
    /// Largest value + 1 of one coefficient (dim > 1: the symbol holds `dim` values in base `num_codes`).
    pub num_codes: i32,
    pub dim: i32,
    /// Number of symbols.
    pub size: i32,
    pub l0: u32,
    pub l1: u32,
    pub len: &'static [u8],
    pub code: &'static [u32],
}

pub struct Tables {
    pub l0: Vec<i16>,
    pub l1: Vec<Vec<i16>>,
}

pub const BOOKS: [&Book; 27] = [
    &B1, &B2, &B3, &B4, &B5, &B6, &B7, &B8, &B9, &B10, &B11, &B12, &B13, &B14, &B15, &B16, &B17, &B18, &B19, &B20, &B21, &B22, &B23, &B24,
    &B25, &B26, &B27,
];

/// The lookup tables of a book (its number, 1 to 27).
pub fn tables(book: usize) -> &'static Tables {
    static T: OnceLock<Vec<Tables>> = OnceLock::new();
    &T.get_or_init(|| BOOKS.iter().map(|b| build(b)).collect())[book - 1]
}

pub fn build(b: &Book) -> Tables {
    let (l0, l1) = (b.l0, b.l1);
    let mut t0 = vec![-1i16; 1 << l0];
    let mut pre: Vec<u32> = b.len.iter().zip(b.code).filter(|&(&n, _)| n as u32 > l0).map(|(&n, &c)| c >> (n as u32 - l0)).collect();
    pre.sort_unstable();
    pre.dedup();
    let mut t1 = Vec::with_capacity(pre.len());
    for (t, &p) in pre.iter().enumerate() {
        t0[p as usize] = -(2 + t as i16);
        t1.push(vec![-1i16; 1 << l1]);
    }
    for (s, (&n, &c)) in b.len.iter().zip(b.code).enumerate() {
        let n = n as u32;
        if n <= l0 {
            let base = (c << (l0 - n)) as usize;
            for q in 0..1usize << (l0 - n) {
                t0[base + q] = ((n << 9) | s as u32) as i16;
            }
        } else {
            let r = n - l0;
            let t = pre.binary_search(&(c >> r)).expect("prefix");
            let base = ((c & ((1 << r) - 1)) << (l1 - r)) as usize;
            for q in 0..1usize << (l1 - r) {
                t1[t][base + q] = ((r << 9) | s as u32) as i16;
            }
        }
    }
    Tables { l0: t0, l1: t1 }
}

/// One symbol, or None for a bit pattern that is no codeword (DRAHuffmanDecode).
pub fn decode(bs: &mut Bits, book: usize) -> Option<i32> {
    let b = BOOKS[book - 1];
    let t = tables(book);
    let mut r = t.l0[bs.show(b.l0) as usize] as i32;
    if r == -1 {
        return None;
    }
    if r < -1 {
        bs.skip(b.l0);
        r = t.l1[(-(r + 2)) as usize][bs.show(b.l1) as usize] as i32;
        if r == -1 {
            return None;
        }
    }
    bs.skip((r >> 9) as u32);
    Some(r & 511)
}

/// The symbol added to `index`, modulo the book size (DRAHuffmanDecodeDiff).
pub fn decode_diff(bs: &mut Bits, book: usize, index: i32) -> Option<i32> {
    let d = decode(bs, book)?;
    Some((index + d) % BOOKS[book - 1].size)
}

/// A value coded as a run of escape symbols (size - 1) and a last symbol (DRAHuffmanDecodeRecursive).
pub fn decode_recursive(bs: &mut Bits, book: usize) -> Option<i32> {
    let size = BOOKS[book - 1].size;
    let mut k = 0i32;
    loop {
        let i = decode(bs, book)?;
        if i != size - 1 {
            return Some(k * (size - 1) + i);
        }
        k += 1;
        if k > 4096 {
            return None; // dradec.c loops on; no real value is this large (a frame has at most 1024 coefficients)
        }
    }
}

/// 64-bit FNV-1a, for the table checks of the tests.
#[cfg(test)]
pub fn fnv(data: impl IntoIterator<Item = u8>) -> u64 {
    data.into_iter().fold(0xCBF2_9CE4_8422_2325u64, |h, x| (h ^ x as u64).wrapping_mul(0x100_0000_01B3))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tables built here are the lookup tables of dradec.c, entry for entry (gen_tables.py hashed those).
    #[test]
    fn built_tables_are_the_c_tables() {
        let mut d = Vec::new();
        for b in 1..=27 {
            let t = tables(b);
            d.extend(t.l0.iter().flat_map(|v| v.to_le_bytes()));
            for t1 in &t.l1 {
                d.extend(t1.iter().flat_map(|v| v.to_le_bytes()));
            }
        }
        assert_eq!(fnv(d), C_TABLE_FNV);
    }
}
