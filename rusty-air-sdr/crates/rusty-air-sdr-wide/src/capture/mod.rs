// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The identifier's capture (port of the C++ `sigid::Capture`): an engine
//! tap that, when armed, copies source IQ until it has enough, then runs
//! [`sigid::identify`] (one region) or identifies every signal of the span
//! on a thread of its own. While not armed the tap copies nothing.
//!
//! Who owns the result: every request (start, cancel, a result given
//! directly) takes a new generation, and a worker publishes its result only
//! while its generation is still the current one. An older job that ends
//! late cannot show its answer for a newer click.
//!
//! The samples are consecutive: every block is taken whole, from the first
//! after the request to the last that is needed. A request for one signal
//! keeps a slice of the span around it, brought to baseband while
//! collecting, so its seconds are not cut by the memory budget of a wide
//! radio. A request ends: with a result, or as a [`Failure`] when the input
//! stops, the file ends too early, no samples come, or the radio moves so
//! that the signal asked for leaves the span. A retune that keeps the
//! signal in the span starts the collection again at the same frequency.

use crate::sigid::{self, IdResult, RadioInfo, Region, Slice};
use rusty_air_sdr_core::{Complex32, Hz};
use rusty_air_sdr_dsp::Channelizer;
use rusty_air_sdr_engine::{Tap, TapCtx, TapEvent, TapMask, Tuning};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

mod collect;
mod run;
use collect::{deadline, end_early, fail, finish, follow};
use run::run;

/// Usual limit of one capture (32 MiB). On 64-bit desktops give a
/// whole-span survey room for two seconds of a 6 MS/s radio (96 MiB).
pub const MAX_SAMPLES: usize = 4 << 20;

fn sample_limit(job: &Job) -> usize {
    if cfg!(all(target_pointer_width = "64", not(target_os = "android"))) && matches!(job, Job::All { .. }) {
        12 << 20
    } else {
        MAX_SAMPLES
    }
}

/// Fewest samples the identifier works on.
const MIN_SAMPLES: usize = 4096;

/// Most identifications that run at the same time. A newer request that
/// is ready while they run waits for one of them (only the newest waits).
pub const MAX_WORKERS: usize = 2;

/// Without a sample from the input for this long, a request ends.
const NO_INPUT: Duration = Duration::from_secs(5);

/// What to capture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Job {
    /// One signal: the region (Hz from the span centre); lo == hi: the strongest.
    One { lo_hz: f64, hi_hz: f64 },
    /// The signal at `hz` (from the span centre), however wide it is; a
    /// channel of `width_hz` around `hz` when there is none.
    At { hz: f64, width_hz: f64 },
    /// Every signal of the span (at most `max_n`).
    All { max_n: usize },
}

impl Job {
    /// The job names one frequency (and not "the strongest" or "all").
    fn has_place(&self) -> bool {
        match *self {
            Job::One { lo_hz, hi_hz } => hi_hz > lo_hz,
            Job::At { .. } => true,
            Job::All { .. } => false,
        }
    }

    /// The same frequencies, from a centre `by` Hz lower.
    fn moved(self, by: f64) -> Job {
        match self {
            Job::One { lo_hz, hi_hz } if hi_hz > lo_hz => Job::One {
                lo_hz: lo_hz + by,
                hi_hz: hi_hz + by,
            },
            Job::At { hz, width_hz } => Job::At {
                hz: hz + by,
                width_hz,
            },
            j => j,
        }
    }

    /// The frequency asked for, Hz from the centre (the middle of a region).
    fn place(&self) -> Option<f64> {
        match *self {
            Job::One { lo_hz, hi_hz } if hi_hz > lo_hz => Some(0.5 * (lo_hz + hi_hz)),
            Job::At { hz, .. } => Some(hz),
            _ => None,
        }
    }
}

/// Why a request ended without a result.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// The receiver stopped while collecting.
    Stopped,
    /// The file ended before enough samples came.
    EndOfInput { got_s: f64, want_s: f64 },
    /// Too few samples came in time (none: `got_s` 0).
    TimedOut { got_s: f64, want_s: f64 },
    /// The radio moved and the signal asked for is no longer in its span
    /// (or "the strongest" / "all signals" of a span that moved).
    Retuned,
    /// The frequency asked for is outside the part of the span with signal.
    OutsideSpan,
    /// The identifier thread could not start.
    NoThread(String),
    /// The identifier failed on these samples (a bug).
    Crashed,
}

