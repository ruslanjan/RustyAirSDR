// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The scan stays on a step for a moment (C++ `FastScanner::run`, the
//! `identifyNew` and recorder parts):
//!
//! * "name new signals": a new hit that has no name yet keeps the scan on
//!   its step until as many samples are there as the identifier
//!   panel takes (2 s, less at high rates); they go out as a
//!   [`Capture`] for the signal identifier (the app runs it on its own
//!   thread) and the scan goes on. At most 5 s per signal.
//! * "record hits": a new hit keeps the scan on its step while the hit
//!   lasts (at most `max_park_s`); the channel of the hit is mixed to
//!   0 Hz, filtered and decimated to about `record_khz`, and goes out in
//!   [`Capture::RecordChunk`] pieces. The app writes them to an IQ file.
//!
//! The parts here are pure: the tap calls [`Park::after_step`] after each
//! step with the hit events of the step and its samples. While the scan
//! stays, the tap gives it every sample of the source, so the samples of a
//! capture are consecutive ones; a retune that the scan did not ask for
//! ends it ([`Park::interrupt`]).
//!
//! No signal is left unnamed in silence: a new hit that comes while another
//! is being named waits for the next time its step is measured, a capture
//! that times out or is interrupted is told with
//! [`Capture::NotIdentified`], and [`Park::again`] names a hit once more.

use super::hits::{Hit, HitEvent};
use rusty_air_sdr_core::Complex32;

/// What the user asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParkConfig {
    pub identify: bool,
    pub record: bool,
    /// Width of a recorded channel, kHz.
    pub record_khz: f64,
    /// Longest stay on one step for recordings, s.
    pub max_park_s: f64,
}

impl Default for ParkConfig {
    fn default() -> Self {
        ParkConfig { identify: false, record: false, record_khz: 25.0, max_park_s: 30.0 }
    }
}

/// Samples for the signal identifier, or a piece of a recording.
#[derive(Debug, Clone, PartialEq)]
pub enum Capture {
    Identify {
        /// The scan ([`Park::session`]) and the hit id: the key of the name.
        session: u64,
        hit: u64,
        freq_hz: f64,
        bw_hz: f64,
        /// The centre and rate of `samples`.
        centre_hz: f64,
        rate_hz: f64,
        /// The radio was tuned this far below the centre of these samples.
        dc_shift: f64,
        samples: Vec<Complex32>,
    },
    /// A hit that is not named this time, and why.
    NotIdentified {
        session: u64,
        hit: u64,
        freq_hz: f64,
        why: String,
    },
    RecordStart {
        hit: u64,
        freq_hz: f64,
        /// The rate of the chunks.
        rate_hz: f64,
    },
    RecordChunk {
        hit: u64,
        iq: Vec<Complex32>,
    },
    RecordEnd {
        hit: u64,
    },
}

/// Most identify captures kept as "asked" (their frequencies).
const MAX_ASKED: usize = 2000;
/// Most hits that wait to be named.
const MAX_PENDING: usize = 256;
/// A step is left after this long, identification or not.
const ID_TIMEOUT_S: f64 = 5.0;

/// Seconds of samples for one identification: as long as the identifier
/// panel takes (`rusty_air_sdr_wide::sigid::capture_seconds`: 2 s, at most
/// 4 M samples, at least 0.6 s). With 0.6 s the scan misread symbol rates
/// that the panel read right, and the decoders that prove a name had too
/// few frames.
fn id_seconds(rate_hz: f64) -> f64 {
    if rate_hz * 2.0 <= 4e6 { 2.0 } else { (4e6 / rate_hz).max(0.6) }
}

/// One channel being recorded: a mixer and a box-car decimator.
#[derive(Debug, Clone)]
struct Rec {
    hit: u64,
    phase: f64,
    step: f64,
    dec: usize,
    acc: Complex32,
    n: usize,
}

