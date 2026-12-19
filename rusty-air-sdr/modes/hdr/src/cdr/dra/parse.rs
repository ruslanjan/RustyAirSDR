// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
// Ported from the DRA decoder dradec.c of maliwen2015/ffmpeg_cavs_dra (MIT, Copyright (c) 2021 maliwen2015).

//! Reading one channel of a frame: window sequence and clusters, band edges and codebook choices, quantised spectrum, step sizes,
//! sum/difference flags and joint intensity steps (DRAParseWinSequence ... DRAParseJicScale), in the order of the bit stream.

use super::bits::Bits;
use super::huff::{BOOKS, decode, decode_diff, decode_recursive};
use super::win_tables::{BAND_EDGES_LONG, BAND_EDGES_SHORT};
use super::*;

/// Books 10..=18 (long windows) and 19..=27 (short windows) for codebook choices 1..=9.
const SPECTRUM_BOOKS_LONG: usize = 10;
const SPECTRUM_BOOKS_SHORT: usize = 19;

pub(crate) fn band_edges(win: i32, rate_index: usize) -> &'static [u16] {
    if is_short(win) { BAND_EDGES_SHORT[rate_index] } else { BAND_EDGES_LONG[rate_index] }
}

impl DraDecoder {
    pub(crate) fn parse_win_sequence(&mut self, bs: &mut Bits, ch: usize) -> Result<(), DraError> {
        let h = self.header;
        if ch == 0 || (!h.sum_diff && !h.jic) {
            let w = bs.get(4) as i32;
            if w > WIN_SHORT_BRIEF2SHORT {
                return Err(DraError::Data("window type 13-15")); // types 13..15 are not defined (dradec.c plays them as short sequences)
            }
            let c = &mut self.chans[ch];
            c.win_type = w;
            if is_short(w) {
                let n = bs.get(2) as i32 + 1;
                if n as usize >= MAX_CLUSTER {
                    return Err(DraError::Data("4 clusters")); // dradec.c takes at most 3 clusters
                }
                c.num_cluster = n;
                let mut num = 0;
                for cl in 0..(n - 1) as usize {
                    let k = decode(bs, 1).ok_or(DraError::Data("codeword"))? + 1;
                    c.clusters[cl].bin0 = num * 128;
                    c.clusters[cl].block_num = k;
                    num += k;
                }
                if num > h.blocks as i32 - 1 {
                    return Err(DraError::Data("cluster lengths"));
                }
                let cl = (n - 1) as usize;
                c.clusters[cl].bin0 = num * 128;
                c.clusters[cl].block_num = h.blocks as i32 - num;
            } else {
                c.num_cluster = 1;
                c.clusters[0].bin0 = 0;
                c.clusters[0].block_num = 1;
            }
        } else {
            let (w, n) = (self.chans[0].win_type, self.chans[0].num_cluster);
            let src = self.chans[0].clusters;
            let c = &mut self.chans[ch];
            c.win_type = w;
            c.num_cluster = n;
            for (d, s) in c.clusters.iter_mut().zip(&src).take(n as usize) {
                d.bin0 = s.bin0;
                d.block_num = s.block_num;
            }
        }
        let c = &mut self.chans[ch];
        for cl in 0..c.num_cluster as usize {
            c.clusters[cl].sum_diff_all_off = 1;
        }
        Ok(())
    }

    pub(crate) fn parse_codebook(&mut self, bs: &mut Bits, ch: usize) -> Result<(), DraError> {
        let c = &mut self.chans[ch];
        let short = is_short(c.win_type);
        let book = if short { 3 } else { 2 };
        for cl in 0..c.num_cluster as usize {
            let cu = &mut c.clusters[cl];
            cu.num_band = bs.get(5) as i32;
            let mut last = 0;
            for ba in 0..cu.num_band as usize {
                let k = decode_recursive(bs, book).ok_or(DraError::Data("codeword"))? + last + 1;
                cu.bands[ba].edge = k;
                last = k;
            }
        }
        let book = if short { 5 } else { 4 };
        for cl in 0..c.num_cluster as usize {
            let cu = &mut c.clusters[cl];
            if cu.num_band > 0 {
                let mut last = bs.get(4) as i32;
                cu.bands[0].index = last;
                for ba in 1..cu.num_band as usize {
                    let mut k = decode(bs, book).ok_or(DraError::Data("codeword"))?;
                    k -= if k > 8 { 8 } else { 9 };
                    k += last;
                    cu.bands[ba].index = k;
                    last = k;
                }
            }
        }
        Ok(())
    }

    /// The number of step-size bands each cluster uses (DRAGetActCB).
    pub(crate) fn get_act_cb(&mut self, ch: usize) -> Result<(), DraError> {
        let rate = self.header.rate_index;
        let c = &mut self.chans[ch];
        let t = band_edges(c.win_type, rate);
        for cl in 0..c.num_cluster as usize {
            let cu = &mut c.clusters[cl];
            if cu.num_band == 0 {
                cu.max_act_cb = 0;
                continue;
            }
            let max_bin = cu.bands[cu.num_band as usize - 1].edge as i64 * 4;
            let bn = cu.block_num as i64;
            let num = (max_bin + bn - 1) / bn;
            if num > *t.last().unwrap() as i64 {
                return Err(DraError::Data("band edge"));
            }
            let mut cb = 0;
            while (t[cb + 1] as i64) < num {
                cb += 1;
            }
            cu.max_act_cb = cb as i32 + 1;
        }
        Ok(())
    }

