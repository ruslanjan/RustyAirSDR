// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The workers of "name new signals" and "record hits" of the Sweep tab.
//! The scan tap sends `Capture`s; here:
//!
//! * an identifier thread names each new signal with
//!   `rusty_air_sdr_wide::sigid::identify_at`, the same path as the
//!   identifier panel's "Tuned channel"; the names come back as labels of
//!   the scan and hit they belong to (a new scan does not show the names of
//!   the last one). At most [`MAX_WAITING`] captures wait (each is up to
//!   32 MB); one more is dropped, and the list says so and offers
//!   "Name again";
//! * an IQ recorder per hit writes the channel of the hit as a 2-channel
//!   16-bit WAV (I left, Q right) into the scan recordings folder.

use crate::panels::scan::channels_rec::scan_recordings_dir;
use crossbeam_channel::{Receiver, Sender, bounded};
use rusty_air_sdr_core::{Complex32, ModeId};
use rusty_air_sdr_scan::fastscan::Capture;
use rusty_air_sdr_scan::hitlog::hit_file_name;
use rusty_air_sdr_wide::sigid::{RadioInfo, Verdict, identify_at};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;

/// The name of a signal found by the identifier.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::panels::scan) struct Label {
    pub freq_hz: f64,
    /// The best candidate ("" when not known).
    pub name: String,
    pub headline: String,
    /// The mode that decodes the best candidate, if the app has one.
    pub mode: Option<ModeId>,
    /// Its decoder read frames from the capture.
    pub confirmed: bool,
    /// The identifier is sure of it (verdict Likely).
    pub likely: bool,
    /// 0 ..= 1.
    pub confidence: f64,
}

/// Where the naming of a hit is.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::panels::scan) enum Naming {
    /// The capture waits for the identifier (or it works on it).
    Waiting,
    Done(Label),
    /// "Name again": the scan names it the next time it is on the air.
    Again,
    /// Not named this time, and why (queue full, time-out, retune...).
    Missed(String),
}

/// Most captures that wait for the identifier.
pub(in crate::panels::scan) const MAX_WAITING: usize = 3;

/// (scan, hit): the key of a name.
type Key = (u64, u64);
type Job = (Key, f64, f64, f64, f64, Vec<Complex32>, RadioInfo);

#[derive(Default)]
pub(in crate::panels::scan) struct Extras {
    id_tx: Option<Sender<Job>>,
    id_rx: Option<Receiver<(Key, Label)>>,
    /// Captures that wait for the identifier thread.
    backlog: VecDeque<Job>,
    /// Jobs given to the identifier thread and not back yet.
    busy: usize,
    /// The scan whose names are shown.
    pub session: u64,
    names: HashMap<u64, Naming>,
    recs: HashMap<u64, (PathBuf, rusty_air_sdr_audio::wav::WavWriter)>,
    pub saved: Vec<PathBuf>,
    pub note: String,
    /// Captures dropped because the queue was full (this scan).
    pub dropped: u64,
    /// The radio model of the scan. Each capture supplies its tuning.
    pub radio: RadioInfo,
}

/// Name the signal at `freq_hz` in `x` (centre `centre_hz`, rate `rate_hz`).
pub(in crate::panels::scan) fn name_signal(freq_hz: f64, bw_hz: f64, centre_hz: f64, rate_hz: f64, x: &[Complex32], radio: &RadioInfo) -> Label {
    // the signal's own edges and its decoders, as the receiver's identifier
    let (_, r) = identify_at(x, rate_hz, centre_hz, freq_hz - centre_hz, bw_hz, radio);
    let best = r.cands.first().filter(|_| r.verdict != Verdict::Unknown);
    Label {
        freq_hz,
        // an unsure name says so
        name: best.map(|c| if r.verdict == Verdict::Ambiguous { format!("{}?", c.name) } else { c.name.clone() }).unwrap_or_default(),
        headline: r.headline.clone(),
        mode: best.and_then(|c| c.mode),
        confirmed: best.is_some_and(|c| c.decodes.is_some_and(|n| n > 0)),
        likely: r.verdict == Verdict::Likely,
        confidence: best.map_or(0.0, |c| c.confidence),
    }
}

impl Extras {
    /// Forget the names (a new sweep, or the channels cleared: the hit ids
    /// start again). Names still on their way are dropped with the thread.
    pub fn reset_identification(&mut self) {
        self.names.clear();
        self.backlog.clear();
        self.busy = 0;
        self.id_tx = None;
        self.id_rx = None;
        self.dropped = 0;
    }


    fn identifier(&mut self) -> Option<&Sender<Job>> {
        if self.id_tx.is_none() {
            let (tx, rx) = bounded::<Job>(1);
            let (ltx, lrx) = bounded::<(Key, Label)>(64);
            let started = std::thread::Builder::new().name("scan-name-signals".into()).spawn(move || {
                while let Ok((k, f, bw, c, r, x, radio)) = rx.recv() {
                    if ltx.send((k, name_signal(f, bw, c, r, &x, &radio))).is_err() {
                        return;
                    }
                }
            });
            match started {
                Ok(_) => {
                    self.id_tx = Some(tx);
                    self.id_rx = Some(lrx);
                }
                Err(e) => self.note = format!("The signal identifier did not start: {e}"),
            }
        }
        self.id_tx.as_ref()
    }