impl Rec {
    fn feed(&mut self, x: &[Complex32]) -> Vec<Complex32> {
        let mut out = Vec::with_capacity(x.len() / self.dec + 1);
        for s in x {
            let (sin, cos) = self.phase.sin_cos();
            self.acc += *s * Complex32::new(cos as f32, sin as f32);
            self.phase = (self.phase + self.step) % std::f64::consts::TAU;
            self.n += 1;
            if self.n == self.dec {
                out.push(self.acc / self.dec as f32);
                self.acc = Complex32::default();
                self.n = 0;
            }
        }
        out
    }
}

/// The identification that runs: the hit, since when, the samples.
#[derive(Debug)]
struct IdNow {
    hit: u64,
    freq_hz: f64,
    bw_hz: f64,
    since: f64,
    buf: Vec<Complex32>,
}

/// See the module text.
#[derive(Debug, Default)]
pub struct Park {
    pub cfg: ParkConfig,
    /// The shift of this dwell, reset with the capture on any change.
    pub(super) dc_shift: f64,
    /// Frequencies already sent to the identifier.
    asked: Vec<f64>,
    /// Identification now.
    id: Option<IdNow>,
    /// Hits to name when their step is measured next (by id).
    pending: Vec<u64>,
    /// Which scan of the tap this is (a new start counts up).
    pub session: u64,
    recs: Vec<Rec>,
    rec_since: f64,
}

impl Park {
    pub fn new(cfg: ParkConfig) -> Park {
        Park { cfg, ..Park::default() }
    }

    /// True while the scan stays on its step.
    pub fn parked(&self) -> bool {
        self.id.is_some() || !self.recs.is_empty()
    }

    /// After a step: start or go on with an identification or recordings.
    /// `seen`: the hits of [`Park::pending`] that are on the air in this step.
    /// Returns the captures to send and true when the scan stays.
    pub fn after_step(&mut self, ev: &[HitEvent], seen: &[Hit], x: &[Complex32], centre_hz: f64, rate_hz: f64, now: f64) -> (Vec<Capture>, bool) {
        let mut out = Vec::new();
        if rate_hz <= 0.0 {
            return (out, false);
        }
        if self.cfg.identify {
            self.pick(ev, seen, now);
        }
        if let Some(id) = self.id.as_mut() {
            id.buf.extend_from_slice(x);
            let want = (id_seconds(rate_hz) * rate_hz) as usize;
            // Still process recording events while collecting. The first
            // block contains the only Start event for a continuous hit.
            if id.buf.len() >= want || now - id.since > ID_TIMEOUT_S {
                let mut id = self.id.take().expect("set");
                id.buf.truncate(want);
                self.mark_asked(id.freq_hz);
                let (session, hit, freq_hz) = (self.session, id.hit, id.freq_hz);
                if id.buf.len() >= want / 2 {
                    out.push(Capture::Identify {
                        session, hit, freq_hz, bw_hz: id.bw_hz, centre_hz, rate_hz,
                        dc_shift: self.dc_shift, samples: id.buf,
                    });
                } else {
                    let why = format!("only {:.2} s of samples in {ID_TIMEOUT_S} s", id.buf.len() as f64 / rate_hz);
                    out.push(Capture::NotIdentified { session, hit, freq_hz, why });
                }
            }
        }
        if self.cfg.record {
            for e in ev {
                match e {
                    HitEvent::Start(h) if !self.recs.iter().any(|r| r.hit == h.id) => {
                        let dec = ((rate_hz / (self.cfg.record_khz.max(1.0) * 1e3 * 1.25)).floor() as usize).max(1);
                        if self.recs.is_empty() {
                            self.rec_since = now;
                        }
                        self.recs.push(Rec {
                            hit: h.id,
                            phase: 0.0,
                            step: -std::f64::consts::TAU * (h.freq_hz - centre_hz) / rate_hz,
                            dec,
                            acc: Complex32::default(),
                            n: 0,
                        });
                        out.push(Capture::RecordStart { hit: h.id, freq_hz: h.freq_hz, rate_hz: rate_hz / dec as f64 });
                    }
                    HitEvent::End(h) => {
                        if let Some(i) = self.recs.iter().position(|r| r.hit == h.id) {
                            self.recs.remove(i);
                            out.push(Capture::RecordEnd { hit: h.id });
                        }
                    }
                    _ => {}
                }
            }
            for r in &mut self.recs {
                let iq = r.feed(x);
                if !iq.is_empty() {
                    out.push(Capture::RecordChunk { hit: r.hit, iq });
                }
            }
            if !self.recs.is_empty() && now - self.rec_since > self.cfg.max_park_s {
                out.extend(self.recs.drain(..).map(|r| Capture::RecordEnd { hit: r.hit }));
            }
        }
        let stay = self.parked();
        (out, stay)
    }

