// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The digital sound of the chosen CDR service: its audio units, each one DRA frame followed by DRA+ extension bytes, through
//! [`DraDecoder`], out at 48 kHz stereo.
//!
//! Only the DRA frame of a unit goes to the decoder (its length is in its header); the extension bytes after it hold the DRA+ band
//! extension, which is not decoded, and 0x7FFF now and then, which must not be taken for the next frame. A logical frame whose service
//! data was lost is concealed frame by frame (as many frames as the last good logical frame had): the frame after the last good one is
//! that frame again, faded out, then silence of the right length, so the sound keeps its timing; the decoder starts again from silence
//! after the gap. A unit the decoder refuses, or one that decodes far over full scale (the core frame has no CRC: see
//! [`super::dra::MAX_PEAK`]), is concealed the same way.

use super::dra::{DraDecoder, Header};
use super::mux::AudioUnit;
use rusty_air_sdr_dsp::resample::AudioResampler;

pub const OUT_RATE: u32 = 48_000;
const FRAME: usize = 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SoundStats {
    pub frames_ok: u64,
    /// Units the decoder refused.
    pub frames_bad: u64,
    /// Frames concealed because their logical frame was lost.
    pub frames_lost: u64,
    /// Units concealed because they lie in an LDPC code word that failed.
    pub frames_damaged: u64,
    pub rate: u32,
    pub channels: usize,
    /// The units carry DRA+ extension data (band extension, not decoded).
    pub extension: bool,
}

impl SoundStats {
    pub fn text(&self) -> String {
        if self.rate == 0 {
            return String::new();
        }
        format!(
            "DRA {} kHz {}{}; decoded {}, bad {}, lost {}, damaged {}",
            self.rate as f64 / 1000.0,
            if self.channels > 1 { "stereo" } else { "mono" },
            if self.extension { ", core only (DRA+ band extension not decoded)" } else { "" },
            self.frames_ok,
            self.frames_bad,
            self.frames_lost,
            self.frames_damaged
        )
    }
}

pub struct CdrSound {
    dec: DraDecoder,
    /// The last good frame (interleaved stereo at the stream rate), for the fade out.
    last: Vec<f32>,
    bad_run: u32,
    started: bool,
    /// Frames in the last good logical frame.
    per_logical: usize,
    rate: u32,
    rs: [AudioResampler; 2],
    planes: [Vec<f32>; 2],
    res: [Vec<f32>; 2],
    frame: Vec<f32>,
    out: Vec<f32>,
    pub stats: SoundStats,
}

impl Default for CdrSound {
    fn default() -> Self {
        Self::new()
    }
}

fn resampler(rate: u32) -> AudioResampler {
    AudioResampler::new(rate as f64, OUT_RATE as f64)
}

impl CdrSound {
    pub fn new() -> Self {
        CdrSound {
            dec: DraDecoder::new(),
            last: Vec::new(),
            bad_run: 0,
            started: false,
            per_logical: 0,
            rate: 24_000,
            rs: [resampler(24_000), resampler(24_000)],
            planes: [Vec::new(), Vec::new()],
            res: [Vec::new(), Vec::new()],
            frame: Vec::new(),
            out: Vec::new(),
            stats: SoundStats::default(),
        }
    }

    /// The audio units of one logical frame of the service (stream 0 only: a second audio stream is another programme).
    /// `damaged[i]` (missing = false): unit i lies in an LDPC code word that failed. It is concealed like a lost frame, because a
    /// DRA frame has no CRC and damaged bits that still parse can decode to a full-scale burst.
    pub fn units(&mut self, units: &[AudioUnit], damaged: &[bool]) {
        let mut n = 0;
        for (i, u) in units.iter().enumerate().filter(|(_, u)| u.stream == 0) {
            n += 1;
            if damaged.get(i).copied().unwrap_or(false) {
                self.damaged();
            } else {
                self.unit(&u.data);
            }
        }
        if n > 0 {
            self.per_logical = n;
        }
    }

    /// The service data of a logical frame was lost.
    pub fn lost(&mut self) {
        if !self.started {
            return;
        }
        self.dec.reset();
        for _ in 0..self.per_logical.max(1) {
            self.stats.frames_lost += 1;
            self.conceal();
        }
    }

    fn damaged(&mut self) {
        self.stats.frames_damaged += 1;
        if self.started {
            self.dec.reset();
        }
        self.conceal();
    }

