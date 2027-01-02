// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What the user listens to while a drag of the picture moves the radio: the channel stays on its frequency. At the
//! edge of the band it can stay no longer: there it rests, the edge takes it along, and a line on the picture says so.
//! The frequency that it had when the finger or the button came down is remembered until it is up: when that is in the
//! band again, the channel is there again.

use super::super::RustyAirSdrApp;
use rusty_air_sdr_core::tuning::{INSIDE_FRAC, kept_offset, room_for};
use egui::{Align2, Color32, FontId, Painter, Rect, pos2};
use rusty_air_sdr_core::Hz;

/// False: the other rule. The channel stays at its place on the screen, and tunes through the band.
const KEEP: bool = true;

/// At the edge the channel moves in steps of at most this many points: it rests there for the eye.
const REST_X: f64 = 2.0;
/// The channel has left the edge when it is this many points inside: a slow drag comes to it and goes in turns.
const LEAVE_X: f64 = 12.0;
/// The line stays this long after the finger is up, seconds: it does not blink from one flick to the next.
const HINT_S: f64 = 1.0;
const HINT: [&str; 2] = ["Edge of the band:", "the channel moves along"];
/// The ages of the rows are at the left edge of the waterfall, and the colour bar at the right one: this wide.
const SCALES_X: f32 = 50.0;

/// What the drags of the picture do with the channel.
#[derive(Debug, Default, Clone, Copy)]
pub(in crate::app) struct Kept {
    held: Option<Held>,
    /// The edge of the band has the channel.
    pub edge: bool,
    /// Without a finger the line goes at this time.
    until: f64,
}

/// The channel when the finger or the button came down.
#[derive(Debug, Clone, Copy)]
struct Held {
    freq: Hz,
    offset: Hz,
    /// The centre and the offset after the last move: other ones are from another way to tune.
    last: (Hz, Hz),
}

impl Kept {
    /// Centre movement since this drag first reached a band edge.
    pub(in crate::app) fn travel(&self, center: Hz, offset: Hz) -> Hz {
        self.held.filter(|h| h.last == (center, offset)).map_or(0.0, |h| center - (h.freq - h.offset))
    }

    /// The radio went to another centre than the asked one: `from` (centre, offset) is `to` now. That is no other way
    /// to tune: the frequency of this touch is still remembered.
    pub(super) fn follow(&mut self, from: (Hz, Hz), to: (Hz, Hz)) {
        if let Some(h) = self.held.as_mut().filter(|h| h.last == from) {
            h.last = to;
        }
    }
}

impl RustyAirSdrApp {
    /// The part of the band where a channel can stay, Hz from the centre: where a click still moves only the channel,
    /// and between the filter edges of the radio when it tells them.
    fn room(&self) -> (Hz, Hz) {
        let half = INSIDE_FRAC * self.band().rate;
        let (left, right) = self.display_limits();
        let (lo, hi) = self.snap.usable.unwrap_or((left, right));
        room_for((lo.clamp(left.max(-half), 0.0), hi.clamp(0.0, right.min(half))), self.channel_band())
    }

    /// When the desired view and the channel can still share a capture,
    /// stop the hop at the last centre that keeps the whole channel.
    pub(in crate::app) fn pan_step(&self, target: Hz, room: Hz) -> Hz {
        if room <= 0.0 || self.kept.edge {
            return target;
        }
        let (lo, hi) = self.room();
        let keep = target.clamp(self.s.offset - hi.max(self.s.offset), self.s.offset - lo.min(self.s.offset)).trunc();
        // Once the channel is on the filter edge, another zero-length
        // hop would consume the lead needed to collect the next FFT.
        // Keep at least an eighth of the travel available after a hop.
        if keep != 0.0 && (target - keep).abs() <= room * 0.875 { keep } else { target }
    }

    /// The offset for a drag that moved the radio's centre by `moved`.
    pub(super) fn keep_channel(&mut self, moved: Hz, hz_per_px: f64) {
        if !KEEP {
            return;
        }
        let (center, offset) = (self.s.center - moved, self.s.offset);
        let mut held = self.kept.held.filter(|h| h.last == (center, offset)).unwrap_or(Held { freq: center + offset, offset, last: (0.0, 0.0) });
        let (want, room) = (held.freq - self.s.center, self.room());
        let kept = kept_offset(want, held.offset, room);
        let past = (kept - want).abs() >= 0.01;
        let inside = (room.1.max(held.offset) - want).min(want - room.0.min(held.offset));
        self.kept.edge = past || self.kept.edge && inside < LEAVE_X * hz_per_px;
        self.s.offset = if past {
            // it goes with the edge, from step to step
            let step = crate::format::drag_step(self.s.step(), REST_X * hz_per_px);
            let inside = |o: &Hz| o.abs() <= kept.abs();
            [0.0, -step, step].map(|d| self.on_step(kept + d, step)).into_iter().find(inside).unwrap_or(kept)
        } else {
            kept
        };
        held.last = (self.s.center, self.s.offset);
        self.kept.held = Some(held);
    }

    /// Each frame, before the drags: another touch starts from where the channel is now.
    pub(in crate::app) fn new_touch(&mut self, ctx: &egui::Context) {
        let (now, down, pressed) = ctx.input(|i| (i.time, i.any_touches() || i.pointer.any_down(), i.pointer.any_pressed()));
        let k = &mut self.kept;
        if k.edge && k.held.is_some_and(|h| h.last != (self.s.center, self.s.offset)) {
            k.edge = false;
        }
        if down && k.edge {
            k.until = now + HINT_S;
        } else if now >= k.until {
            k.edge = false;
        } else {
            ctx.request_repaint_after_secs((k.until - now) as f32);
        }
        // the frequency is remembered for this touch only; the last place stays, for the line
        if let Some(h) = k.held.as_mut().filter(|_| pressed || !down) {
            (h.freq, h.offset) = (h.last.0 + h.last.1, h.last.1);
        }
    }

    /// While the edge has the channel (at screen `x`): why it moves.
    pub(super) fn edge_hint(&mut self, painter: &Painter, rect: Rect, x: f32) {
        if !self.kept.edge || rect.height() < 60.0 {
            return;
        }
        // beside the line of the channel, on the side of the band, and not on the scales
        let left = x < rect.center().x;
        let room = rect.shrink2(egui::vec2(SCALES_X, 0.0));
        let (at, align) = if left { ((x + 8.0).max(room.left()), Align2::LEFT_CENTER) } else { ((x - 8.0).min(room.right()), Align2::RIGHT_CENTER) };
        let text = painter.layout_no_wrap(HINT.join("\n"), FontId::proportional(13.0), Color32::WHITE);
        let place = align.anchor_size(pos2(at, rect.center().y), text.size());
        // The marker can cross the middle of the old image while the radio
        // catches up. Keep the hint clear of both scales in that case too.
        let x = place.left().clamp(room.left(), (room.right() - place.width()).max(room.left()));
        let place = place.translate(egui::vec2(x - place.left(), 0.0));
        #[cfg(test)]
        {
            self.geom.hint = Some(place);
        }
        painter.rect_filled(place.expand(4.0), 3.0, Color32::from_black_alpha(190));
        painter.galley(place.min, text, Color32::WHITE);
    }
}
