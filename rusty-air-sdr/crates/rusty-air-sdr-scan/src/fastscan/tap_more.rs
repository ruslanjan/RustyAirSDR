// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Helpers of the scan tap: the random shift of a step (continuous
//! partitioning) and the events it sends.

use super::*;

impl FastScanTap {
    /// How far beside its centre the step now is tuned, in whole bins: a
    /// random place inside its [`FastScanner::tune_slack`] (continuous
    /// partitioning), else [`FastScanner::tune_offset`].
    pub(super) fn beside_hz(&mut self) -> f64 {
        let shift = self.tuning.as_ref().map_or(0.0, |t| t.dc_shift);
        let continuous = self.start.as_ref().is_some_and(|s| s.continuous);
        let Some(sc) = self.sc.as_mut() else { return 0.0 };
        sc.set_lo_shift(shift);
        let p = sc.plan();
        let hop = p.order[self.pos];
        let slack = if continuous { sc.tune_slack(hop) } else { None };
        let Some((lo, hi)) = slack else { return sc.tune_offset(hop) as f64 * p.bin_hz };
        // xorshift64*
        let x = &mut self.jitter;
        *x ^= *x >> 12;
        *x ^= *x << 25;
        *x ^= *x >> 27;
        let r = x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11;
        let d = lo + (r % (hi - lo + 1) as u64) as i64;
        d as f64 * p.bin_hz
    }

    /// The source followed a retune.
    pub(super) fn tuned(&mut self) {
        self.moved = true;
        if std::mem::take(&mut self.failed) > 0 {
            self.snap.note.clear();
        }
    }

    /// A retune timed out and the source is still at `at`. One that never
    /// followed a retune, asked for two steps, has a fixed centre. One that did is a
    /// radio with a failed tune: the scan leaves this step out and goes on.
    pub(super) fn tune_failed(&mut self, at: f64, now: f64, out: &mut Vec<Command>) {
        self.failed += 1;
        if self.moved {
            self.snap.note = "the radio did not retune: this step is left out".into();
            if self.next_pos(now) && !self.new_pass() {
                self.stop(out);
                return;
            }
        } else if self.failed == 1 {
            // the driver may refuse this one step only
            let n = self.sc.as_ref().map_or(1, |s| s.plan().order.len());
            self.pos = (self.pos + 1) % n;
        } else {
            self.fixed = true;
            self.pos = 0;
            self.centre = at;
            self.snap.note = "the source does not retune: only the part of the range \
                              in its capture is scanned"
                .into();
        }
        self.enter_hop(now, out);
    }

    pub(super) fn send_captures(&self, caps: Vec<Capture>) {
        for c in caps {
            let _ = self.ev_tx.try_send(FastScanEvent::Capture(Box::new(c)));
        }
    }

    pub(super) fn send_hits(&self, ev: Vec<HitEvent>) {
        for e in ev {
            let _ = self.ev_tx.try_send(match e {
                HitEvent::Start(h) => FastScanEvent::HitStart(h),
                HitEvent::End(h) => FastScanEvent::HitEnd(h),
            });
        }
    }
}
