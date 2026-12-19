// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Identifying collected samples: a slice around one signal or the whole span.

use super::*;

/// Identify. `w.span`: the part of the span with real signal; a region
/// outside it (the wrapped edge of tune beside) is not identified.
pub(super) fn run(w: &Work, x: &[Complex32]) -> CaptureResult {
    let (center, rate) = (w.center, w.rate);
    let mut res = CaptureResult {
        center,
        rate,
        job: w.job,
        requested_rf: w.requested_rf,
        secs: x.len() as f64 / w.slice.map_or(rate, |s| s.1).max(1.0),
        want_secs: w.want_secs,
        cut: w.cut,
        slice_rate: w.slice.map(|s| s.1),
        at: SystemTime::now(),
        ..CaptureResult::default()
    };
    if let Some((shift_hz, out)) = w.slice {
        // a slice around one signal
        let s = Slice {
            rf_hz: center,
            shift_hz,
            span_rate: rate,
        };
        match w.job {
            Job::At { hz, width_hz } => {
                res.found
                    .push(sigid::identify_at_in(x, out, &s, hz - shift_hz, width_hz, &w.radio));
            }
            Job::One { lo_hz, hi_hz } => {
                let r = sigid::identify_region_in(x, out, &s, lo_hz - shift_hz, hi_hz - shift_hz, &w.radio);
                res.found.push((region_of(lo_hz, hi_hz, &r), r));
            }
            Job::All { .. } => {}
        }
        return res;
    }
    res.found = identify_span(w.job, x, center, rate, w.span, &w.radio);
    res
}

fn region_of(lo_hz: f64, hi_hz: f64, r: &IdResult) -> Region {
    Region {
        lo_hz,
        hi_hz,
        centre_hz: r.f.centre_hz,
        bw_hz: r.f.obw_hz,
        snr_db: r.f.snr_db,
        power_db: r.f.power_db,
    }
}

/// Identify on samples of the whole span.
fn identify_span(
    job: Job,
    x: &[Complex32],
    center: Hz,
    rate: f64,
    span: (Hz, Hz),
    radio: &RadioInfo,
) -> Vec<(Region, IdResult)> {
    let (lo_ok, hi_ok) = span;
    let whole = lo_ok <= -rate / 2.0 && hi_ok >= rate / 2.0;
    match job {
        Job::At { hz, width_hz } => {
            // the same path as every other caller (`sigid::identify_at`)
            if hz < lo_ok || hz > hi_ok {
                return Vec::new();
            }
            vec![sigid::identify_at(x, rate, center, hz, width_hz, radio)]
        }
        Job::One { lo_hz, hi_hz } if !whole => {
            // the strongest (lo == hi): only in the valid part
            let (lo, hi) = if lo_hz == hi_hz {
                (lo_ok, hi_ok)
            } else {
                (lo_hz.max(lo_ok), hi_hz.min(hi_ok))
            };
            if lo < hi {
                return identify_span(
                    Job::One {
                        lo_hz: lo,
                        hi_hz: hi,
                    },
                    x,
                    center,
                    rate,
                    (-rate, rate),
                    radio,
                );
            }
            Vec::new()
        }
        Job::One { lo_hz, hi_hz } => {
            let r = sigid::identify_region(x, rate, center, lo_hz, hi_hz, radio);
            vec![(region_of(lo_hz, hi_hz, &r), r)]
        }
        Job::All { max_n } => {
            let inside = |r: &Region| r.lo_hz >= lo_ok && r.hi_hz <= hi_ok;
            // each signal as "Tuned channel" names it (`sigid::identify_all`)
            sigid::identify_all(x, rate, center, max_n, radio, inside)
        }
    }
}