impl Failure {
    /// For the user.
    pub fn text(&self) -> String {
        match self {
            Failure::Stopped => {
                "Stopped: the receiver stopped before the capture was complete.".into()
            }
            Failure::EndOfInput { got_s, want_s } => format!(
                "Too little data: the file ended after {got_s:.2} s of the {want_s:.2} s needed."
            ),
            Failure::TimedOut { got_s, want_s } if *got_s <= 0.0 => format!(
                "Timed out: no samples came from the input in {} s (wanted {want_s:.2} s).",
                NO_INPUT.as_secs()
            ),
            Failure::TimedOut { got_s, want_s } => format!(
                "Timed out: only {got_s:.2} s of the {want_s:.2} s came in time (the input is slow or drops samples)."
            ),
            Failure::Retuned => {
                "Interrupted: the radio was retuned and the signal is no longer in its span.".into()
            }
            Failure::OutsideSpan => {
                "That frequency is outside the part of the span with signal.".into()
            }
            Failure::NoThread(e) => format!("Could not start the identifier: {e}"),
            Failure::Crashed => "The identifier failed on these samples.".into(),
        }
    }
}

/// Why a capture is shorter than asked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cut {
    /// The memory budget of a whole-span capture.
    Memory,
    /// The file ended (more than half was there).
    EndOfInput,
    /// The input was slow (more than half came in time).
    TimedOut,
}

/// The state of the capture.
#[derive(Debug, Clone, Default)]
pub enum CaptureState {
    #[default]
    Idle,
    /// Collecting: the share collected (0 ..= 1).
    Collecting(f32),
    Working,
    /// The result of the last job.
    Done(Arc<CaptureResult>),
    /// The last job ended without a result.
    Failed(Failure),
}

/// The result of a job.
#[derive(Debug, Clone)]
pub struct CaptureResult {
    /// The span the samples came from: centre and rate.
    pub center: Hz,
    pub rate: f64,
    /// One result per signal (one for [`Job::One`]).
    pub found: Vec<(Region, IdResult)>,
    pub seq: u64,
    /// The job, from the centre of the span captured.
    pub job: Job,
    /// The frequency asked for (Hz, RF), for one signal.
    pub requested_rf: Option<Hz>,
    /// Seconds of signal captured, and asked for.
    pub secs: f64,
    pub want_secs: f64,
    /// Why it is shorter than asked.
    pub cut: Option<Cut>,
    /// The rate of the slice kept around one signal (none: the whole span).
    pub slice_rate: Option<f64>,
    /// When the last sample came.
    pub at: SystemTime,
}

impl Default for CaptureResult {
    fn default() -> Self {
        CaptureResult {
            center: 0.0,
            rate: 0.0,
            found: Vec::new(),
            seq: 0,
            job: Job::All { max_n: 0 },
            requested_rf: None,
            secs: 0.0,
            want_secs: 0.0,
            cut: None,
            slice_rate: None,
            at: SystemTime::UNIX_EPOCH,
        }
    }
}

/// How long a job will capture at a rate: (seconds asked, seconds it
/// gets, the rate it keeps). One signal is cut out of the span while
/// collecting. The whole span is capped by the platform memory budget.
pub fn plan_seconds(job: &Job, seconds: f64, rate: f64) -> (f64, f64, f64) {
    let want = if seconds > 0.0 && seconds.is_finite() {
        seconds
    } else if sample_limit(job) > MAX_SAMPLES {
        2.0
    } else {
        sigid::capture_seconds(rate)
    };
    let keep = slice_of(job, rate).map_or(rate, |(_, out)| out);
    if !(keep > 0.0) {
        return (want, 0.0, keep);
    }
    let n = ((want * keep) as usize).clamp(MIN_SAMPLES, sample_limit(job));
    (want, n as f64 / keep, keep)
}

