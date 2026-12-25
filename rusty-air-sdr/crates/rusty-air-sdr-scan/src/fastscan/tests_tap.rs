// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The scan tap against a made-up band: a fake engine loop that retunes a
//! simulated radio with tones at known frequencies.

use super::*;
use rusty_air_sdr_core::{Complex32, ModeId};
use rusty_air_sdr_engine::{Command, TapEvent, Tuning};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

const RATE: f64 = 2.4e6;
const BLOCK: usize = 16384;

pub(super) struct World {
    /// Samples per block and the rate of the radio.
    pub(super) len: usize,
    pub(super) rate: f64,
    /// Every sample given to the tap, when `keep` is on.
    pub(super) keep: bool,
    pub(super) kept: Vec<Complex32>,
    tones: Vec<(f64, f32)>,
    /// FM of the tones: deviation in Hz, by 1 kHz.
    dev: f64,
    /// The FM is speech, as far as it matters here: harmonics of a 120 Hz voice, in syllables, `dev` Hz rms, with
    /// pauses of 0.4 s in each second.
    speech: bool,
    pub(super) centre: f64,
    pub(super) dc_shift: f64,
    offset: f64,
    /// The radio follows `SetCenter`.
    retunes: bool,
    /// These `SetCenter`s (counted from 0) fail, as after a USB error.
    fails: std::ops::Range<usize>,
    /// The lowest frequency the radio tunes to.
    lowest: f64,
    /// Samples after a retune that are still of the old centre.
    pub(super) lag: usize,
    old: f64,
    lag_left: usize,
    n: u64,
    seed: u64,
    told: Option<Tuning>,
    centres: Vec<f64>,
}

impl World {
    pub(super) fn new(tones: &[(f64, f32)], centre: f64, retunes: bool) -> World {
        World {
            len: BLOCK,
            rate: RATE,
            keep: false,
            kept: Vec::new(),
            tones: tones.to_vec(),
            dev: 0.0,
            speech: false,
            centre,
            dc_shift: 0.0,
            offset: 0.0,
            retunes,
            fails: 0..0,
            lowest: 0.0,
            lag: 20_000,
            old: centre,
            lag_left: 0,
            n: 0,
            seed: 7,
            told: None,
            centres: Vec::new(),
        }
    }
    pub(super) fn tuning(&self) -> Tuning {
        Tuning {
            mode: ModeId("fm"),
            center: self.centre,
            offset: self.offset,
            source_rate: self.rate,
            channel_rate: 48e3,
            dc_shift: self.dc_shift,
        }
    }
    fn noise(&mut self) -> f32 {
        let mut s = 0.0;
        for _ in 0..4 {
            self.seed = self
                .seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            s += (self.seed >> 40) as f32 / (1u64 << 24) as f32 - 0.5;
        }
        s * 0.002
    }
    fn block(&mut self) -> Vec<Complex32> {
        let mut v = Vec::with_capacity(self.len);
        for _ in 0..self.len {
            let c = if self.lag_left > 0 {
                self.lag_left -= 1;
                self.old
            } else {
                self.centre
            };
            let t = self.n as f64 / self.rate;
            self.n += 1;
            let mut x = Complex32::new(self.noise(), self.noise());
            // the phase of a deviation of 1 Hz rms: the harmonics fall with 1/k, the syllables are 4 a second
            let talk = |t: f64| {
                let w = std::f64::consts::TAU * 120.0;
                let e = 1.0 + (std::f64::consts::TAU * 4.0 * t).sin();
                (3..12).map(f64::from).map(|k| e * (w * k * t + k * k).sin() / (k * k * w)).sum::<f64>() * 2.0
            };
            for &(f, a) in &self.tones {
                let d = f - c;
                if d.abs() < self.rate / 2.0 {
                    let own = t + f / 7e6; // each its own words
                    let fm = match self.speech {
                        true if own.fract() > 0.6 => 0.0,
                        true => self.dev * std::f64::consts::TAU * talk(own),
                        false => self.dev / 1e3 * (std::f64::consts::TAU * 1e3 * t).sin(),
                    };
                    let ph = (std::f64::consts::TAU * d * t + fm) % std::f64::consts::TAU;
                    x += Complex32::from_polar(a, ph as f32);
                }
            }
            v.push(x);
        }
        if self.keep {
            self.kept.extend_from_slice(&v);
        }
        v
    }
    fn apply(&mut self, out: Vec<Command>) {
        for c in out {
            match c {
                Command::SetCenter(f) => {
                    let fails = self.fails.contains(&self.centres.len());
                    self.centres.push(f);
                    let f = f.max(self.lowest);
                    if self.retunes && !fails && f != self.centre {
                        self.old = self.centre;
                        self.centre = f;
                        self.lag_left = self.lag;
                    }
                }
                Command::SetOffset(o) => self.offset = o,
                _ => {}
            }
        }
    }
}

