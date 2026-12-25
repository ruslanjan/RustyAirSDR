// SPDX-License-Identifier: GPL-3.0-or-later
//! Voice receivers at 48 kHz: the shared parts and AM (SSB and CW are in `ssb.rs`).
//!
//! Port of the VFO channel of `core/src/engine/vfo.cpp` (channel filter, then
//! per-mode demodulator, AGC and squelch). Changes from the C++: the NFM
//! squelch is a noise squelch (out-of-band discriminator noise) with an
//! absolute power floor instead of a fixed dBFS threshold, the NFM audio gets
//! a 300 Hz high-pass (CTCSS) and a 3 kHz low-pass, AM carrier presence comes
//! from a carrier PLL, and SSB uses the Weaver demodulator of `rusty-air-sdr-dsp`.

use super::amss::AmssDecoder;
use rusty_air_sdr_core::{
    AudioBlock, Complex32, Decode, Error, ModeId, Param, ParamKind, Receiver, Result, RxOutput,
    RxStatus,
};
use rusty_air_sdr_dsp::fir::{Window, lowpass_taps_with};
use rusty_air_sdr_dsp::util::{mean_power, power_to_db};
use rusty_air_sdr_dsp::{Agc, AmDemod, ComplexFir, DcBlocker, Pll, Resampler};
use std::collections::VecDeque;

pub(super) const FS: f32 = 48_000.0;
pub(super) const RATE: u32 = 48_000;

/// The band the input noise is assumed to fill: the engine's resampler keeps
/// 80 % of the 48 kHz.
const NOISE_BW: f32 = 0.8 * FS;

/// Channel level, and an SNR estimate from the power inside the receiver's
/// pass band against the power outside it (taken as noise only).
#[derive(Debug, Clone)]
pub(super) struct Meter {
    pub(super) level_db: f32,
    band_hz: f32,
    p_all: f32,
    p_band: f32,
}

impl Meter {
    pub(super) fn new(band_hz: f32) -> Self {
        Meter {
            level_db: -200.0,
            band_hz: band_hz.clamp(10.0, 0.5 * NOISE_BW),
            p_all: 0.0,
            p_band: 0.0,
        }
    }
    /// `band_power`: mean power of the block inside the pass band (complex-equivalent).
    pub(super) fn update(&mut self, block: &[Complex32], band_power: f32) {
        if block.is_empty() {
            return;
        }
        let p = mean_power(block);
        let db = power_to_db(p);
        self.level_db = if self.level_db <= -199.0 {
            db
        } else {
            self.level_db + 0.3 * (db - self.level_db)
        };
        let k = 1.0 - (-(block.len() as f32) / (0.2 * FS)).exp();
        self.p_all += (p - self.p_all) * k;
        self.p_band += (band_power - self.p_band) * k;
        if !self.p_all.is_finite() || !self.p_band.is_finite() || !self.level_db.is_finite() {
            *self = Meter::new(self.band_hz);
        }
    }
    pub(super) fn snr_db(&self) -> Option<f32> {
        if self.p_all <= 0.0 {
            return None;
        }
        let noise = (self.p_all - self.p_band).max(self.p_all * 1e-9) * self.band_hz
            / (NOISE_BW - self.band_hz);
        let snr = power_to_db((self.p_band - noise).max(1e-30) / noise);
        snr.is_finite().then_some(snr.max(0.0))
    }
}

pub(super) fn push_audio(out: &mut RxOutput, audio: &[f32]) {
    if audio.is_empty() {
        return;
    }
    match &mut out.audio {
        Some(a) if a.rate == RATE && a.channels == 1 => a.samples.extend_from_slice(audio),
        _ => {
            out.audio = Some(AudioBlock {
                rate: RATE,
                channels: 1,
                samples: audio.to_vec(),
            })
        }
    }
}

