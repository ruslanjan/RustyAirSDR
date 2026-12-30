// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tuning by hand (worker/tune.rs): the picture goes on during a drag, each frame has the frequencies it was made
//! at, and the last centre is always tuned.

use super::*;
use crate::{Snapshot, Tuning};

pub(super) const FS: f64 = 240_000.0;
const ON_AIR: Hz = 100.03e6;
/// The tests run beside others on a busy computer: what must come is waited for this long, and what is counted is not
/// compared with the clock.
pub(super) const WAIT: f64 = 30.0;
pub(super) const HOME: Hz = 100e6;
/// The radio goes no higher: asked for more it takes this.
pub(super) const TOP: Hz = 200e6;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Way {
    /// `set_center_frequency` waits, as most drivers.
    Blocks,
    /// `start_tune` returns at once; the samples end when the tuner moves, after 0.6 of the time.
    ReadsOn,
    /// As `ReadsOn`, but `start_tune` never ends, and gives no samples meanwhile.
    Stuck,
}

/// The centres that were tuned (the tune is at its end), and those that `start_tune` began.
#[derive(Default)]
pub(super) struct Log {
    done: Mutex<Vec<Hz>>,
    begun: Mutex<Vec<Hz>>,
}

impl std::ops::Deref for Log {
    type Target = Mutex<Vec<Hz>>;
    fn deref(&self) -> &Self::Target {
        &self.done
    }
}

