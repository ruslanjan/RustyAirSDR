// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Where the radio and the channel are, and where they go.

use super::super::RustyAirSdrApp;
use crate::format::snap_offset;
use crate::settings::SourceType;
use crate::widgets::spectrum::{Band, TunePlan, tune_plan};
use rusty_air_sdr_core::Hz;
use rusty_air_sdr_engine::Snapshot;

/// After a centre went to the radio, the screen shows that centre until the radio is there or refuses it, at most this
/// long (a radio that does not answer); then it shows the centre of the samples.
const TUNE_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

/// The tuning steps are counted from the radio's centre. After a drag of the radio they are still counted from the
/// centre before it: the channels of a band plan stay on the steps.
#[derive(Debug, Clone, Copy)]
pub(in crate::app) struct Grid {
    /// The centre that this is for: another way to tune the radio starts at a new one.
    center: Hz,
    from: Hz,
}

impl RustyAirSdrApp {
    /// How far the radio's centre is above the frequency that the tuning steps are counted from.
    pub(in crate::app) fn grid_shift(&self) -> Hz {
        self.grid.filter(|g| g.center == self.s.center).map_or(0.0, |g| g.center - g.from)
    }

    /// The offset of the tuning step next to `offset`.
    pub(in crate::app) fn on_step(&self, offset: Hz, step: Hz) -> Hz {
        let g = self.grid_shift();
        snap_offset(offset + g, step) - g
    }

    /// The outermost tuning steps in the displayed band. For the engine the edge itself is not in it: a
    /// channel there gives no signal, and a red line that moves all the parts of the window.
    pub(in crate::app) fn steps_in_band(&self, step: Hz) -> (Hz, Hz) {
        let (left, right) = self.display_limits();
        let inside = |edge: Hz, back: Hz| {
            let on = self.on_step(edge, step);
            (if left < on && on < right { on } else { on + back }).clamp((left + 1.0).min(0.0), (right - 1.0).max(0.0))
        };
        let (lo, hi) = (inside(left, step), inside(right, -step));
        (lo.min(hi), hi.max(lo))
    }

    /// The radio is not at the centre that it was asked for: it refused it, or took the nearest that it has. From here
    /// on the app has the centre of the radio, and the channel where the engine has it.
    pub(in crate::app) fn follow_radio(&mut self, snap: &Snapshot) {
        let asked = self.s.center;
        let there = snap.running && snap.center.is_finite() && snap.center > 0.0 && snap.center_done == Some(asked) && self.sent.center == Some(asked);
        if !there || !self.can_retune() || (snap.center - asked).abs() <= 0.5 {
            return;
        }
        let from = asked - self.grid_shift();
        if self.grid_shift() != 0.0 && self.s.zoom > 1.0 {
            // Hardware rounding of a pan step must not move the plot.
            self.view_pan += asked - snap.center;
        }
        let before = (asked, self.s.offset);
        // moved meanwhile: that is from the asked centre
        self.s.offset = if self.sent.offset == Some(self.s.offset) { snap.offset } else { self.s.offset + asked - snap.center };
        self.s.center = snap.center;
        self.kept.follow(before, (self.s.center, self.s.offset));
        self.grid = Some(Grid { center: snap.center, from });
        (self.sent.center, self.sent.offset) = (Some(snap.center), Some(snap.offset));
        self.last_center_send = None;
        // the view stays: the channel did not move
        self.followed_offset = Some(self.s.offset);
    }

    /// True when the source is a radio (its centre frequency can move).
    pub(in crate::app) fn can_retune(&self) -> bool {
        !matches!(self.s.source.kind, SourceType::File | SourceType::TestSignal)
    }

    /// Move the channel by `steps` tuning steps. At the edge of the band a
    /// radio moves its centre, so the wheel can tune on without an end.
    pub(in crate::app) fn tune_steps(&mut self, steps: i32) {
        if steps == 0 {
            return;
        }
        let step = self.s.step().max(1.0);
        let (lo, hi) = self.steps_in_band(step);
        let want = self.on_step(self.s.offset + f64::from(steps) * step, step);
        let kept = want.clamp(lo, hi);
        if want != kept && self.can_retune() {
            self.s.center = (self.s.center + want - kept).max(0.0).round();
            self.followed_offset = None;
        }
        self.s.offset = kept;
    }

