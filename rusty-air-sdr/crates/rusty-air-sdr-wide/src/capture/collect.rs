// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Collecting a request's samples: following the radio's span, ending
//! early, and handing the samples to a worker.

use super::*;

/// How long a request may take in all (three times its seconds and the
/// wait for the first samples; a radio that keeps moving restarts it).
pub(super) fn deadline(g: &Inner) -> Duration {
    let secs = g.plan.as_ref().map_or(0.0, |p| 3.0 * p.want_secs);
    NO_INPUT + Duration::from_secs_f64(secs.clamp(0.0, 60.0))
}

/// Follow the span of block `t`: plan the first one, start again at the
/// same frequency when the radio moved, or end the request. False: the
/// request ended.
pub(super) fn follow(g: &mut Inner, t: &Tuning) -> bool {
    let (center, rate, span) = (t.center, t.source_rate, t.valid_span());
    let Some(req) = g.req.as_mut() else {
        return false;
    };
    if let Some(p) = &g.plan
        && p.center == center
        && p.rate == rate
        && p.span == span
    {
        return true;
    }
    let moved = g.plan.is_some();
    if moved && !req.job.has_place() {
        // "the strongest" or "all": of the span that was asked about
        fail(g, Failure::Retuned);
        return false;
    }
    let rf_ref = *req.rf_ref.get_or_insert(center);
    let job = req.job.moved(rf_ref - center);
    let secs = req.secs;
    match plan(job, secs, center, rate, span) {
        Ok(mut p) => {
            // the radio is tuned dc_shift below the centre: its spike is there
            p.radio = g.radio.tuned_at(-t.dc_shift);
            g.buf.clear();
            // Avoid copying large buffers mid-capture or doubling past the cap.
            g.buf.reserve_exact(p.want);
            g.plan = Some(p);
            g.state = CaptureState::Collecting(0.0);
            true
        }
        Err(f) => {
            fail(g, if moved { Failure::Retuned } else { f });
            false
        }
    }
}

/// How to collect `job` (from `center`) in this span.
fn plan(job: Job, secs: f64, center: Hz, rate: f64, span: (Hz, Hz)) -> Result<Plan, Failure> {
    let (lo_ok, hi_ok) = span;
    let job = match job {
        Job::At { hz, .. } if hz < lo_ok || hz > hi_ok => return Err(Failure::OutsideSpan),
        Job::One { lo_hz, hi_hz } if hi_hz > lo_hz => {
            let (lo, hi) = (lo_hz.max(lo_ok), hi_hz.min(hi_ok));
            if lo >= hi {
                return Err(Failure::OutsideSpan);
            }
            Job::One {
                lo_hz: lo,
                hi_hz: hi,
            }
        }
        j => j,
    };
    let (want_secs, _, _) = plan_seconds(&job, secs, rate);
    let slice = slice_of(&job, rate).map(|(c, out)| (Channelizer::new(rate, out, -c), c));
    let keep_rate = slice.as_ref().map_or(rate, |(ch, _)| ch.out_rate());
    let exact = want_secs * keep_rate;
    let want = (exact as usize).clamp(MIN_SAMPLES, sample_limit(&job));
    Ok(Plan {
        center,
        rate,
        span,
        job,
        slice,
        keep_rate,
        want,
        want_secs,
        capped: exact > sample_limit(&job) as f64,
        scratch: Vec::new(),
        radio: RadioInfo::default(),
    })
}

pub(super) fn fail(g: &mut Inner, f: Failure) {
    g.generation += 1;
    g.req = None;
    g.plan = None;
    g.buf = Vec::new();
    g.pending = None;
    g.state = CaptureState::Failed(f);
}

/// The input ended early (`cut`): identify what came when it is more than
/// half, or end the request with a failure.
pub(super) fn end_early(inner: &Arc<Mutex<Inner>>, g: &mut Inner, cut: Cut) {
    let (got, want, keep, want_secs) = match &g.plan {
        Some(p) => (g.buf.len(), p.want, p.keep_rate, p.want_secs),
        None => {
            let want_s = g.req.map_or(0.0, |r| r.secs);
            fail(
                g,
                match cut {
                    Cut::EndOfInput => Failure::EndOfInput { got_s: 0.0, want_s },
                    _ => Failure::TimedOut { got_s: 0.0, want_s },
                },
            );
            return;
        }
    };
    if got >= MIN_SAMPLES && 2 * got >= want {
        finish(inner, g, Some(cut));
        return;
    }
    let got_s = got as f64 / keep.max(1.0);
    let f = match cut {
        Cut::EndOfInput => Failure::EndOfInput {
            got_s,
            want_s: want_secs,
        },
        _ => Failure::TimedOut {
            got_s,
            want_s: want_secs,
        },
    };
    fail(g, f);
}

/// The samples are there: identify them on a worker.
pub(super) fn finish(inner: &Arc<Mutex<Inner>>, g: &mut Inner, cut: Option<Cut>) {
    let (Some(req), Some(p)) = (g.req.take(), g.plan.take()) else {
        return;
    };
    let work = Work {
        generation: g.generation,
        job: p.job,
        buf: std::mem::take(&mut g.buf),
        center: p.center,
        rate: p.rate,
        span: p.span,
        slice: p.slice.as_ref().map(|(ch, c)| (*c, ch.out_rate())),
        want_secs: p.want_secs,
        cut,
        requested_rf: req.job.place().map(|h| req.rf_ref.unwrap_or(p.center) + h),
        radio: p.radio,
    };
    g.state = CaptureState::Working;
    if g.busy >= MAX_WORKERS {
        g.pending = Some(work);
        return;
    }
    g.busy += 1;
    let inner2 = inner.clone();
    let spawned = std::thread::Builder::new()
        .name("rusty-air-sdr-sigid".into())
        .spawn(move || worker(inner2, work));
    if let Err(e) = spawned {
        log::warn!("wide: cannot start the identifier thread: {e}");
        g.busy -= 1;
        g.state = CaptureState::Failed(Failure::NoThread(e.to_string()));
    }
}

/// Identify, publish while the request is still the current one, then take
/// the request that waits.
fn worker(inner: Arc<Mutex<Inner>>, mut work: Work) {
    loop {
        let buf = std::mem::take(&mut work.buf);
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&work, &buf)));
        drop(buf);
        let mut g = inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.generation == work.generation {
            g.state = match res {
                Ok(mut r) => {
                    g.seq += 1;
                    r.seq = g.seq;
                    CaptureState::Done(Arc::new(r))
                }
                Err(_) => CaptureState::Failed(Failure::Crashed),
            };
        }
        match g.pending.take() {
            Some(next) if next.generation == g.generation => work = next,
            _ => {
                g.busy -= 1;
                return;
            }
        }
    }
}