impl Log {
    /// Wait until the radio began to tune to `f`.
    pub fn wait_begun(&self, f: Hz) {
        let t0 = Instant::now();
        while !self.begun.lock().unwrap().contains(&f) {
            assert!(t0.elapsed().as_secs_f64() < WAIT, "no tune to {f}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

pub(super) type Tunes = Arc<Log>;

/// A radio in real time with a carrier at `ON_AIR` and blocks of 5 ms.
pub(super) struct Live {
    way: Way,
    takes: Duration,
    fails: bool,
    /// The centre that the caller knows, and the running tune.
    center: Hz,
    going: Option<(Hz, Instant)>,
    t0: Instant,
    /// Samples taken or lost since `t0`.
    pos: u64,
    phase: f64,
    tunes: Tunes,
}

impl Live {
    fn now(&self) -> u64 {
        (self.t0.elapsed().as_secs_f64() * FS) as u64 / 1200 * 1200
    }
}

impl Source for Live {
    fn sample_rate(&self) -> f64 {
        FS
    }
    fn center_frequency(&self) -> Hz {
        self.center
    }
    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        assert!(self.going.is_none(), "a tune in a tune");
        std::thread::sleep(self.takes);
        self.tunes.lock().unwrap().push(f);
        self.center = f.min(TOP);
        self.pos = self.now();
        Ok(self.center)
    }
    fn start_tune(&mut self, f: Hz) -> Result<Option<Hz>> {
        if self.way == Way::Blocks {
            return self.set_center_frequency(f).map(Some);
        }
        assert!(self.going.is_none(), "a tune in a tune");
        self.tunes.begun.lock().unwrap().push(f);
        self.going = Some((f, Instant::now()));
        Ok(None)
    }
    fn poll_tune(&mut self) -> Option<Result<Hz>> {
        if self.way == Way::Stuck {
            return None;
        }
        let (f, _) = self.going.take_if(|g| g.1.elapsed() >= self.takes)?;
        self.pos = self.now();
        if self.fails {
            return Some(Err(Error::Device("no answer".into())));
        }
        self.tunes.lock().unwrap().push(f);
        self.center = f.min(TOP);
        Some(Ok(self.center))
    }
    fn set_gain(&mut self, _db: Option<f32>) -> Result<()> {
        Ok(())
    }
    fn read(&mut self, out: &mut [Complex32]) -> Result<usize> {
        let mut end = self.now();
        if let Some((_, t)) = self.going {
            let moves = t + self.takes.mul_f64(0.6);
            if self.way == Way::Stuck {
                return Ok(0);
            }
            end = end.min((moves.duration_since(self.t0).as_secs_f64() * FS) as u64);
        }
        let k = (end.saturating_sub(self.pos) as usize).min(out.len());
        let step = std::f64::consts::TAU * (ON_AIR - self.center) / FS;
        for o in &mut out[..k] {
            self.phase = (self.phase + step) % std::f64::consts::TAU;
            *o = Complex32::new(0.5 * self.phase.cos() as f32, 0.5 * self.phase.sin() as f32);
        }
        self.pos += k as u64;
        Ok(k)
    }
    fn is_realtime(&self) -> bool {
        true
    }
    fn describe(&self) -> String {
        "live".into()
    }
}

pub(super) fn live(way: Way, ms: u64, fails: bool, offset: Hz) -> (Engine, Tunes) {
    live_with(way, ms, fails, offset, factories(tone_src(0.0), 0, None).0)
}

pub(super) fn live_with(way: Way, ms: u64, fails: bool, offset: Hz, mut f: Factories) -> (Engine, Tunes) {
    let tunes = Tunes::default();
    let t2 = tunes.clone();
    f.open_source = Box::new(move |_k: &SourceKind, _r: &crate::deps::OpenRequest| {
        Ok(Box::new(Live {
            way,
            takes: Duration::from_millis(ms),
            fails,
            center: HOME,
            going: None,
            t0: Instant::now(),
            pos: 0,
            phase: 0.0,
            tunes: t2.clone(),
        }) as Box<dyn Source>)
    });
    let mut c = cfg(ModeId("nfm"), offset, false);
    c.source = SourceKind::RtlUsb { index: 0 };
    c.spectrum_fps = 30.0;
    let e = Engine::spawn_with(c, true, f);
    wait_for(&e, WAIT, |s| s.spectrum_seq > 3);
    tunes.lock().unwrap().clear();
    (e, tunes)
}

/// The frequency of the strongest bin of the picture.
fn peak_hz(s: &Snapshot) -> Hz {
    let n = s.spectrum.len();
    let i = (0..n).max_by(|&a, &b| s.spectrum[a].total_cmp(&s.spectrum[b])).unwrap();
    s.picture().center + (i as f64 - (n / 2) as f64) * FS / n as f64
}

#[test]
fn a_queued_drag_previews_the_current_band_then_restores_the_full_fft() {
    struct Display(std::sync::mpsc::Sender<()>, Arc<Mutex<Vec<Hz>>>);
    impl Tap for Display {
        fn name(&self) -> &str { "preview test" }
        fn wants(&self) -> TapMask { TapMask::SPECTRUM }
        fn preview_ready(&mut self) { let _ = self.0.send(()); }
        fn event(&mut self, ev: &TapEvent<'_>, _: &mut TapCtx) {
            if let TapEvent::Spectrum { tuning, .. } = ev {
                self.1.lock().unwrap().push(tuning.center);
            }
        }
    }
    let (e, tunes) = live(Way::ReadsOn, 20, false, 60e3);
    let (wake, ready) = std::sync::mpsc::channel();
    let measured = Arc::new(Mutex::new(Vec::new()));
    e.add_tap(Box::new(Display(wake, measured.clone()))).unwrap();
    assert!(e.send(Command::SetFftSize(65_536)));
    let base = wait_for(&e, WAIT, |s| s.spectrum.len() == 65_536);
    let (first, last) = (HOME + 10e3, HOME + 20e3);
    assert!(e.send(Command::SetCenter(first)));
    tunes.wait_begun(first);
    assert!(e.send(Command::SetCenter(last)));

    ready.recv_timeout(Duration::from_secs_f64(WAIT)).unwrap();
    let preview = e.snapshot();
    assert_eq!(preview.picture().center, first);
    assert!(!measured.lock().unwrap().contains(&first));
    assert_eq!(preview.spectrum.len(), base.spectrum.len());
    assert!(preview.spectrum_rbw_hz > base.spectrum_rbw_hz);
    assert_eq!(preview.measured_bins(), 2048);
    assert!((peak_hz(&preview) - ON_AIR).abs() < preview.spectrum_rbw_hz);
    let settled = wait_for(&e, WAIT, |s| s.picture().center == last);
    assert_eq!(settled.spectrum.len(), base.spectrum.len());
    assert_eq!(settled.spectrum_rbw_hz, base.spectrum_rbw_hz);
    assert_eq!(settled.measured_bins(), 65_536);
    assert!((peak_hz(&settled) - ON_AIR).abs() < settled.spectrum_rbw_hz);
}

/// What a drag gave.
struct Dragged {
    rows: f64,
    tunes: f64,
    seconds: f64,
}

/// A drag of at least 1.5 s with a new centre each 16 ms, until it made 12 rows. Each frame must show the carrier where
/// it is, and the last centre must be tuned after the end.
fn drag(way: Way, ms: u64) -> Dragged {
    let (e, tunes) = live(way, ms, false, 60e3);
    let (first, t0) = (e.snapshot().spectrum_seq, Instant::now());
    let (mut seq, mut last) = (first, HOME + 250.0);
    let check = |s: &Snapshot| {
        let f = peak_hz(s);
        assert!((f - ON_AIR).abs() < 600.0, "a carrier of {ON_AIR} is shown at {f} ({:?})", s.spectrum_at);
    };
    while t0.elapsed() < Duration::from_millis(1500) || seq < first + 12 {
        assert!(t0.elapsed().as_secs_f64() < WAIT, "the picture stands still during a drag: {} rows", seq - first);
        // up and down: the carrier stays in the band however long it takes. It is never at the centre: there it is DC
        last = HOME + if last < HOME + 40e3 { last - HOME + 500.0 } else { 250.0 };
        assert!(e.send(Command::SetCenter(last)));
        std::thread::sleep(Duration::from_millis(16));
        let s = e.snapshot();
        if s.spectrum_seq != seq {
            seq = s.spectrum_seq;
            check(&s);
        }
    }
    let d = Dragged { rows: (seq - first) as f64, tunes: tunes.lock().unwrap().len() as f64, seconds: t0.elapsed().as_secs_f64() };
    let s = wait_for(&e, WAIT, |s| s.center == last);
    check(&wait_for(&e, WAIT, |n| n.spectrum_seq > s.spectrum_seq + 1));
    assert_eq!(tunes.lock().unwrap().last(), Some(&last));
    d
}

#[test]
fn a_drag_of_a_slow_radio_makes_rows() {
    // a row for about each tune
    let d = drag(Way::Blocks, 95);
    assert!(d.rows > 0.7 * d.tunes, "{} rows of {} tunes", d.rows, d.tunes);
}

#[test]
fn a_radio_that_reads_on_makes_more_rows() {
    // two rows for a tune: one of the samples that go on
    let d = drag(Way::ReadsOn, 95);
    assert!(d.rows > 1.3 * d.tunes, "{} rows of {} tunes", d.rows, d.tunes);
}

#[test]
fn a_fast_radio_makes_rows_at_the_frame_rate() {
    let d = drag(Way::Blocks, 0);
    assert!(d.rows < 33.0 * d.seconds + 2.0, "{} rows in {} s", d.rows, d.seconds);
    assert!(d.tunes < 1.4 * d.rows + 2.0, "not a tune for each command: {} tunes, {} rows", d.tunes, d.rows);
}

/// Compares the frequency of the samples with the tuning they are given with.
pub(super) struct LabelTap(pub Arc<Mutex<Vec<(Tuning, f64)>>>);

impl Tap for LabelTap {
    fn name(&self) -> &str {
        "labels"
    }
    fn wants(&self) -> TapMask {
        TapMask::IQ
    }
    fn event(&mut self, ev: &TapEvent<'_>, _ctx: &mut TapCtx) {
        if let TapEvent::Iq { samples, tuning } = ev {
            let mut a = Complex32::default();
            for w in samples.windows(2) {
                a += w[1] * w[0].conj();
            }
            let f = f64::from(a.arg()) / std::f64::consts::TAU * FS;
            self.0.lock().unwrap().push((**tuning, tuning.center + f));
        }
    }
}

#[test]
fn a_recorder_gets_the_centre_and_the_samples_together() {
    for way in [Way::Blocks, Way::ReadsOn] {
        let (e, _) = live(way, 40, false, 60e3);
        let seen = Arc::new(Mutex::new(Vec::new()));
        e.add_tap(Box::new(LabelTap(seen.clone()))).unwrap();
        for k in 1..=30 {
            // the channel stays on its frequency: the offset goes the other way
            let d = 1000.0 * f64::from(k);
            e.send(Command::SetCenter(HOME + d));
            e.send(Command::SetOffset(60e3 - d));
            std::thread::sleep(Duration::from_millis(16));
        }
        wait_for(&e, WAIT, |s| s.center == HOME + 30e3 && s.offset == 30e3);
        let at_the_end = |(t, _): &(Tuning, f64)| t.center == HOME + 30e3;
        wait_for(&e, WAIT, |_| {
            let seen = seen.lock().unwrap();
            seen.len() > 20 && seen.last().is_some_and(at_the_end)
        });
        let seen = seen.lock().unwrap();
        for (t, f) in seen.iter() {
            // the DC removal moves the measure a little
            assert!((f - ON_AIR).abs() < 1500.0, "{t:?}: {f}");
        }
        let moved = seen.iter().filter(|(t, _)| (t.center + t.offset - HOME - 60e3).abs() > 1.0).count();
        assert!(way == Way::Blocks || moved == 0, "{moved} blocks of another channel");
        assert_eq!(seen.last().unwrap().0.center, HOME + 30e3);
    }
}

#[test]
fn a_stop_and_an_end_during_a_tune_are_safe() {
    let (e, tunes) = live(Way::ReadsOn, 300, false, 60e3);
    e.send(Command::SetCenter(101e6));
    std::thread::sleep(Duration::from_millis(30));
    e.send(Command::SetCenter(102e6)); // waits
    e.send(Command::SetOffset(-50e3));
    e.send(Command::Stop);
    wait_for(&e, WAIT, |s| !s.running);
    wait_idle(&e);
    // the next start is where the user wanted to be
    e.send(Command::Start);
    let s = wait_for(&e, WAIT, |s| s.running && s.spectrum_seq > 0 && !s.spectrum.is_empty());
    assert_eq!((s.center, s.offset), (102e6, -50e3));
    assert_eq!(tunes.lock().unwrap().last(), Some(&102e6));
    // a mode change, a gain and the end of the engine while it tunes
    e.send(Command::SetCenter(103e6));
    std::thread::sleep(Duration::from_millis(30));
    e.send(Command::SetGain(Some(10.0)));
    e.send(Command::SetMode(ModeId("am")));
    wait_for(&e, WAIT, |s| s.mode == Some(ModeId("am")) && s.center == 103e6);
    e.send(Command::SetCenter(104e6));
    std::thread::sleep(Duration::from_millis(30));
    let t = Instant::now();
    drop(e);
    assert!(t.elapsed() < Duration::from_secs(2));
}

#[test]
fn a_tune_that_fails_late_is_told() {
    let (e, _) = live(Way::ReadsOn, 40, true, 60e3);
    e.send(Command::SetCenter(101e6));
    let s = wait_for(&e, WAIT, |s| s.error.is_some());
    assert!(s.error.as_deref().is_some_and(|m| m.starts_with("tune: ") && m.contains("no answer")), "{:?}", s.error);
    assert_eq!(s.center, HOME, "the samples are still of the old centre");
    wait_for(&e, WAIT, |n| n.spectrum_seq > s.spectrum_seq + 2);
}

#[test]
fn a_tap_that_tunes_waits_for_the_end_and_takes_the_place_of_the_user() {
    let (e, tunes) = live(Way::ReadsOn, 400, false, 60e3);
    e.send(Command::SetCenter(101e6));
    tunes.wait_begun(101e6);
    e.send(Command::SetCenter(102e6)); // waits for the first
    let (mut t, seen) = count_tap(TapMask::STATUS);
    t.command = Some(Command::SetCenter(103e6));
    e.add_tap(t).unwrap();
    let s = wait_for(&e, WAIT, |s| s.center == 103e6);
    assert!(s.tune_seq > 0);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(e.snapshot().center, 103e6);
    assert_eq!(*tunes.lock().unwrap(), vec![101e6, 103e6]);
    assert!(has(&seen, "status"));
}

#[test]
fn the_tune_beside_the_dc_spike_waits_until_the_channel_rests() {
    for way in [Way::Blocks, Way::ReadsOn] {
        // a computer that is too busy to move the finger evenly lets the channel rest: then again
        let (e, tunes) = (0..20)
            .find_map(|_| {
                let (e, tunes) = live(way, 60, false, 80e3);
                let first = e.snapshot().spectrum_seq;
                let (mut at, mut gap) = (Instant::now(), Duration::ZERO);
                for k in 0..60 {
                    e.send(Command::SetOffset(80e3 - 1500.0 * f64::from(k)));
                    std::thread::sleep(Duration::from_millis(16));
                    gap = gap.max(at.elapsed());
                    at = Instant::now();
                }
                let (moved, rows) = (!tunes.lock().unwrap().is_empty(), e.snapshot().spectrum_seq - first);
                // it rests after 250 ms
                if gap > Duration::from_millis(150) {
                    return None;
                }
                assert!(!moved, "the radio moved under the finger");
                assert!(rows > 4, "{rows}");
                Some((e, tunes))
            })
            .expect("an even drag");
        // at rest near the centre: the spike goes out of the channel
        let s = wait_for(&e, WAIT, |s| s.dc_shift != 0.0);
        assert!((s.offset + s.dc_shift).abs() > 25e3 && s.center == HOME);
        assert_eq!(tunes.lock().unwrap().len(), 1);
        let s = wait_for(&e, WAIT, |n| n.spectrum_seq > s.spectrum_seq + 2);
        assert!((peak_hz(&s) - ON_AIR).abs() < 600.0, "{}", peak_hz(&s));
    }
}
