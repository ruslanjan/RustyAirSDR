// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
// Ported from the DRA decoder dradec.c of maliwen2015/ffmpeg_cavs_dra (MIT, Copyright (c) 2021 maliwen2015).

//! MSB-first bit reader over one DRA frame. Past the end of the frame it reads zeros and stays at the end, which is what the
//! GetBits / ShowBits / ClearBits of dradec.c do.

pub struct Bits<'a> {
    d: &'a [u8],
    /// Position in bits.
    pos: usize,
}

impl<'a> Bits<'a> {
    pub fn new(d: &'a [u8]) -> Self {
        Bits { d, pos: 0 }
    }

    /// `n` (0..=32) bits ahead, without moving.
    pub fn show(&self, n: u32) -> u32 {
        let mut v: u64 = 0;
        for i in 0..n as usize {
            let p = self.pos + i;
            let b = self.d.get(p >> 3).map_or(0, |&x| (x >> (7 - (p & 7))) & 1);
            v = (v << 1) | b as u64;
        }
        v as u32
    }

    pub fn skip(&mut self, n: u32) {
        self.pos = (self.pos + n as usize).min(self.d.len() * 8);
    }

    pub fn get(&mut self, n: u32) -> u32 {
        let v = self.show(n);
        self.skip(n);
        v
    }

    pub fn bit(&mut self) -> u32 {
        self.get(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_msb_first_and_zeros_past_the_end() {
        let mut b = Bits::new(&[0b1010_0000, 0xFF]);
        assert_eq!(b.get(3), 0b101);
        assert_eq!(b.show(9), 0b0_0000_1111);
        b.skip(5);
        assert_eq!(b.get(12), 0xFF0);
        assert_eq!(b.get(4), 0);
        assert_eq!(b.bit(), 0);
    }
}