    /// Start an identification with a new hit of this step, or with a
    /// waiting one that was measured again in it. The other new hits wait.
    fn pick(&mut self, ev: &[HitEvent], seen: &[Hit], now: f64) {
        let new = ev.iter().filter_map(|e| if let HitEvent::Start(h) = e { Some(h) } else { None });
        for h in new.chain(seen) {
            if self.id.as_ref().is_some_and(|i| i.hit == h.id) {
                continue;
            }
            let asked = self.asked.iter().any(|f| (f - h.freq_hz).abs() < 5000f64.max(0.5 * h.bw_hz));
            let waits = self.pending.contains(&h.id);
            if (asked && !waits) || self.id.is_some() || !self.recs.is_empty() {
                if !asked && !waits {
                    if self.pending.len() >= MAX_PENDING {
                        self.pending.remove(0);
                    }
                    self.pending.push(h.id);
                }
                continue;
            }
            self.pending.retain(|&p| p != h.id);
            self.id = Some(IdNow { hit: h.id, freq_hz: h.freq_hz, bw_hz: h.bw_hz, since: now, buf: Vec::new() });
        }
    }

    fn mark_asked(&mut self, f: f64) {
        if self.asked.len() >= MAX_ASKED {
            self.asked.remove(0);
        }
        self.asked.push(f);
    }

    /// The hits that wait to be named (ids), to look for in each step.
    pub fn pending(&self) -> &[u64] {
        &self.pending
    }

    /// Name the hit `hit` at `freq_hz` once more, the next time its step is
    /// measured while it is on the air.
    pub fn again(&mut self, hit: u64, freq_hz: f64) {
        self.asked.retain(|f| (f - freq_hz).abs() >= 5000.0);
        if !self.pending.contains(&hit) {
            self.pending.push(hit);
        }
    }

    /// The hit `hit` is gone for good (removed, locked): do not wait for it.
    pub fn forget(&mut self, hit: u64) {
        self.pending.retain(|&p| p != hit);
    }

    /// The source moved away while the scan stayed: the samples are no
    /// longer consecutive. The identification waits for the next look and
    /// the recordings end.
    pub fn interrupt(&mut self) -> Vec<Capture> {
        let mut out = Vec::new();
        if let Some(id) = self.id.take() {
            out.push(Capture::NotIdentified { session: self.session, hit: id.hit, freq_hz: id.freq_hz, why: "the radio was retuned: tried again at the next look".into() });
            if !self.pending.contains(&id.hit) {
                self.pending.push(id.hit);
            }
        }
        out.extend(self.recs.drain(..).map(|r| Capture::RecordEnd { hit: r.hit }));
        out
    }