    /// Where the naming of hit `hit` of the scan shown is.
    pub fn naming(&self, hit: u64) -> Option<&Naming> {
        self.names.get(&hit)
    }

    /// The name of hit `hit`, when known.
    pub fn label(&self, hit: u64) -> Option<&Label> {
        match self.names.get(&hit) {
            Some(Naming::Done(l)) => Some(l),
            _ => None,
        }
    }

    /// The user asked to name hit `hit` again.
    pub fn again(&mut self, hit: u64) {
        self.names.insert(hit, Naming::Again);
    }

    /// Captures that wait or are being named.
    pub fn waiting(&self) -> usize {
        self.backlog.len() + self.busy
    }

    /// A capture or a word of the scan `session`: a newer scan forgets the
    /// names of the last one. False for a word of an older scan.
    fn of_session(&mut self, session: u64) -> bool {
        if session > self.session {
            self.session = session;
            self.names.clear();
            self.backlog.clear();
            self.dropped = 0;
        }
        session == self.session
    }

    /// Give the identifier thread the next capture when it is free.
    fn pump(&mut self) {
        while let Some(job) = self.backlog.pop_front() {
            let Some(tx) = self.identifier() else {
                let ((_, hit), ..) = job;
                self.names.insert(hit, Naming::Missed("the signal identifier did not start".into()));
                continue;
            };
            match tx.try_send(job) {
                Ok(()) => self.busy += 1,
                Err(e) => {
                    self.backlog.push_front(e.into_inner());
                    return;
                }
            }
        }
    }

    /// Take the names that came back, and give the thread the next capture.
    pub fn poll(&mut self) {
        let back: Vec<_> = self.id_rx.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
        for ((session, hit), l) in back {
            self.busy = self.busy.saturating_sub(1);
            if session == self.session {
                self.names.insert(hit, Naming::Done(l));
            }
        }
        self.pump();
    }

    pub fn take(&mut self, c: Capture) {
        match c {
            Capture::Identify { session, hit, freq_hz, bw_hz, centre_hz, rate_hz, dc_shift, samples } => {
                if !self.of_session(session) {
                    return;
                }
                if self.backlog.len() >= MAX_WAITING {
                    self.dropped += 1;
                    self.names.insert(hit, Naming::Missed(format!("dropped: {MAX_WAITING} signals were waiting for the identifier")));
                } else {
                    self.names.insert(hit, Naming::Waiting);
                    let radio = self.radio.tuned_at(-dc_shift);
                    self.backlog.push_back(((session, hit), freq_hz, bw_hz, centre_hz, rate_hz, samples, radio));
                }
                self.pump();
            }
            Capture::NotIdentified { session, hit, why, .. } => {
                if self.of_session(session) && !matches!(self.names.get(&hit), Some(Naming::Done(_))) {
                    self.names.insert(hit, Naming::Missed(why));
                }
            }
            Capture::RecordStart { hit, freq_hz, rate_hz } => {
                let at_ms = (rusty_air_sdr_scan::util::wall_now() * 1000.0) as i64;
                let path = scan_recordings_dir().join(hit_file_name(at_ms, freq_hz, "iq"));
                match rusty_air_sdr_audio::wav::WavWriter::create(&path, rate_hz.round().max(1.0) as u32, 2) {
                    Ok(w) => {
                        self.recs.insert(hit, (path, w));
                    }
                    Err(e) => self.note = format!("Cannot record {}: {e}", path.display()),
                }
            }
            Capture::RecordChunk { hit, iq } => {
                if let Some((_, w)) = self.recs.get_mut(&hit) {
                    let flat: Vec<f32> = iq.iter().flat_map(|s| [s.re, s.im]).collect();
                    if let Err(e) = w.write_f32(&flat) {
                        self.note = e.to_string();
                    }
                }
            }
            Capture::RecordEnd { hit } => self.finish(hit),
        }
    }

    fn finish(&mut self, hit: u64) {
        if let Some((p, w)) = self.recs.remove(&hit) {
            match w.finish() {
                Ok(_) => {
                    self.saved.push(p.clone());
                    crate::panels::late::check_later(p);
                }
                Err(e) => self.note = e.to_string(),
            }
        }
    }

    /// Close every recording (a chunk that still comes is left out).
    pub fn finish_all(&mut self) {
        for hit in self.recs.keys().copied().collect::<Vec<_>>() {
            self.finish(hit);
        }
    }

