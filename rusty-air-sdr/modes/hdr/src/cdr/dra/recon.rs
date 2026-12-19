// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
// Ported from the DRA decoder dradec.c of maliwen2015/ffmpeg_cavs_dra (MIT, Copyright (c) 2021 maliwen2015).

//! From quantised spectrum to samples: inverse quantisation, joint intensity, sum/difference, de-interleaving of short blocks, the
//! window type of each short block, and the IMDCT with windowing and overlap-add (DRAInverseQuant ... DRAReconstructChannel).

use super::parse::band_edges;
use super::win::window;
use super::win_tables::{QSTEP, QSTEP_JIC};
use super::*;

impl DraDecoder {
    pub(crate) fn inverse_quant(&mut self, ch: usize) -> Result<(), DraError> {
        let rate = self.header.rate_index;
        let c = &mut self.chans[ch];
        let t = band_edges(c.win_type, rate);
        for cl in 0..c.num_cluster as usize {
            let cu = &c.clusters[cl];
            for ba in 0..cu.max_act_cb as usize {
                let start = (cu.bin0 + cu.block_num * t[ba] as i32) as usize;
                let end = (cu.bin0 + cu.block_num * t[ba + 1] as i32) as usize;
                if start >= BINS || end > BINS {
                    return Err(DraError::Data("step band"));
                }
                let step = QSTEP[cu.qstep[ba] as usize];
                for bin in start..end {
                    c.factor[bin] = self.bins[bin] as f32 * step;
                }
            }
        }
        Ok(())
    }

    /// Bands from jic_cb up: channel 0's spectrum scaled by this channel's decoded step (dradec.c used the band number as the index).
    pub(crate) fn apply_jic(&mut self, ch: usize) {
        let (rate, jic_cb) = (self.header.rate_index, self.header.jic_cb.max(0) as usize);
        let (src, rest) = self.chans.split_at_mut(ch);
        let (src, c) = (&src[0], &mut rest[0]);
        let t = band_edges(c.win_type, rate);
        for cl in 0..c.num_cluster as usize {
            let cu = &c.clusters[cl];
            for ba in jic_cb..src.clusters[cl].max_act_cb as usize {
                let start = (cu.bin0 + cu.block_num * t[ba] as i32) as usize;
                let end = ((cu.bin0 + cu.block_num * t[ba + 1] as i32) as usize).min(BINS);
                let step = QSTEP_JIC[cu.bands[ba].jic_step as usize];
                for bin in start.min(end)..end {
                    c.factor[bin] = src.factor[bin] * step;
                }
            }
        }
    }

    /// Channel `ch` (odd) and its sum channel `ch - 1`: (s, d) -> (s + d, s - d) in the bands that say so.
    pub(crate) fn sum_diff(&mut self, ch: usize) {
        let (rate, jic_cb) = (self.header.rate_index, self.header.jic_cb);
        let (a, b) = self.chans.split_at_mut(ch);
        let (s, c) = (&mut a[ch - 1], &mut b[0]);
        let t = band_edges(c.win_type, rate);
        for cl in 0..c.num_cluster as usize {
            let cu = &c.clusters[cl];
            let mut max_cb = s.clusters[cl].max_act_cb.max(cu.max_act_cb);
            if jic_cb > 0 {
                max_cb = max_cb.min(jic_cb);
            }
            if cu.sum_diff_all_off != 0 {
                continue;
            }
            for ba in 0..max_cb as usize {
                if cu.bands[ba].sum_diff_on == 0 {
                    continue;
                }
                let start = (cu.bin0 + cu.block_num * t[ba] as i32) as usize;
                let end = ((cu.bin0 + cu.block_num * t[ba + 1] as i32) as usize).min(BINS);
                for bin in start.min(end)..end {
                    let sum = s.factor[bin] + c.factor[bin];
                    let diff = s.factor[bin] - c.factor[bin];
                    s.factor[bin] = sum;
                    c.factor[bin] = diff;
                }
            }
        }
    }

    /// Short blocks: the spectrum of a cluster is interleaved over its blocks; put each block's 128 coefficients together.
    pub(crate) fn deinterlace(&mut self, ch: usize) {
        let c = &mut self.chans[ch];
        if !is_short(c.win_type) {
            return;
        }
        for cl in 0..c.num_cluster as usize {
            let cu = c.clusters[cl];
            let (bin0, bn) = (cu.bin0 as usize, cu.block_num as usize);
            for bl in 0..bn {
                let mut q = bin0 + bl;
                for n in 0..128 {
                    c.deint[bin0 + bl * 128 + n] = c.factor[q];
                    q += bn;
                }
            }
        }
    }