pub(super) fn clock() -> (crate::scanner::Clock, Arc<AtomicU64>) {
    let t = Arc::new(AtomicU64::new(1_700_000_000_000_000));
    let t2 = t.clone();
    (Arc::new(move || t2.load(Ordering::Relaxed) as f64 / 1e6), t)
}

/// Run the fake engine until the scan stops or `max_blocks` pass.
pub(super) fn run(
    tap: &mut FastScanTap,
    h: &FastScanHandle,
    w: &mut World,
    t: &AtomicU64,
    max_blocks: usize,
) {
    let us = (w.len as f64 / w.rate * 1e6) as u64;
    for i in 0..max_blocks {
        let tu = w.tuning();
        if w.told != Some(tu) {
            w.told = Some(tu);
            let mut out = Vec::new();
            tap.step(&TapEvent::Tuned(&tu), &mut out);
            w.apply(out);
        }
        let b = w.block();
        let tu = w.tuning();
        let mut out = Vec::new();
        tap.step(
            &TapEvent::Iq {
                samples: &b,
                tuning: &tu,
            },
            &mut out,
        );
        w.apply(out);
        t.fetch_add(us, Ordering::Relaxed);
        if i > 2 && !h.snapshot().running {
            return;
        }
    }
}

pub(super) fn start(bands: &str, passes: u64) -> FastScanStart {
    let mut s = FastScanStart::bands(bands, radio_profile("rtlsdr"));
    s.profile.min_dur_s = 0.0;
    s.max_passes = passes;
    s
}

const TONES: [(f64, f32); 3] = [(100.5e6, 0.05), (102.3e6, 0.1), (104.9e6, 0.03)];

#[test]
fn sweep_finds_tones_and_restores_centre() {
    let (c, t) = clock();
    let (mut tap, h) = FastScanTap::with_clock(c);
    let mut w = World::new(&TONES, 98e6, true);
    assert!(h.start(start("100-106", 2)));
    run(&mut tap, &h, &mut w, &t, 2000);
    let s = h.snapshot();
    assert!(!s.running, "{:?}", s.phase);
    assert_eq!(s.pass, 2);
    let plan = s.plan.unwrap();
    assert!(plan.hops >= 3, "{plan:?}");
    // the trace covers the whole range
    let tr = s.traces.clone().unwrap();
    assert!(tr.start_hz <= 100e6 + 1.0);
    assert!(tr.freq_of(tr.bins() - 1) >= 106e6 - tr.bin_hz);
    assert!(tr.max.iter().all(|&v| v > NO_DB), "a bin was not measured");
    assert!(tr.min.iter().zip(&tr.max).all(|(a, b)| a <= b));
    assert!(tr.coverage.iter().all(|&c| c == 1.0));
    // each tone is a confirmed channel within one bin, and nothing else is
    let rel: Vec<_> = s.channels.iter().filter(|c| c.reliable()).collect();
    for (f, _) in TONES {
        assert!(
            rel.iter().any(|c| (c.hit.freq_hz - f).abs() <= plan.bin_hz),
            "{f} not found in {:?}",
            rel.iter().map(|c| c.hit.freq_hz).collect::<Vec<_>>()
        );
    }
    assert_eq!(rel.len(), TONES.len());
    let strong = rel
        .iter()
        .find(|c| (c.hit.freq_hz - 102.3e6).abs() < 1e4)
        .unwrap();
    assert!(strong.hit.snr_db > 20.0);
    assert_eq!(strong.sweeps, 2);
    assert!(!strong.type_text().is_empty());
    // stop went back to the centre from before
    assert_eq!(w.centres.last(), Some(&98e6));
    assert_eq!(w.centre, 98e6);
    assert_eq!(s.restored_center, Some(98e6));
    let ev = h.take_events(100);
    assert!(
        ev.iter()
            .any(|e| matches!(e, FastScanEvent::PassDone { pass: 1, .. }))
    );
    assert!(ev.contains(&FastScanEvent::Stopped));
}