/// The slice that a job keeps (its centre from the span's centre, its
/// rate), when it is much narrower than the span.
fn slice_of(job: &Job, rate: f64) -> Option<(f64, f64)> {
    let (c, out) = match *job {
        Job::At { hz, width_hz } => (hz, sigid::slice_rate_at(width_hz.abs().max(1e3))),
        Job::One { lo_hz, hi_hz } if hi_hz > lo_hz => {
            (0.5 * (lo_hz + hi_hz), sigid::narrow_rate(hi_hz - lo_hz))
        }
        _ => return None,
    };
    (out <= 0.5 * rate).then_some((c, out))
}

/// A request as the user made it.
#[derive(Debug, Clone, Copy)]
struct Request {
    job: Job,
    secs: f64,
    /// The RF centre the job's frequencies are from (none: the first block's).
    rf_ref: Option<Hz>,
    /// When it was made, or when the last block came.
    last: Instant,
    /// When it was made.
    asked: Instant,
}

/// How the current span is collected.
struct Plan {
    center: Hz,
    rate: f64,
    span: (Hz, Hz),
    /// The job, from this centre.
    job: Job,
    slice: Option<(Channelizer, f64)>,
    keep_rate: f64,
    want: usize,
    want_secs: f64,
    capped: bool,
    scratch: Vec<Complex32>,
    /// The radio, tuned where the block said ([`Capture::set_radio`]).
    radio: RadioInfo,
}

/// An identification to run.
struct Work {
    generation: u64,
    job: Job,
    buf: Vec<Complex32>,
    center: Hz,
    rate: f64,
    span: (Hz, Hz),
    slice: Option<(f64, f64)>,
    want_secs: f64,
    cut: Option<Cut>,
    requested_rf: Option<Hz>,
    radio: RadioInfo,
}

#[derive(Default)]
struct Inner {
    req: Option<Request>,
    plan: Option<Plan>,
    buf: Vec<Complex32>,
    state: CaptureState,
    /// The generation of the current request: a result of another is not published.
    generation: u64,
    seq: u64,
    /// Identifications running.
    busy: usize,
    /// The newest one waiting for a free worker.
    pending: Option<Work>,
    /// The radio in use ([`Capture::set_radio`]); where it is tuned comes
    /// from each block's tuning.
    radio: RadioInfo,
}

/// The handle (cheap to clone): start a job, read the state.
#[derive(Clone, Default)]
pub struct Capture {
    inner: Arc<Mutex<Inner>>,
}

impl Capture {
    pub fn new() -> Capture {
        Capture::default()
    }

    /// A tap for an engine that feeds this capture.
    pub fn tap(&self) -> IdentifierTap {
        IdentifierTap {
            inner: self.inner.clone(),
        }
    }

    /// Start a job of `seconds` of signal (0: the C++ rule,
    /// [`sigid::capture_seconds`]). `rf_ref`: the RF centre that the job's
    /// frequencies are from (none: the centre of the first block); a job
    /// for one frequency follows that frequency when the radio moves. A
    /// running job is dropped: its result is never shown.
    pub fn start(&self, job: Job, seconds: f64, rf_ref: Option<Hz>) {
        let mut g = self.lock();
        g.generation += 1;
        let now = Instant::now();
        g.req = Some(Request {
            job,
            secs: if seconds > 0.0 && seconds.is_finite() {
                seconds
            } else {
                0.0
            },
            rf_ref: rf_ref.filter(|r| r.is_finite() && *r > 0.0),
            last: now,
            asked: now,
        });
        g.plan = None;
        g.buf = Vec::new();
        g.pending = None;
        g.state = CaptureState::Collecting(0.0);
    }

    /// The radio that makes the samples (its model: which clock spurs it
    /// can show). Not known by default.
    pub fn set_radio(&self, radio: RadioInfo) {
        self.lock().radio = RadioInfo {
            dc_hz: None,
            ..radio
        };
    }