pub(super) fn clean(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// Limits of the AM channel width, Hz. Down to 40 Hz to pick out one line
/// of a radar or a carrier (sweeps per second of an HF radar).
const AM_BW: (f32, f32) = (40.0, 20_000.0);

/// Below this width the AM channel is filtered at a lower rate (see [`Narrow`]).
const AM_NARROW_BELOW: f32 = 2_000.0;

/// Reject strong adjacent carriers and their sidebands before the
/// envelope detector turns them into audible beats.
fn am_channel(bw: f32, rate: f32) -> ComplexFir {
    ComplexFir::new(lowpass_taps_with(
        0.5 * bw / rate,
        0.2 * bw / rate,
        Window::Kaiser { atten_db: 100.0 },
    ))
}

/// A channel narrower than [`AM_NARROW_BELOW`]: the 48 kHz samples go down
/// to about 8 times the width, through the channel filter there (a filter
/// this narrow at 48 kHz would need tens of thousands of taps) and back up
/// to 48 kHz, so the rest of the receiver is the same as for a wide channel.
struct Narrow {
    down: Resampler,
    chan: ComplexFir,
    up: Resampler,
    low: Vec<Complex32>,
    filtered: Vec<Complex32>,
}

impl Narrow {
    fn new(bw: f32) -> Self {
        let factor = (FS / (8.0 * bw)).floor().max(2.0);
        let rate = FS / factor;
        Narrow {
            down: Resampler::new(f64::from(FS), f64::from(rate)),
            chan: am_channel(bw, rate),
            up: Resampler::new(f64::from(rate), f64::from(FS)),
            low: Vec::new(),
            filtered: Vec::new(),
        }
    }

    fn process(&mut self, iq: &[Complex32], out: &mut Vec<Complex32>) {
        self.down.process(iq, &mut self.low);
        self.chan.process(&self.low, &mut self.filtered);
        self.up.process(&self.filtered, out);
    }
}

/// A setting's number, checked against its range.
pub(super) fn number(key: &str, value: &str, min: f32, max: f32) -> Result<f32> {
    match value.trim().parse::<f32>() {
        Ok(v) if v.is_finite() && v >= min && v <= max => Ok(v),
        _ => Err(Error::Format(format!(
            "{key}: \"{value}\" is not a number from {min} to {max}"
        ))),
    }
}

pub(super) fn float_param(key: &str, label: &str, value: f32, min: f32, max: f32) -> Param {
    Param {
        key: key.into(),
        label: label.into(),
        value: format!("{value}"),
        kind: ParamKind::Float {
            min: f64::from(min),
            max: f64::from(max),
        },
    }
}

// ---------------------------------------------------------------- AM

// Give the gain detector two 5 ms attack times to settle, then fade in
// over the same interval. Keep processing every sample during tune-in.
const AM_FADE_SAMPLES: usize = (FS * 0.010) as usize;

// Covers the longest full-rate channel filter (771 taps at 2 kHz).
const AM_HISTORY: usize = 1_024;

/// Estimate the envelope's mean for gain control. Cascading 31 Hz poles
/// rejects audio, but delays the estimate enough to miss the bottom of a
/// fade. Extrapolate the last three stages to cancel the first two orders
/// of lag (Taylor expansion of H^-9 about H=1, H being one pole).
#[derive(Default)]
struct FadeTracker {
    stages: [f64; 11],
    settled: usize,
    modulation: f32,
    slow_mod: f32,
    slow_level: f32,
    fade_score: f32,
}

impl FadeTracker {
    fn correct(&mut self, envelope: f32, carrier: f32, audio: f32) -> f32 {
        if !envelope.is_finite() {
            return audio;
        }
        let mut v = f64::from(envelope);
        for stage in &mut self.stages {
            *stage += (std::f64::consts::TAU * 31.0 / f64::from(FS)) * (v - *stage);
            v = *stage;
        }
        let s = &self.stages;
        // A large discrepancy signals a step or dropout. Use the normal
        // detector until the filters settle, then blend over 100 ms.
        let fast = s[1] as f32;
        if carrier < 1e-12 || fast > 2.0 * carrier || fast < 0.2 * carrier {
            self.settled = 0;
            self.fade_score = 0.0;
            return audio;
        }
        self.settled = self.settled.saturating_add(1);
        // Compare audio and carrier amplitudes over the same 50 ms as
        // AmDemod. Prime their 200 ms averages before measuring changes.
        const SHORT: f32 = 1.0 / (FS * 0.05);
        const LONG: f32 = 1.0 / (FS * 0.2);
        self.modulation += SHORT * ((envelope - fast).abs() - self.modulation);
        if self.settled < (FS * 0.2) as usize {
            self.slow_level = carrier;
            self.slow_mod = self.modulation;
            return audio;
        }
        self.slow_mod += LONG * (self.modulation - self.slow_mod);
        self.slow_level += LONG * (carrier - self.slow_level);
        // In flat fading both fractional changes agree. Require audio
        // to follow at least 70% of the carrier movement on average.
        // A small dead band keeps steady bass out of the gain loop.
        let dc = (carrier - self.slow_level) / (carrier + self.slow_level);
        let ac = (self.modulation - self.slow_mod) / (self.modulation + self.slow_mod + 1e-12);
        self.fade_score += LONG * (dc * (ac - 0.7 * dc) - self.fade_score);
        let weight = ((self.fade_score - 0.0005) * 300.0).clamp(0.0, 1.0);
        let blend = ((self.settled as f32 / FS - 0.2) * 10.0).clamp(0.0, 1.0);
        // Limit extrapolation against the first two stages and cap the
        // extra gain at 2.5x. Keep the original slow carrier for DC removal.
        let predicted = (55.0 * s[8] - 99.0 * s[9] + 45.0 * s[10]) as f32;
        let level = predicted.clamp(0.6 * fast, 1.5 * fast).max(0.4 * carrier);
        let tracked = ((envelope - carrier) / level).clamp(-2.0, 2.0);
        audio + weight * blend * (tracked - audio)
    }
}

/// AM: 10 kHz channel, envelope, DC block, AGC; carrier lock from a PLL.
/// AMSS (the station name in the phase of the carrier) is decoded when present.
pub struct AmReceiver {
    bandwidth_hz: f32,
    chan: ComplexFir,
    /// The channel filter of a narrow channel, in place of `chan`.
    narrow: Option<Narrow>,
    history: VecDeque<Complex32>,
    am: AmDemod,
    fade: FadeTracker,
    dc: DcBlocker<f32>,
    agc: Agc,
    startup_samples: usize,
    pll: Pll,
    amss: AmssDecoder,
    /// The AMSS service and label that were reported last.
    amss_seen: (u32, String),
    decodes: u64,
    meter: Meter,
    buf: Vec<Complex32>,
    audio: Vec<f32>,
}

impl Default for AmReceiver {
    fn default() -> Self {
        Self::new()
    }
}

impl AmReceiver {
    pub fn new() -> Self {
        Self::with_bandwidth(10_000.0)
    }

    /// AM with a channel this wide, Hz (40 Hz to 20 kHz).
    pub fn with_bandwidth(bandwidth_hz: f32) -> Self {
        let bw = bandwidth_hz.clamp(AM_BW.0, AM_BW.1);
        let narrow = bw < AM_NARROW_BELOW;
        AmReceiver {
            bandwidth_hz: bw,
            chan: if narrow {
                ComplexFir::new(vec![1.0])
            } else {
                am_channel(bw, FS)
            },
            narrow: narrow.then(|| Narrow::new(bw)),
            history: VecDeque::new(),
            am: AmDemod::new(FS),
            fade: FadeTracker::default(),
            // the sound of a narrow channel is below bw / 2: keep most of it
            dc: DcBlocker::new(FS, (bw / 8.0).clamp(2.0, 30.0)),
            agc: Agc::new(FS, 0.5, 0.005, 0.5, 100.0),
            startup_samples: 0,
            pll: Pll::new(FS, 0.0, 30.0, 3_000.0),
            amss: AmssDecoder::new(f64::from(FS)),
            amss_seen: (0, String::new()),
            decodes: 0,
            meter: Meter::new(bw),
            buf: Vec::new(),
            audio: Vec::new(),
        }
    }

    fn change_bandwidth(&mut self, bw: f32) {
        // A bandwidth drag can update faster than the AGC attack. Keep the
        // detector and gain running, and prime just the new channel filter.
        let history = self.history.make_contiguous();
        if bw < AM_NARROW_BELOW {
            self.fade = FadeTracker::default();
            let mut narrow = Narrow::new(bw);
            narrow.process(history, &mut self.buf);
            self.narrow = Some(narrow);
        } else {
            self.narrow = None;
            self.chan = am_channel(bw, FS);
            let start = history.len().saturating_sub(self.chan.taps().len());
            self.chan.process(&history[start..], &mut self.buf);
        }
        let cutoff = |width: f32| (width / 8.0).clamp(2.0, 30.0);
        if cutoff(self.bandwidth_hz) != cutoff(bw) {
            self.dc = DcBlocker::new(FS, cutoff(bw));
        }
        self.meter = Meter::new(bw);
        self.bandwidth_hz = bw;
    }
}

impl Receiver for AmReceiver {
    fn mode(&self) -> ModeId {
        crate::analog::AM
    }

    fn process(&mut self, iq: &[Complex32], out: &mut RxOutput) {
        if iq.is_empty() {
            return;
        }
        let recent = &iq[iq.len().saturating_sub(AM_HISTORY)..];
        let discard = (self.history.len() + recent.len()).saturating_sub(AM_HISTORY);
        self.history.drain(..discard);
        self.history.extend(recent);
        match self.narrow.as_mut() {
            Some(n) => n.process(iq, &mut self.buf),
            None => self.chan.process(iq, &mut self.buf),
        }
        self.meter.update(iq, mean_power(&self.buf));
        self.audio.clear();
        for &x in &self.buf {
            self.pll.process_complex(x);
            let mut a = self.am.process_sample(x);
            // Preserve sub-audio modulation on very narrow channels.
            if self.narrow.is_none() {
                a = self.fade.correct(x.norm(), self.am.carrier(), a);
            }
            let a = self.dc.process_sample(a);
            let mut audio = clean(self.agc.process_sample(a));
            if self.startup_samples < 2 * AM_FADE_SAMPLES {
                // Leading silence (including filter delay) cannot train the AGC.
                if self.startup_samples != 0 || a != 0.0 {
                    self.startup_samples += 1;
                }
                let pos = self.startup_samples.saturating_sub(AM_FADE_SAMPLES);
                audio *= pos as f32 / AM_FADE_SAMPLES as f32;
            }
            self.audio.push(audio);
        }
        push_audio(out, &self.audio);
        self.amss.feed(&self.buf);
        let a = self.amss.status();
        if a.locked && (a.service_id, &a.label) != (self.amss_seen.0, &self.amss_seen.1) {
            self.amss_seen = (a.service_id, a.label.clone());
            self.decodes += 1;
            let id = format!("{:06X}", a.service_id);
            let summary = if a.label.is_empty() {
                format!("AMSS service {id}")
            } else {
                format!("AMSS \"{}\" service {id}", a.label)
            };
            out.decodes.push(
                Decode::new(crate::analog::AM, summary)
                    .field("service_id", id)
                    .field("label", a.label.clone()),
            );
        }
    }

    fn status(&self) -> RxStatus {
        let locked = self.pll.is_locked();
        let mut text = if locked {
            format!("carrier {:+.0} Hz", self.pll.frequency_hz())
        } else {
            "no carrier".into()
        };
        let a = self.amss.status();
        if a.locked {
            text.push_str(&format!(", AMSS {:06X}", a.service_id));
            if !a.label.is_empty() {
                text.push_str(&format!(" \"{}\"", a.label));
            }
        }
        RxStatus {
            locked,
            level_db: self.meter.level_db,
            snr_db: self.meter.snr_db(),
            text,
            decodes: self.decodes,
        }
    }

    fn reset(&mut self) {
        *self = AmReceiver::with_bandwidth(self.bandwidth_hz);
    }

    fn params(&self) -> Vec<Param> {
        vec![float_param(
            "bandwidth_khz",
            "Bandwidth (kHz)",
            self.bandwidth_hz / 1e3,
            AM_BW.0 / 1e3,
            AM_BW.1 / 1e3,
        )]
    }

    fn set_param(&mut self, key: &str, value: &str) -> Result<()> {
        match key {
            "bandwidth_khz" => {
                let bw = 1e3 * number(key, value, AM_BW.0 / 1e3, AM_BW.1 / 1e3)?;
                if bw != self.bandwidth_hz {
                    self.change_bandwidth(bw);
                }
                Ok(())
            }
            _ => Err(Error::Unsupported(format!("no setting \"{key}\""))),
        }
    }
}