    /// Tune to `target` (Hz, absolute), as the frequency readout of the C++
    /// app: inside the band only the channel moves, else the radio centre
    /// goes there. `snap`: round to the tuning step.
    pub(in crate::app) fn tune_to(&mut self, target: Hz, snap: bool) {
        if !target.is_finite() {
            return;
        }
        let band = self.band();
        let center = if self.can_retune() && self.s.center.is_finite() && self.s.center > 0.0 { self.s.center } else { band.center };
        let step = if snap { self.s.step() } else { 0.0 };
        let plan = if self.crop_edges() && !self.in_display(target - center) {
            TunePlan::Center(target)
        } else {
            tune_plan(target, center, band.rate, self.can_retune())
        };
        match plan {
            TunePlan::Offset(o) => {
                let (lo, hi) = self.steps_in_band(step);
                self.s.offset = self.on_step(o, step).clamp(lo, hi);
            }
            TunePlan::Center(c) => {
                self.s.center = snap_offset(c, step).max(1.0);
                self.s.offset = 0.0;
            }
        }
    }

    /// The centre that the screen shows: the centre the user asked for while
    /// the radio goes there, else the centre of the samples.
    pub(in crate::app) fn display_center(&self, data: Band) -> Hz {
        let want = self.s.center;
        let waits = self.snap.center_done != Some(want) && self.last_center_send.is_some_and(|t| t.elapsed() < TUNE_WAIT);
        let going = self.sent.center != Some(want) || waits;
        if self.can_retune() && self.snap.running && going && want.is_finite() && want > 0.0 { want } else { data.center }
    }

    pub(in crate::app) fn crop_edges(&self) -> bool {
        self.s.prefs.middle_80 && self.can_retune()
    }

    /// Offsets from the tuned centre. The driver limits already include the
    /// converter and tune-beside shift. Use all the clean bins up to 80%.
    pub(in crate::app) fn display_limits(&self) -> (Hz, Hz) {
        let rate = self.band().rate;
        if !self.crop_edges() {
            return (-rate / 2.0, rate / 2.0);
        }
        let (a, b) = rusty_air_sdr_engine::valid_span(rate, self.picture().1);
        let (lo, hi) = self.snap.usable
            .filter(|&(l, h)| l.is_finite() && h.is_finite() && l < 0.0 && h > 0.0)
            .map_or((a, b), |(l, h)| (a.max(l), b.min(h)));
        let width = rate * crate::widgets::view::MIDDLE_80;
        if hi - lo <= width {
            return (lo, hi);
        }
        let left = (-width / 2.0).max(lo).min(hi - width);
        (left, left + width)
    }

    pub(in crate::app) fn in_display(&self, offset: Hz) -> bool {
        let (lo, hi) = self.display_limits();
        offset > lo && offset < hi
    }

    pub(super) fn display_fraction(&self) -> f64 {
        self.display_band().rate / self.band().rate
    }

    /// The screen can be off-centre. Keep the dial and the tuning grid
    /// referenced to the radio, even with an asymmetric filter.
    pub(in crate::app) fn view_band(&self, band: Band) -> Band {
        let (lo, hi) = self.display_limits();
        Band { center: band.center + (lo + hi) * 0.5, ..band }
    }

    /// Pan, zoom and tuning are relative to this band. The FFT, history,
    /// signal identification and recording still use the full sample rate.
    pub(in crate::app) fn display_band(&self) -> Band {
        let data = self.band();
        let (lo, hi) = self.display_limits();
        Band { center: self.display_center(data), rate: hi - lo }
    }

    /// A drag moves the radio's centre by `by`, on a screen of `hz_per_px`.
    pub(in crate::app) fn move_radio(&mut self, by: Hz, hz_per_px: f64) {
        if by == 0.0 || !self.can_retune() {
            return;
        }
        let from = self.s.center - self.grid_shift();
        let to = (self.s.center + by).max(0.0).round();
        let moved = to - self.s.center;
        self.s.center = to;
        self.grid = Some(Grid { center: to, from });
        self.keep_channel(moved, hz_per_px);
        self.pending_pan = Some((to, self.s.offset));
        // the view stays where the drag put it, also when the channel leaves it
        self.followed_offset = Some(self.s.offset);
    }

    /// The tuned frequency as the screen shows it, also while the radio still goes to its centre.
    pub(in crate::app) fn shown_channel(&self) -> Hz {
        self.display_band().center + self.s.offset
    }

    /// The band that the spectrum on the screen was made in, and its DC shift: the band of before, between a retune
    /// and the first frame after it.
    pub(in crate::app) fn picture(&self) -> (Band, Hz) {
        let (band, at) = (self.band(), self.snap.picture());
        let center = if band.center == self.snap.center { at.center } else { band.center };
        (Band { center, rate: band.rate }, at.dc_shift)
    }
}