#[test]
fn stop_in_the_middle_restores_centre() {
    let (c, t) = clock();
    let (mut tap, h) = FastScanTap::with_clock(c);
    let mut w = World::new(&TONES, 97.1e6, true);
    w.offset = 1234.0;
    h.start(start("100-106", 0));
    run(&mut tap, &h, &mut w, &t, 12);
    assert!(h.snapshot().running);
    assert_ne!(w.centre, 97.1e6);
    h.stop();
    run(&mut tap, &h, &mut w, &t, 3);
    let s = h.snapshot();
    assert!(!s.running);
    assert_eq!(w.centre, 97.1e6);
    assert_eq!(w.offset, 1234.0);
    assert_eq!(s.restored_center, Some(97.1e6));
}

#[test]
fn a_sweep_does_not_wait_forever_on_a_different_frequency() {
    let (c, t) = clock();
    let (mut tap, h) = FastScanTap::with_clock(c);
    let mut w = World::new(&TONES, 98e6, true);
    h.start(start("100-101", 0));
    run(&mut tap, &h, &mut w, &t, 30);
    assert!(h.snapshot().running);
    w.centre = 120e6;
    run(&mut tap, &h, &mut w, &t, 150);
    let s = h.snapshot();
    assert!(!s.running && s.note.contains("retuned"), "{:?}", s.phase);
    assert_eq!(w.centre, 120e6, "leave the new tuning alone");
    assert_eq!(s.restored_center, None);
}

#[test]
fn a_sweep_ends_when_its_input_ends_or_changes_rate() {
    let new_rate = World::new(&[], 120e6, false).tuning();
    for ev in [TapEvent::EndOfInput, TapEvent::Stopped, TapEvent::Tuned(&new_rate)] {
        let (c, t) = clock();
        let (mut tap, h) = FastScanTap::with_clock(c);
        let mut w = World::new(&TONES, 98e6, true);
        w.rate = 1e6;
        h.start(start("100-101", 0));
        run(&mut tap, &h, &mut w, &t, 30);
        assert!(h.snapshot().running);
        let mut out = Vec::new();
        tap.step(&ev, &mut out);
        let s = h.snapshot();
        assert!(!s.running && !s.note.is_empty(), "{:?}", s.phase);
        assert_eq!(s.stats.active_hits, 0);
        assert!(out.is_empty());
        assert!(h.take_events(100).contains(&FastScanEvent::Stopped));
    }
}