    pub(crate) fn parse_qindex(&mut self, bs: &mut Bits, ch: usize) -> Result<(), DraError> {
        let mut diff_index = 0;
        let c = &self.chans[ch];
        let short = is_short(c.win_type);
        let (first, quotient_book) = if short { (SPECTRUM_BOOKS_SHORT, 9) } else { (SPECTRUM_BOOKS_LONG, 8) };
        let bins = &mut self.bins;
        for cl in 0..c.num_cluster as usize {
            let cu = &c.clusters[cl];
            let mut start = cu.bin0 as usize;
            for ba in 0..cu.num_band as usize {
                let end = cu.bin0 as usize + cu.bands[ba].edge as usize * 4;
                if end > BINS || end < start {
                    return Err(DraError::Data("band end"));
                }
                let sel = cu.bands[ba].index;
                if sel == 0 {
                    bins[start..end].fill(0);
                    start = end;
                    continue;
                }
                let sel = sel - 1;
                if !(0..=8).contains(&sel) {
                    return Err(DraError::Data("codebook choice"));
                }
                let bk = first + sel as usize;
                let book = BOOKS[bk - 1];
                if sel == 8 {
                    let max = book.num_codes - 1;
                    let mut ctrl = 0;
                    for b in &mut bins[start..end] {
                        let k = decode(bs, bk).ok_or(DraError::Data("codeword"))?;
                        if k == max {
                            ctrl += 1;
                        }
                        *b = k;
                    }
                    if ctrl > 0 {
                        diff_index = decode_diff(bs, quotient_book, diff_index).ok_or(DraError::Data("codeword"))?;
                        let width = diff_index as u32 + 1;
                        for b in &mut bins[start..end] {
                            if *b == max {
                                *b *= bs.get(width) as i32 + 1;
                                *b += decode(bs, bk).ok_or(DraError::Data("codeword"))?;
                            }
                        }
                    }
                } else if book.dim > 1 {
                    let dim = book.dim as usize;
                    if !(end - start).is_multiple_of(dim) {
                        return Err(DraError::Data("band width")); // band widths are multiples of 4: never on a real frame
                    }
                    for bin in (start..end).step_by(dim) {
                        let mut q = decode(bs, bk).ok_or(DraError::Data("codeword"))?;
                        for b in &mut bins[bin..bin + dim] {
                            *b = q % book.num_codes;
                            q /= book.num_codes;
                        }
                    }
                } else {
                    for b in &mut bins[start..end] {
                        *b = decode(bs, bk).ok_or(DraError::Data("codeword"))?;
                    }
                }
                if book.size != 256 {
                    let half = book.num_codes / 2;
                    for b in &mut bins[start..end] {
                        *b -= half;
                    }
                } else {
                    for b in &mut bins[start..end] {
                        if *b != 0 && bs.bit() == 0 {
                            *b = -*b;
                        }
                    }
                }
                start = end;
            }
        }
        Ok(())
    }

    pub(crate) fn parse_qstep(&mut self, bs: &mut Bits, ch: usize) -> Result<(), DraError> {
        let mut idx = 0;
        let c = &mut self.chans[ch];
        let book = if is_short(c.win_type) { 7 } else { 6 };
        for cl in 0..c.num_cluster as usize {
            let cu = &mut c.clusters[cl];
            for ba in 0..cu.max_act_cb as usize {
                idx = decode_diff(bs, book, idx).ok_or(DraError::Data("codeword"))?;
                cu.qstep[ba] = idx;
            }
        }
        Ok(())
    }

    /// Sum/difference flags of channel `ch` (odd) against its sum channel `ch - 1`.
    pub(crate) fn parse_sum_diff(&mut self, bs: &mut Bits, ch: usize) {
        let jic_cb = self.header.jic_cb;
        let n = self.chans[ch].num_cluster as usize;
        for cl in 0..n {
            let sum_cb = self.chans[ch - 1].clusters[cl].max_act_cb;
            let cu = &mut self.chans[ch].clusters[cl];
            let mut max_cb = sum_cb.max(cu.max_act_cb);
            if jic_cb > 0 {
                max_cb = max_cb.min(jic_cb);
            }
            if max_cb > 0 {
                cu.sum_diff_all_off = bs.bit() as i32;
                for ba in 0..max_cb as usize {
                    cu.bands[ba].sum_diff_on = if cu.sum_diff_all_off == 0 { bs.bit() as i32 } else { 0 };
                }
            }
        }
    }

    pub(crate) fn parse_jic_scale(&mut self, bs: &mut Bits, ch: usize) -> Result<(), DraError> {
        let mut idx = 57;
        let jic_cb = self.header.jic_cb.max(0) as usize;
        let src = self.chans[0].clusters;
        let c = &mut self.chans[ch];
        let book = if is_short(c.win_type) { 7 } else { 6 };
        for (d, s) in c.clusters.iter_mut().zip(&src).take(c.num_cluster as usize) {
            for ba in jic_cb..s.max_act_cb as usize {
                idx = decode_diff(bs, book, idx).ok_or(DraError::Data("codeword"))?;
                d.bands[ba].jic_step = idx;
            }
        }
        Ok(())
    }
}