    /// The scan stopped: end the recordings; a hit being named is told.
    pub fn stop(&mut self) -> Vec<Capture> {
        let mut out = Vec::new();
        if let Some(id) = self.id.take() {
            out.push(Capture::NotIdentified { session: self.session, hit: id.hit, freq_hz: id.freq_hz, why: "the scan stopped".into() });
        }
        self.pending.clear();
        out.extend(self.recs.drain(..).map(|r| Capture::RecordEnd { hit: r.hit }));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(id: u64, f: f64) -> Hit {
        Hit { id, freq_hz: f, bw_hz: 12_500.0, ..Hit::default() }
    }

    #[test]
    fn a_new_hit_keeps_the_step_until_the_capture_is_there() {
        let mut p = Park::new(ParkConfig { identify: true, ..ParkConfig::default() });
        let rate = 100_000.0;
        let x = vec![Complex32::new(0.1, 0.0); 20_000];
        let (c, stay) = p.after_step(&[HitEvent::Start(hit(1, 446e6))], &[], &x, 446.01e6, rate, 0.0);
        assert!(stay && c.is_empty());
        // 2 s at 100 kS/s, as long as the identifier panel's capture
        for i in 1..9 {
            let (c, stay) = p.after_step(&[], &[], &x, 446.01e6, rate, i as f64 * 0.2);
            assert!(stay && c.is_empty());
        }
        let (c, stay) = p.after_step(&[], &[], &x, 446.01e6, rate, 1.8);
        assert!(!stay);
        match &c[0] {
            Capture::Identify { freq_hz, samples, rate_hz, hit, .. } => {
                assert_eq!(*freq_hz, 446e6);
                assert_eq!(*hit, 1);
                assert_eq!(samples.len(), 200_000);
                assert_eq!(*rate_hz, rate);
            }
            x => panic!("{x:?}"),
        }
        // the same signal again: no new identification
        let (c, stay) = p.after_step(&[HitEvent::Start(hit(2, 446.001e6))], &[], &x, 446.01e6, rate, 2.0);
        assert!(!stay && c.is_empty());
    }

    #[test]
    fn recording_and_identifying_start_on_the_same_block() {
        let mut p = Park::new(ParkConfig { identify: true, record: true, ..ParkConfig::default() });
        let rate = 100_000.0;
        let x = vec![Complex32::new(0.1, 0.0); 20_000];
        let (c, stay) = p.after_step(&[HitEvent::Start(hit(7, 100e6))], &[], &x, 100e6, rate, 0.0);
        assert!(stay);
        assert!(matches!(&c[..], [Capture::RecordStart { hit: 7, .. }, Capture::RecordChunk { hit: 7, .. }]));
        let mut named = false;
        for i in 1..10 {
            let (c, _) = p.after_step(&[], &[], &x, 100e6, rate, i as f64 * 0.2);
            named |= c.iter().any(|c| matches!(c, Capture::Identify { hit: 7, .. }));
            assert!(c.iter().any(|c| matches!(c, Capture::RecordChunk { hit: 7, .. })));
        }
        assert!(named);
        assert_eq!(p.stop(), vec![Capture::RecordEnd { hit: 7 }]);
    }

    #[test]
    fn a_hit_is_recorded_at_its_own_frequency_until_it_ends() {
        let mut p = Park::new(ParkConfig { record: true, record_khz: 8.0, ..ParkConfig::default() });
        let rate = 100_000.0;
        // a tone 20 kHz above the centre: after the mixer it is at 0 Hz
        let x: Vec<Complex32> = (0..10_000)
            .map(|i| {
                let ph = std::f64::consts::TAU * 20_000.0 * i as f64 / rate;
                Complex32::new(ph.cos() as f32, ph.sin() as f32)
            })
            .collect();
        let (c, stay) = p.after_step(&[HitEvent::Start(hit(7, 100.02e6))], &[], &x, 100e6, rate, 0.0);
        assert!(stay);
        assert_eq!(c[0], Capture::RecordStart { hit: 7, freq_hz: 100.02e6, rate_hz: 10_000.0 });
        let Capture::RecordChunk { iq, .. } = &c[1] else { panic!() };
        assert_eq!(iq.len(), 1000);
        assert!(iq[10..].iter().all(|s| (s.norm() - 1.0).abs() < 0.01), "the tone is at 0 Hz");
        let (c, stay) = p.after_step(&[HitEvent::End(hit(7, 100.02e6))], &[], &x, 100e6, rate, 0.5);
        assert!(!stay);
        assert_eq!(c, vec![Capture::RecordEnd { hit: 7 }]);
        // the longest stay ends the recordings
        let mut p = Park::new(ParkConfig { record: true, max_park_s: 1.0, ..ParkConfig::default() });
        p.after_step(&[HitEvent::Start(hit(1, 100e6))], &[], &x, 100e6, rate, 0.0);
        let (c, stay) = p.after_step(&[], &[], &x, 100e6, rate, 2.0);
        assert!(!stay && c.contains(&Capture::RecordEnd { hit: 1 }));
        assert!(p.stop().is_empty());
    }
}