#[test]
fn lock_prio_and_remove() {
    let (c, t) = clock();
    let (mut tap, h) = FastScanTap::with_clock(c);
    let mut w = World::new(&TONES, 98e6, true);
    h.start(start("100-106", 0));
    run(&mut tap, &h, &mut w, &t, 400);
    let s = h.snapshot();
    let id = |f: f64| {
        s.channels
            .iter()
            .find(|c| (c.hit.freq_hz - f).abs() < 2e4)
            .map(|c| c.hit.id)
            .unwrap()
    };
    h.send(FastScanCmd::Lock(id(102.3e6)));
    h.send(FastScanCmd::Prio(id(100.5e6)));
    run(&mut tap, &h, &mut w, &t, 200);
    let s = h.snapshot();
    assert_eq!(s.locked.len(), 1);
    assert!(
        !s.channels
            .iter()
            .any(|c| (c.hit.freq_hz - 102.3e6).abs() < 2e4)
    );
    assert!(s.channels.iter().any(|c| c.hit.priority));
    h.send(FastScanCmd::Unlock(s.locked[0]));
    h.stop();
    run(&mut tap, &h, &mut w, &t, 2);
    assert!(h.snapshot().locked.is_empty());
}

#[test]
fn source_that_does_not_retune() {
    let (c, t) = clock();
    let (mut tap, h) = FastScanTap::with_clock(c);
    let mut w = World::new(&TONES, 102.0e6, false);
    let mut s = start("100-106", 2);
    s.radio = radio_for_source(&rusty_air_sdr_core::SourceKind::TestSignal(ModeId("fm")));
    h.start(s);
    run(&mut tap, &h, &mut w, &t, 2000);
    let s = h.snapshot();
    assert!(!s.running);
    assert!(s.fixed_source);
    assert!(
        s.channels
            .iter()
            .any(|c| (c.hit.freq_hz - 102.3e6).abs() < 2e4)
    );
    assert!(
        !s.channels
            .iter()
            .any(|c| (c.hit.freq_hz - 104.9e6).abs() < 2e4)
    );
    let tr = s.traces.unwrap();
    let seen = tr.coverage.iter().filter(|&&c| c > 0.0).count();
    assert!(seen > 0 && seen < tr.bins());
    assert_eq!(w.centre, 102.0e6);
}

/// One tune of a radio fails (a USB error): on the air the sweep then stood on one piece of the range for good.
#[test]
fn a_failed_tune_costs_one_step() {
    for fails in [0..1, 4..5, 4..7] {
        let (c, t) = clock();
        let (mut tap, h) = FastScanTap::with_clock(c);
        let mut w = World::new(&TONES, 98.0e6, true);
        w.fails = fails.clone();
        h.start(start("100-106", 6));
        run(&mut tap, &h, &mut w, &t, 4000);
        let s = h.snapshot();
        assert!(!s.running && !s.fixed_source, "{fails:?}: {}", s.note);
        assert!(s.note.is_empty(), "{fails:?}: {}", s.note);
        for (f, _) in TONES {
            assert!(s.channels.iter().any(|c| (c.hit.freq_hz - f).abs() < 2e4), "{fails:?}: {f}");
        }
        assert_eq!(w.centre, 98.0e6, "tuned back");
    }
}

/// The first steps lie under the lowest frequency of the radio: it stands at its limit for them and follows the others.
#[test]
fn a_radio_at_its_limit_is_not_a_fixed_source() {
    let (c, t) = clock();
    let (mut tap, h) = FastScanTap::with_clock(c);
    let mut w = World::new(&[(110.3e6, 0.05)], 120.0e6, true);
    w.lowest = 103.9e6;
    h.start(start("100-112", 4));
    run(&mut tap, &h, &mut w, &t, 4000);
    let s = h.snapshot();
    assert!(!s.fixed_source, "{}", s.note);
    assert!(s.channels.iter().any(|c| (c.hit.freq_hz - 110.3e6).abs() < 2e4));
}