    /// Do a job on samples that are already there (a recording, a test),
    /// on this thread; the state is `Done` after it.
    pub fn run_now(&self, job: Job, x: &[Complex32], center: Hz, rate: f64) {
        let (generation, radio) = {
            let mut g = self.lock();
            g.generation += 1;
            g.req = None;
            g.plan = None;
            g.buf = Vec::new();
            g.pending = None;
            (g.generation, g.radio)
        };
        let secs = if rate > 0.0 {
            x.len() as f64 / rate
        } else {
            0.0
        };
        let mut res = run(
            &Work {
                generation,
                job,
                buf: Vec::new(),
                center,
                rate,
                span: (-rate, rate),
                slice: None,
                want_secs: secs,
                cut: None,
                requested_rf: job.place().map(|p| center + p),
                radio,
            },
            x,
        );
        let mut g = self.lock();
        if g.generation == generation {
            g.seq += 1;
            res.seq = g.seq;
            g.state = CaptureState::Done(Arc::new(res));
        }
    }

    pub fn cancel(&self) {
        let mut g = self.lock();
        g.generation += 1;
        g.req = None;
        g.plan = None;
        g.buf = Vec::new();
        g.pending = None;
        g.state = CaptureState::Idle;
    }

    /// The state (a request that got no samples for too long ends here).
    pub fn state(&self) -> CaptureState {
        let mut g = self.lock();
        if let Some(r) = g.req
            && (r.last.elapsed() > NO_INPUT || r.asked.elapsed() > deadline(&g))
        {
            end_early(&self.inner, &mut g, Cut::TimedOut);
        }
        g.state.clone()
    }

    /// Identifications running now (tests).
    pub fn busy(&self) -> usize {
        self.lock().busy
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn feed(inner: &Arc<Mutex<Inner>>, x: &[Complex32], t: &Tuning) {
        // the lock is short on the panel's side; a block skipped here
        // would break the samples' continuity
        let mut g = inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.req.is_none() || !(t.source_rate > 0.0) || x.is_empty() {
            return;
        }
        if !follow(&mut g, t) {
            return;
        }
        if let Some(r) = g.req.as_mut() {
            r.last = Instant::now();
        }
        let Inner { plan, buf, .. } = &mut *g;
        let Some(p) = plan.as_mut() else { return };
        let room = p.want.saturating_sub(buf.len());
        match &mut p.slice {
            Some((ch, _)) => {
                ch.process(x, &mut p.scratch);
                let take = room.min(p.scratch.len());
                buf.extend_from_slice(&p.scratch[..take]);
            }
            None => {
                let take = room.min(x.len());
                buf.extend_from_slice(&x[..take]);
            }
        }
        let (have, want) = (buf.len(), p.want);
        if have < want {
            g.state = CaptureState::Collecting(have as f32 / want.max(1) as f32);
            return;
        }
        let cut = p.capped.then_some(Cut::Memory);
        finish(inner, &mut g, cut);
    }

    /// A state event of the engine.
    fn on_event(inner: &Arc<Mutex<Inner>>, ev: &TapEvent<'_>) {
        let mut g = inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.req.is_none() {
            return;
        }
        match ev {
            TapEvent::Tuned(t) if t.source_rate > 0.0 => {
                follow(&mut g, t);
            }
            TapEvent::Started => {
                // another run of the source: its samples do not follow the
                // ones kept; collect again (at the same frequency)
                g.plan = None;
                g.buf.clear();
            }
            TapEvent::Stopped => fail(&mut g, Failure::Stopped),
            TapEvent::EndOfInput => end_early(inner, &mut g, Cut::EndOfInput),
            _ => {}
        }
    }
}

/// The engine tap of a [`Capture`]. (Not `rusty_air_sdr_tools::CaptureTap`: that tap sends blocks to a buffer; this one
/// collects a fixed length for the identifier and copies nothing while it is not armed.)
pub struct IdentifierTap {
    inner: Arc<Mutex<Inner>>,
}

impl Tap for IdentifierTap {
    fn name(&self) -> &str {
        "wide identifier"
    }
    fn wants(&self) -> TapMask {
        TapMask::IQ | TapMask::STATE
    }
    fn event(&mut self, ev: &TapEvent<'_>, _ctx: &mut TapCtx) {
        match ev {
            TapEvent::Iq { samples, tuning } => Capture::feed(&self.inner, samples, tuning),
            _ => Capture::on_event(&self.inner, ev),
        }
    }
}

#[cfg(test)]
mod ownership_tests;
#[cfg(test)]
mod tests;