    fn unit(&mut self, d: &[u8]) {
        let frame_len = Header::parse(d).map(|h| h.bytes()).filter(|&n| n >= 8 && n <= d.len());
        let r = match frame_len {
            Some(n) => self.dec.decode(&d[..n]).map(|f| {
                self.frame.clear();
                f.pcm_f32(&mut self.frame);
                (f.rate, f.channels, n < d.len())
            }),
            None => Err(super::dra::DraError::Header),
        };
        match r {
            Ok((rate, ch, ext)) => {
                if rate != self.rate {
                    self.rate = rate;
                    self.rs = [resampler(rate), resampler(rate)];
                }
                self.last.clear();
                if ch == 2 {
                    self.last.extend_from_slice(&self.frame);
                } else {
                    self.last.extend(self.frame.iter().flat_map(|&v| [v, v]));
                }
                self.stats.frames_ok += 1;
                self.stats.rate = rate;
                self.stats.channels = ch;
                self.stats.extension = ext;
                self.bad_run = 0;
                self.started = true;
                let last = std::mem::take(&mut self.last);
                self.emit(&last);
                self.last = last;
            }
            Err(_) => {
                self.stats.frames_bad += 1;
                self.conceal();
            }
        }
    }

    fn conceal(&mut self) {
        if !self.started {
            return; // nothing heard yet: nothing to keep in time with
        }
        let mut buf = vec![0f32; 2 * FRAME];
        if self.bad_run == 0 && self.last.len() == buf.len() {
            for (i, (o, s)) in buf.chunks_exact_mut(2).zip(self.last.chunks_exact(2)).enumerate() {
                let g = 1.0 - i as f32 / FRAME as f32;
                o[0] = s[0] * g;
                o[1] = s[1] * g;
            }
        }
        self.bad_run = self.bad_run.saturating_add(1);
        self.emit(&buf);
    }

    fn emit(&mut self, st: &[f32]) {
        for p in self.planes.iter_mut() {
            p.clear();
        }
        for f in st.chunks_exact(2) {
            self.planes[0].push(f[0]);
            self.planes[1].push(f[1]);
        }
        for c in 0..2 {
            self.res[c].clear();
            self.rs[c].process(&self.planes[c], &mut self.res[c]);
        }
        let n = self.res[0].len().min(self.res[1].len());
        self.out.reserve(2 * n);
        for i in 0..n {
            self.out.push(self.res[0][i]);
            self.out.push(self.res[1][i]);
        }
    }

    /// The sound made since the last call (48 kHz, stereo interleaved).
    pub fn take(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.out)
    }

    /// Frames concealed in a row since the last good one (0 while it plays).
    pub fn bad_run(&self) -> u32 {
        self.bad_run
    }

    /// A good frame was decoded since the start or the last [`Self::restart`].
    pub fn started(&self) -> bool {
        self.started
    }

    /// Forget the stream (another service, a new station).
    pub fn restart(&mut self) {
        *self = CdrSound::new();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(d: &[u8]) -> Vec<AudioUnit> {
        let mut v = Vec::new();
        let mut i = 0;
        while i + 2 <= d.len() {
            let n = u16::from_le_bytes([d[i], d[i + 1]]) as usize;
            v.push(AudioUnit { stream: 0, rel_time: 0, data: d[i + 2..i + 2 + n].to_vec() });
            i += 2 + n;
        }
        v
    }

    /// Good units play at 48 kHz stereo; a lost logical frame and a bad unit keep the timing; units of stream 1 are not played; the
    /// sound stays in range; a unit whose extension bytes hold 0x7FFF still decodes once; a unit marked damaged (failed LDPC code
    /// word) is concealed, not decoded.
    #[test]
    fn timing_and_concealment() {
        let u = units(include_bytes!("../../tests/data/dra_guangzhou_stereo.fr"));
        let mut s = CdrSound::new();
        s.lost();
        assert!(s.take().is_empty(), "nothing to keep in time with yet");
        let mut total = 0usize;
        let mut check = |s: &mut CdrSound| {
            let o = s.take();
            assert!(o.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
            total += o.len();
        };
        for c in u.chunks(15) {
            s.units(c, &[]);
            check(&mut s);
        }
        let other: Vec<AudioUnit> = u[..3].iter().map(|x| AudioUnit { stream: 1, ..x.clone() }).collect();
        s.units(&other, &[]);
        check(&mut s);
        s.lost();
        check(&mut s);
        assert_eq!(s.bad_run(), 10, "the last logical frame had 10 units");
        s.units(&[AudioUnit { stream: 0, rel_time: 0, data: vec![0x7F, 0xFF, 0, 0, 0, 0] }], &[]);
        check(&mut s);
        assert_eq!(s.bad_run(), 11);
        s.units(&u[..1], &[]);
        check(&mut s);
        assert_eq!(s.bad_run(), 0);
        s.units(&u[1..3], &[true]);
        check(&mut s);
        assert_eq!((s.stats.frames_damaged, s.bad_run()), (1, 0), "the first unit concealed, the second decoded");
        let frames = u.len() + 10 + 1 + 1 + 2;
        let want = frames as f64 * FRAME as f64 * 2.0 * 2.0;
        assert!((total as f64 - want).abs() < 400.0, "{total} samples, want about {want}");
        assert_eq!((s.stats.frames_ok, s.stats.frames_lost, s.stats.frames_bad), (u.len() as u64 + 2, 10, 1));
        assert!(s.stats.text().starts_with("DRA 24 kHz stereo, core only"), "{}", s.stats.text());
    }
}