/// A recording 240 kHz wide with three steady NFM carriers: at 12.5 kHz a bin it was 16 bins, all of them signal or
/// skirt, and the list was empty. Then the floor climbed up to the carriers, and noise pulled the rows away.
#[test]
fn a_narrow_recording_lists_its_steady_carriers() {
    for dev in [0.0, 2.5e3] {
        for at in [[446.02e6, 446.1e6, 446.18e6], [446.05625e6, 446.10625e6, 446.15625e6]] {
            let (c, t) = clock();
            let (mut tap, h) = FastScanTap::with_clock(c);
            let mut w = World::new(&at.map(|f| (f, 0.1)), 446.10625e6, false);
            (w.rate, w.len, w.dev) = (240e3, 2048, dev);
            let mut s = start("446.0-446.2", 0);
            s.radio = radio_for_source(&rusty_air_sdr_core::SourceKind::TestSignal(ModeId("nfm")));
            s.profile.min_dur_s = 0.1;
            h.start(s);
            run(&mut tap, &h, &mut w, &t, 940);
            let s = h.snapshot();
            let mut got: Vec<_> = s.channels.iter().map(|c| c.hit.freq_hz).collect();
            got.sort_by(f64::total_cmp);
            let near = |f: &f64, g: &f64| (f - g).abs() < 1e3;
            assert!(got.len() == 3 && at.iter().zip(&got).all(|(f, g)| near(f, g)), "{dev} {at:?}: {got:?}");
            assert!(s.channels.iter().all(|c| c.hit.active && c.presence > 0.9), "{:?}", s.channels);
        }
    }
}

/// Two bands with a gap, and a carrier in the gap close to one in the band: the row of the band ends with its signal.
#[test]
fn a_carrier_between_two_bands_keeps_no_row() {
    let (c, t) = clock();
    let (mut tap, h) = FastScanTap::with_clock(c);
    let mut w = World::new(&[(446.046e6, 0.005), (446.0565e6, 0.005)], 446.075e6, false);
    (w.rate, w.len) = (240e3, 2048);
    let mut s = start("446-446.05, 446.1-446.15", 0);
    s.radio = radio_for_source(&rusty_air_sdr_core::SourceKind::TestSignal(ModeId("nfm")));
    h.start(s);
    let rows = |h: &FastScanHandle| h.snapshot().channels.iter().filter(|c| c.hit.active).count();
    run(&mut tap, &h, &mut w, &t, 500);
    assert_eq!(rows(&h), 1);
    w.tones.remove(0);
    run(&mut tap, &h, &mut w, &t, 1000);
    assert_eq!(rows(&h), 0);
}

#[test]
fn identify_collects_a_full_capture_at_radio_speed() {
    let (c, t) = clock();
    let (mut tap, h) = FastScanTap::with_clock(c);
    let mut w = World::new(&TONES[..1], 98e6, true);
    let mut s = start("100-101", 2);
    s.auto_params = true;
    s.speed = ScanSpeed::Fast;
    s.park.identify = true;
    assert!(h.start(s));
    run(&mut tap, &h, &mut w, &t, 360);
    assert!(h.take_events(4096).into_iter().any(|ev| matches!(ev,
        FastScanEvent::Capture(c) if matches!(*c, Capture::Identify { ref samples, .. } if samples.len() >= 4_000_000)
    )));
}

/// Steady FM voices in a wide capture: their level does not move, and in a pause they are as narrow as a spur. The list
/// hid them. A bare carrier is still taken for a spur.
#[test]
fn a_steady_voice_is_no_spur() {
    for (dev, rows) in [(1500.0, 3), (0.0, 0)] {
        let (c, t) = clock();
        let (mut tap, h) = FastScanTap::with_clock(c);
        let mut w = World::new(&[(446.2031e6, 0.01), (446.50625e6, 0.003), (446.7e6, 0.03)], 445e6, true);
        (w.dev, w.speech) = (dev, true);
        h.start(start("446-447", 0));
        // the rule needs some looks before it calls a signal a spur
        run(&mut tap, &h, &mut w, &t, 300);
        for _ in 0..8 {
            run(&mut tap, &h, &mut w, &t, 40);
            let s = h.snapshot();
            let shown: Vec<_> = s.channels.iter().filter(|c| c.reliable()).map(|c| (c.hit.freq_hz, c.hit.bw_hz)).collect();
            assert_eq!(shown.len(), rows, "{dev} Hz: {shown:?} of {}", s.channels.len());
        }
    }
}