    /// The window type of each of the 8 short blocks (DRAGetShortWindowType): brief windows at cluster starts and the blocks next
    /// to them, short ones elsewhere.
    pub(crate) fn short_window_types(&mut self, ch: usize) {
        let nb = self.header.blocks;
        let c = &mut self.chans[ch];
        if !is_short(c.win_type) {
            c.blocks[0] = c.win_type;
            return;
        }
        let b = &mut c.blocks;
        b[0] = if c.win_type == WIN_SHORT_SHORT2SHORT || c.win_type == WIN_SHORT_SHORT2BRIEF {
            if c.last_win_type == WIN_SHORT_BRIEF2BRIEF { WIN_SHORT_BRIEF2SHORT } else { WIN_SHORT_SHORT2SHORT }
        } else {
            WIN_SHORT_BRIEF2BRIEF
        };
        for x in b.iter_mut().take(nb).skip(1) {
            *x = WIN_SHORT_SHORT2SHORT;
        }
        let mut bl = 0;
        for cl in 0..(c.num_cluster - 1).max(0) as usize {
            bl += c.clusters[cl].block_num as usize;
            b[bl] = WIN_SHORT_BRIEF2BRIEF;
        }
        for bl in 0..nb {
            if b[bl] != WIN_SHORT_BRIEF2BRIEF {
                continue;
            }
            if bl > 0 {
                if b[bl - 1] == WIN_SHORT_SHORT2SHORT {
                    b[bl - 1] = WIN_SHORT_SHORT2BRIEF;
                }
                if b[bl - 1] == WIN_SHORT_BRIEF2SHORT {
                    b[bl - 1] = WIN_SHORT_BRIEF2BRIEF;
                }
            }
            if bl < nb - 1 && b[bl + 1] == WIN_SHORT_SHORT2SHORT {
                b[bl + 1] = WIN_SHORT_BRIEF2SHORT;
            }
        }
        let to_brief = c.win_type == WIN_SHORT_SHORT2BRIEF || c.win_type == WIN_SHORT_BRIEF2BRIEF;
        let last = &mut b[nb - 1];
        if to_brief {
            if *last == WIN_SHORT_SHORT2SHORT {
                *last = WIN_SHORT_SHORT2BRIEF;
            } else if *last == WIN_SHORT_BRIEF2SHORT {
                *last = WIN_SHORT_BRIEF2BRIEF;
            }
        }
    }

    pub(crate) fn reconstruct(&mut self, ch: usize) {
        let nb = self.header.blocks;
        let c = &mut self.chans[ch];
        let out = &mut self.out;
        if !is_short(c.win_type) {
            let w = window(c.win_type as usize);
            self.mdct2048.run(&c.factor, out);
            for i in 0..BINS {
                c.samples[i] = out[i] * w[i] + c.overlay[i];
            }
            for i in 0..BINS {
                c.overlay[i] = out[BINS + i] * w[BINS + i];
            }
            c.last_win_type = c.win_type;
            return;
        }
        // eight 256-point blocks at a hop of 128, centred in the frame: the first four (and half of the fifth) end in this frame's
        // samples, the rest in the overlap for the next frame (dradec.c's pointer walk, written with indices)
        let n = nb;
        let n2 = n / 2;
        let sl = BINS / n; // 128
        let sl2 = sl / 2;
        let pos = (BINS - sl) / 2; // 448
        let samples_head: [f32; BINS] = c.overlay;
        c.samples[..pos].copy_from_slice(&samples_head[..pos]);
        // `out` holds block i at [2 sl i, 2 sl i + 2 sl)
        let mut prev_w = window(c.blocks[0] as usize);
        for i in 0..n {
            let w = window(c.blocks[i] as usize);
            let (head, tail) = out.split_at_mut(2 * sl * i);
            self.mdct256.run(&c.deint[i * sl..(i + 1) * sl], &mut tail[..2 * sl]);
            let cur = &tail[..2 * sl];
            let last = if i > 0 { &head[2 * sl * (i - 1) + sl..2 * sl * i] } else { &head[..0] };
            let lw = &prev_w[sl..];
            // block i adds into time [pos + i sl, pos + (i + 2) sl); its first half overlaps block i - 1's second half
            let t0 = pos + i * sl;
            for j in 0..sl {
                let v = if i == 0 { samples_head[t0 + j] + cur[j] * w[j] } else { last[j] * lw[j] + cur[j] * w[j] };
                let t = t0 + j;
                if i < n2 || (i == n2 && j < sl2) {
                    c.samples[t] = v;
                } else {
                    c.overlay[t - BINS] = v;
                }
            }
            if i == n - 1 {
                for j in 0..sl {
                    c.overlay[t0 + sl + j - BINS] = cur[sl + j] * w[sl + j];
                }
                let end = t0 + 2 * sl - BINS;
                c.overlay[end..].fill(0.0);
                c.last_win_type = c.blocks[i];
            }
            prev_w = w;
        }
    }
}
