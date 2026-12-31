// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Fingers on the spectrum and the waterfall (a touch screen):
//! * a tap: the mode listens there (the same as a click);
//! * a drag of the channel marker (the phone layout): the channel moves
//!   (`marker`);
//! * a drag of a handle beside the channel on the spectrum (the phone
//!   layout): an edge of the filter moves (`plot_mouse::edges`);
//! * a drag with one finger elsewhere: the view moves; at the edge of the
//!   band a radio moves its centre frequency, so a drag goes through the
//!   bands;
//! * two fingers: a pinch zooms around the point between the fingers, and
//!   a move of the two fingers moves the view;
//! * a double tap: the whole band;
//! * a long press: the menu (egui makes it a right-click).
//!
//! A mouse does not come here: `plot_mouse` keeps its own rules.

pub(super) mod marker;

use super::RustyAirSdrApp;
use super::central::Axis;
use crate::widgets::spectrum::Band;
use crate::widgets::view::FreqView;
use egui::{PointerButton, Response, Ui};

/// A double tap counts as a touch this long after the last finger went up, seconds.
const TOUCH_MEMORY: f64 = 0.6;

/// The unbounded digital pan and the proposed hardware movement. Start
/// each new capture near the pointer's destination, so the next small
/// moves in *either* direction only move the crop.
pub(super) fn drag_view(view: FreqView, band: Band, dx_hz: f64, max_zoom: f32, travel: f64) -> (FreqView, f64) {
    let mut v = view.clamped(band, max_zoom);
    let room = (band.rate - v.visible(band).rate) * 0.5;
    v.pan += dx_hz;
    // Leave a quarter of the available travel, or up to four recent
    // pointer increments for a fast sweep. Never oscillate at a boundary.
    let reserve = (4.0 * dx_hz.abs()).min(0.35 * room).max(0.25 * room);
    let step = if travel * dx_hz < 0.0 && (v.pan + travel).abs() <= room {
        // Once the original station and this view fit again, recover
        // the station lost at the edge in one move.
        -travel
    } else if dx_hz * v.pan > 0.0 && v.pan.abs() > room - reserve {
        v.pan
    } else {
        0.0
    };
    (v, step)
}

impl RustyAirSdrApp {
    /// A finger was on the screen a moment ago (0: there was none yet).
    pub(super) fn touched_lately(&self, now: f64) -> bool {
        self.mobile.last_touch > 0.0 && now - self.mobile.last_touch < TOUCH_MEMORY
    }

    /// The fingers on a plot. True when a touch gesture used the input of
    /// this frame: the mouse rules of `plot_mouse` must not run then.
    pub(super) fn plot_touch(&mut self, ui: &Ui, resp: &Response, band: Band, axis: Axis, max_zoom: f32) -> bool {
        let (now, touching, multi) = ui.input(|i| (i.time, i.any_touches(), i.multi_touch()));
        if touching {
            self.mobile.last_touch = now;
        }
        let k = axis.hz_per_px();
        if k <= 0.0 {
            return touching;
        }
        if self.edge_touch(ui, resp, band, axis) || self.marker_touch(ui, resp, band, axis) {
            return true;
        }
        let view = FreqView { zoom: self.s.zoom, pan: self.view_pan };
        if let Some(mt) = multi {
            // two fingers: only the plot under the middle of them takes the gesture
            if resp.rect.contains(mt.center_pos) {
                let mut v = view;
                if mt.zoom_delta != 1.0 && mt.zoom_delta.is_finite() {
                    v = v.zoom_at(self.view_band(band), mt.zoom_delta, axis.freq(mt.center_pos.x), max_zoom);
                }
                v = v.panned(band, -f64::from(mt.translation_delta.x) * k, max_zoom);
                self.set_view(v);
            }
            return true;
        }
        if touching && resp.dragged_by(PointerButton::Primary) && !self.identify_tool {
            let v = self.pan_drag(band, resp.drag_delta().x, k, max_zoom);
            self.set_view(v);
            return true;
        }
        let touch_now = touching || self.touched_lately(now);
        if touch_now && !self.s.prefs.double_click_tunes && resp.double_clicked_by(PointerButton::Primary) {
            self.s.zoom = 1.0;
            return true;
        }
        // a tap goes on to the click rule of `plot_mouse`
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_moves_the_view_then_the_radio() {
        let band = Band { center: 100e6, rate: 2.0e6 };
        // zoom 4: the view is 500 kHz wide and can move 750 kHz to each side
        let v = FreqView { zoom: 4.0, pan: 0.0 };
        let (moved, rest) = drag_view(v, band, 100e3, 64.0, 0.0);
        assert!((moved.pan - 100e3).abs() < 1.0 && rest.abs() < 1.0);
        // A long drag recentres in one step, leaving travel in both directions.
        let (moved, rest) = drag_view(v, band, 1.0e6, 64.0, 0.0);
        assert_eq!(moved.pan - rest, 0.0);
        assert_eq!(rest, 1e6);
        // the whole band on the screen: all of the drag is for the radio
        let (moved, rest) = drag_view(FreqView { zoom: 1.0, pan: 0.0 }, band, -300e3, 64.0, 0.0);
        assert_eq!((moved.pan - rest, rest), (0.0, -300e3));
    }
}
