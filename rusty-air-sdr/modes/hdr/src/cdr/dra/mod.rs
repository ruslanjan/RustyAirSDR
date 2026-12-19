// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
// Ported from the DRA decoder dradec.c of maliwen2015/ffmpeg_cavs_dra (MIT, Copyright (c) 2021 maliwen2015). Its FFT and IMDCT are
// FAAD2's (see mdct.rs, GPL-2.0-or-later). The tables are those of the DRA standard (GB/T 22726-2008), as dradec.c holds them.

//! DRA sound (Digital Rise Audio, GB/T 22726): the core of the DRA+ audio units of CDR. A frame is 0x7FFF, a header (frame length in
//! 32-bit words, blocks per frame, sample rate, channels, sum/difference and joint intensity coding), then per channel the window
//! sequence, the band edges and codebook choices, the quantised spectrum (27 Huffman codebooks), the step sizes and the stereo side
//! information. 1024 samples per channel come out of each frame: one 2048-point IMDCT, or eight 256-point ones in up to three clusters.
//!
//! This is a port of dradec.c, the decoder that OnAir loaded as its DRA+ add-on: same operations in the same order, so the samples are
//! the C decoder's (the comparison tool is tools/dra/). Where dradec.c is wrong, this decoder is not (each in the PR and the tests):
//! - joint intensity coding scales with the decoded step index (dradec.c indexes the step table with the band number instead);
//! - the windows SHORT_SHORT2BRIEF and SHORT_BRIEF2BRIEF have their curves the right way round (win.rs);
//! - the sum channel of channel pair n is channel n - 1 (dradec.c reads channel `ch & 2`, wrong from the third pair on);
//! - window types 13 to 15, which the standard does not define, refuse the frame (dradec.c takes them as short sequences and gives
//!   the blocks types 9 to 12);
//! - every index into a table or the spectrum is checked, so a damaged frame is refused, never read or written out of bounds;
//! - a frame that decodes far over full scale is refused ([`MAX_PEAK`]): the core frame has no CRC.
//!
//! Not decoded: the auxiliary data after the core frame, which carries DRA+'s bandwidth extension and parametric stereo (dradec.c
//! skips it too). So CDR plays the core only: its 24 kHz streams sound band-limited.

mod bits;
#[rustfmt::skip]
mod books;
mod huff;
mod mdct;
// %.9e values from the compiled C: more digits than f32 holds, so each parses to the C float
#[allow(clippy::excessive_precision)]
#[rustfmt::skip]
mod mdct_tables;
mod parse;
mod recon;
#[cfg(test)]
mod tests;
mod win;
// %.9e values from the compiled C: more digits than f32 holds, so each parses to the C float
#[allow(clippy::excessive_precision)]
#[rustfmt::skip]
mod win_tables;

use bits::Bits;
use mdct::Imdct;

const MAX_BAND: usize = 32;
const MAX_BLOCK: usize = 8;
const MAX_CLUSTER: usize = 4;
const BINS: usize = 1024;
const MAX_CHANNEL: usize = 8;

/// A frame whose samples reach this many times full scale is refused (a damaged frame that still parses; real sound stays below
/// full scale, which dradec.c clips to).
pub const MAX_PEAK: f32 = 2.0;

/// Sample rates of the 4-bit index (index 4 is 22 050 Hz; dradec.c's table says 22 100).
pub const RATES: [u32; 13] = [8000, 12000, 11025, 16000, 22050, 24000, 32000, 44100, 48000, 88200, 96000, 176400, 192000];

pub(crate) const WIN_LONG_LONG2LONG: i32 = 0;
pub(crate) const WIN_LONG_BRIEF2SHORT: i32 = 8;
pub(crate) const WIN_SHORT_SHORT2SHORT: i32 = 9;
pub(crate) const WIN_SHORT_SHORT2BRIEF: i32 = 10;
pub(crate) const WIN_SHORT_BRIEF2BRIEF: i32 = 11;
pub(crate) const WIN_SHORT_BRIEF2SHORT: i32 = 12;

pub(crate) fn is_short(w: i32) -> bool {
    w > WIN_LONG_BRIEF2SHORT
}