    /// Recordings open now.
    pub fn recording(&self) -> usize {
        self.recs.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identification_overrides_the_hint_for_this_sweep_only() {
        let mut e = Extras::default();
        let mode_at = |e: &Extras, hit: u64, hz: f64| super::super::hitmode::decide(hz, "NFM", e.label(hit), &[]).id;
        let dmr = Label {
            freq_hz: 450e6,
            name: "DMR".into(),
            headline: String::new(),
            mode: Some(ModeId("dmr")),
            confirmed: false,
            likely: true,
            confidence: 0.8,
        };
        e.names.insert(4, Naming::Done(dmr));
        assert_eq!(mode_at(&e, 4, 450e6), "dmr");
        assert_eq!(mode_at(&e, 5, 450.001e6), "nfm", "another hit, even 1 kHz away");
        e.reset_identification();
        assert_eq!(mode_at(&e, 4, 450e6), "nfm");
    }

    #[test]
    fn the_identifier_uses_the_tuning_of_the_hit() {
        let (tx, rx) = bounded::<Job>(1);
        let mut e = Extras { id_tx: Some(tx), ..Extras::default() };
        e.take(Capture::Identify {
            session: 1, hit: 2, freq_hz: 99.99e6, bw_hz: 12.5e3,
            centre_hz: 100e6, rate_hz: 250e3, dc_shift: 40e3, samples: Vec::new(),
        });
        let (.., radio) = rx.try_recv().unwrap();
        assert_eq!(radio.dc_hz, Some(-40e3));
    }

    #[test]
    fn a_carrier_is_named_and_a_hit_is_written_as_iq() {
        // a plain carrier 10 kHz above the centre
        let rate = 250_000.0;
        let x: Vec<Complex32> = (0..150_000)
            .map(|i| {
                let ph = std::f64::consts::TAU * 10_000.0 * i as f64 / rate;
                Complex32::new(0.5 * ph.cos() as f32, 0.5 * ph.sin() as f32)
            })
            .collect();
        let l = name_signal(100.01e6, 5_000.0, 100e6, rate, &x, &RadioInfo::default());
        assert_eq!(l.freq_hz, 100.01e6);
        assert!(!l.headline.is_empty());

        let mut e = Extras::default();
        e.take(Capture::RecordStart { hit: 3, freq_hz: 433.92e6, rate_hz: 20_000.0 });
        assert_eq!(e.recording(), 1);
        e.take(Capture::RecordChunk { hit: 3, iq: vec![Complex32::new(0.5, -0.5); 100] });
        e.take(Capture::RecordEnd { hit: 3 });
        assert_eq!(e.recording(), 0);
        let p = e.saved.pop().unwrap();
        let bytes = std::fs::read(&p).unwrap();
        assert_eq!(bytes.len(), 44 + 100 * 4);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn names_are_kept_per_scan_and_hit_and_a_full_queue_is_told() {
        let rate = 250_000.0;
        let x: Vec<Complex32> = (0..60_000).map(|i| Complex32::new((i as f32 * 0.3).cos(), (i as f32 * 0.3).sin())).collect();
        let cap = |session, hit: u64| Capture::Identify { session, hit, freq_hz: 100e6 + hit as f64 * 1e3, bw_hz: 5e3, centre_hz: 100e6, rate_hz: rate, dc_shift: 0.0, samples: x.clone() };
        let mut e = Extras::default();
        for hit in 1..=10 {
            e.take(cap(1, hit));
        }
        // at most one with the thread, one handed over and MAX_WAITING waiting
        assert!(e.dropped >= 10 - 2 - MAX_WAITING as u64, "{}", e.dropped);
        let t0 = std::time::Instant::now();
        while e.waiting() > 0 && t0.elapsed().as_secs() < 60 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            e.poll();
        }
        let (mut done, mut missed) = (0, 0);
        for hit in 1..=10 {
            match e.naming(hit) {
                Some(Naming::Done(l)) => {
                    assert_eq!(l.freq_hz, 100e6 + hit as f64 * 1e3, "the name of its own hit");
                    done += 1;
                }
                Some(Naming::Missed(why)) => {
                    assert!(why.contains("dropped"));
                    missed += 1;
                }
                n => panic!("{hit}: {n:?}"),
            }
        }
        assert_eq!((done + missed, missed as u64), (10, e.dropped));
        // the scan says why one was not named; a name that came is kept
        e.take(Capture::NotIdentified { session: 1, hit: 1, freq_hz: 100e6, why: "the scan stopped".into() });
        assert!(matches!(e.naming(1), Some(Naming::Done(_))));
        e.again(1);
        e.take(Capture::NotIdentified { session: 1, hit: 1, freq_hz: 100e6, why: "the radio was retuned".into() });
        assert_eq!(e.naming(1), Some(&Naming::Missed("the radio was retuned".into())));
        // a new scan: the names of the last one are not shown for its hits
        e.take(Capture::NotIdentified { session: 2, hit: 5, freq_hz: 100e6, why: "x".into() });
        assert_eq!(e.session, 2);
        assert!(e.naming(1).is_none() && e.label(1).is_none() && e.dropped == 0);
        // a late word of the old scan is ignored
        e.take(cap(1, 3));
        assert!(e.naming(3).is_none());
    }
}