/// Why a frame gave no sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraError {
    /// No 0x7FFF, a header out of range, or fewer bytes than the header says.
    Header,
    /// Not 8 blocks per frame, or more than 8 channels (dradec.c decodes neither).
    Unsupported,
    /// The frame data does not parse (no such codeword, an index out of range): what failed.
    Data(&'static str),
    /// Decoded, but far over full scale ([`MAX_PEAK`]).
    Loud,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Header {
    /// 0: the short header of up to 8 channels; 1: the long one.
    pub kind: u32,
    /// Frame length in 32-bit words.
    pub words: usize,
    pub blocks: usize,
    pub rate_index: usize,
    pub normal_channels: usize,
    pub lfe_channels: usize,
    pub aux_data: bool,
    pub sum_diff: bool,
    pub jic: bool,
    /// First band of joint intensity coding.
    pub jic_cb: i32,
}

impl Header {
    /// The header of the frame at the start of `d` (DRAParseHeader).
    pub fn parse(d: &[u8]) -> Option<Header> {
        if d.len() < 6 || d[0] != 0x7F || d[1] != 0xFF {
            return None;
        }
        let mut b = Bits::new(&d[2..]);
        let kind = b.bit();
        let mut h = Header { kind, ..Header::default() };
        h.words = b.get(if kind == 0 { 10 } else { 13 }) as usize;
        h.blocks = 1 << b.get(2);
        h.rate_index = b.get(4) as usize;
        h.normal_channels = b.get(if kind == 0 { 3 } else { 6 }) as usize + 1;
        h.lfe_channels = b.get(if kind == 0 { 1 } else { 2 }) as usize;
        h.aux_data = b.bit() == 1;
        if kind == 0 && h.normal_channels > 1 {
            h.sum_diff = b.bit() == 1;
            h.jic = b.bit() == 1;
            if h.jic {
                h.jic_cb = b.get(5) as i32 + 1;
            }
        }
        if h.rate_index > 12 || h.words < 1 {
            return None;
        }
        Some(h)
    }

    pub fn bytes(&self) -> usize {
        self.words * 4
    }

    pub fn rate(&self) -> u32 {
        RATES[self.rate_index]
    }

    pub fn channels(&self) -> usize {
        self.normal_channels + self.lfe_channels
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Band {
    pub edge: i32,
    pub index: i32,
    pub sum_diff_on: i32,
    pub jic_step: i32,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Cluster {
    pub block_num: i32,
    pub bin0: i32,
    pub num_band: i32,
    pub bands: [Band; MAX_BAND],
    pub max_act_cb: i32,
    pub qstep: [i32; MAX_BAND],
    pub sum_diff_all_off: i32,
}

#[derive(Clone)]
pub(crate) struct Chan {
    pub win_type: i32,
    pub last_win_type: i32,
    pub num_cluster: i32,
    pub blocks: [i32; MAX_BLOCK],
    pub clusters: [Cluster; MAX_CLUSTER],
    pub overlay: [f32; BINS],
    pub samples: [f32; BINS],
    pub factor: [f32; BINS],
    pub deint: [f32; BINS],
}

impl Default for Chan {
    fn default() -> Self {
        Chan {
            win_type: 0,
            last_win_type: 0,
            num_cluster: 0,
            blocks: [0; MAX_BLOCK],
            clusters: [Cluster::default(); MAX_CLUSTER],
            overlay: [0.0; BINS],
            samples: [0.0; BINS],
            factor: [0.0; BINS],
            deint: [0.0; BINS],
        }
    }
}

/// One decoded frame: 1024 samples per output channel, in the C decoder's scale (full scale 32768), not yet clipped.
pub struct DraFrame<'a> {
    pub rate: u32,
    /// 1 or 2: the first two normal channels (a 5.1 stream gives its front pair).
    pub channels: usize,
    pub left: &'a [f32; BINS],
    pub right: &'a [f32; BINS],
}

impl DraFrame<'_> {
    /// Interleaved 16-bit samples as dradec.c gives them: clipped to the 16-bit range, then truncated toward zero.
    pub fn pcm_i16(&self, out: &mut Vec<i16>) {
        for i in 0..BINS {
            out.push(self.left[i].clamp(-32768.0, 32767.0) as i16);
            if self.channels == 2 {
                out.push(self.right[i].clamp(-32768.0, 32767.0) as i16);
            }
        }
    }

    /// Interleaved samples scaled to +-1.0, clipped as [`Self::pcm_i16`] clips.
    pub fn pcm_f32(&self, out: &mut Vec<f32>) {
        for i in 0..BINS {
            out.push(self.left[i].clamp(-32768.0, 32767.0) / 32768.0);
            if self.channels == 2 {
                out.push(self.right[i].clamp(-32768.0, 32767.0) / 32768.0);
            }
        }
    }
}

/// A DRA decoder: feed it whole frames, one at a time.
pub struct DraDecoder {
    pub(crate) header: Header,
    pub(crate) chans: Vec<Chan>,
    pub(crate) bins: [i32; BINS],
    pub(crate) out: [f32; 2 * BINS],
    pub(crate) mdct256: Imdct,
    pub(crate) mdct2048: Imdct,
    /// Format of the stream so far (rate index, normal channels, LFE channels).
    format: Option<(usize, usize, usize)>,
    pub frames: u64,
    /// Frames louder than this many times full scale are refused; [`MAX_PEAK`] unless a comparison with dradec.c turns it off.
    pub peak_limit: f32,
}

impl Default for DraDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl DraDecoder {
    pub fn new() -> Self {
        DraDecoder {
            header: Header::default(),
            chans: vec![Chan::default(); MAX_CHANNEL],
            bins: [0; BINS],
            out: [0.0; 2 * BINS],
            mdct256: Imdct::new(256),
            mdct2048: Imdct::new(2048),
            format: None,
            frames: 0,
            peak_limit: MAX_PEAK,
        }
    }

    /// Forget the stream: overlap, window history and format (a new service, or a gap).
    pub fn reset(&mut self) {
        for c in &mut self.chans {
            *c = Chan::default();
        }
        self.format = None;
    }

    /// The header of the last frame given to [`Self::decode`].
    pub fn header(&self) -> &Header {
        &self.header
    }

    /// Decodes one frame (`frame` holds at least the header's frame length; anything after it is ignored). A refused frame leaves
    /// silence in the overlap, as dradec.c does.
    pub fn decode(&mut self, frame: &[u8]) -> Result<DraFrame<'_>, DraError> {
        let h = Header::parse(frame).ok_or(DraError::Header)?;
        if frame.len() < h.bytes() {
            return Err(DraError::Header);
        }
        if h.channels() > MAX_CHANNEL || h.blocks != MAX_BLOCK {
            return Err(DraError::Unsupported);
        }
        let fmt = (h.rate_index, h.normal_channels, h.lfe_channels);
        if self.format.is_some_and(|f| f != fmt) {
            self.reset();
        }
        self.format = Some(fmt);
        self.header = h;
        let mut bs = Bits::new(&frame[2..h.bytes()]);
        // the header again, to stand after it
        bs.skip(if h.kind == 0 { 1 + 10 + 2 + 4 + 3 + 1 + 1 } else { 1 + 13 + 2 + 4 + 6 + 2 + 1 });
        if h.kind == 0 && h.normal_channels > 1 {
            bs.skip(2 + if h.jic { 5 } else { 0 });
        }
        let r = self.frame_body(&mut bs).and_then(|()| self.check_peak());
        if let Err(e) = r {
            for c in &mut self.chans[..h.normal_channels] {
                c.overlay = [0.0; BINS];
                c.last_win_type = 0;
            }
            return Err(e);
        }
        self.frames += 1;
        let nn = h.normal_channels;
        Ok(DraFrame {
            rate: h.rate(),
            channels: nn.min(2),
            left: &self.chans[0].samples,
            right: &self.chans[if nn > 1 { 1 } else { 0 }].samples,
        })
    }

    fn check_peak(&self) -> Result<(), DraError> {
        let lim = self.peak_limit * 32768.0;
        for c in &self.chans[..self.header.normal_channels.min(2)] {
            if c.samples.iter().any(|v| !v.is_finite() || v.abs() > lim) {
                return Err(DraError::Loud);
            }
        }
        Ok(())
    }

    /// DRADecodeFrame after the header.
    fn frame_body(&mut self, bs: &mut Bits) -> Result<(), DraError> {
        let h = self.header;
        for ch in 0..h.normal_channels {
            self.bins = [0; BINS];
            self.chans[ch].factor = [0.0; BINS];
            self.parse_win_sequence(bs, ch)?;
            self.parse_codebook(bs, ch)?;
            self.get_act_cb(ch)?;
            self.parse_qindex(bs, ch)?;
            self.parse_qstep(bs, ch)?;
            let odd = ch & 1 == 1;
            if h.sum_diff && odd {
                self.parse_sum_diff(bs, ch);
            }
            self.inverse_quant(ch)?;
            if h.jic && ch != 0 {
                self.parse_jic_scale(bs, ch)?;
                self.apply_jic(ch);
            }
            if h.sum_diff && odd {
                self.sum_diff(ch);
                self.deinterlace(ch - 1);
                self.deinterlace(ch);
            } else {
                self.deinterlace(ch);
            }
            self.short_window_types(ch);
            if h.sum_diff {
                if odd {
                    self.reconstruct(ch - 1);
                    self.reconstruct(ch);
                }
            } else {
                self.reconstruct(ch);
            }
        }
        for ch in h.normal_channels..h.channels() {
            // LFE: one long block; as in dradec.c a parse failure here ends the LFE channels, not the frame
            self.bins = [0; BINS];
            let c = &mut self.chans[ch];
            c.factor = [0.0; BINS];
            c.win_type = WIN_LONG_LONG2LONG;
            c.num_cluster = 1;
            c.clusters[0].block_num = 1;
            c.clusters[0].bin0 = 0;
            if self.parse_codebook(bs, ch).is_err() {
                break;
            }
            let _ = self.get_act_cb(ch);
            if self.parse_qindex(bs, ch).is_err() || self.parse_qstep(bs, ch).is_err() {
                break;
            }
            self.inverse_quant(ch)?;
            self.short_window_types(ch);
            self.deinterlace(ch);
            self.reconstruct(ch);
        }
        Ok(())
    }
}
