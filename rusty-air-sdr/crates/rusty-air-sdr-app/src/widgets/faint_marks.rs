// SPDX-License-Identifier: GPL-3.0-or-later
//! Marks of the signals that the engine's long average finds
//! (`Snapshot::faint`): a faint one (under 3 dB over the noise of its
//! width, which the trace does not show) gets a shaded column and a bar at
//! the foot of the plot, with its level when labels are on; a plain one
//! only a thin bar. The radio's own spur combs are not marked. A note in
//! the top left corner says how many there are and how long the average
//! is. Nothing here needs a pointer: the phone layout shows the same.

use egui::{Align2, Color32, FontId, Painter, Rect, Stroke, pos2, vec2};
use rusty_air_sdr_engine::faint::{FAINT_SECONDS, FaintFinds, FaintSignal};

/// Hover text of the switch in the spectrum settings.
pub const SWITCH_HELP: &str = "Average every sample for about ten seconds and mark the signals that stand out of the noise, also those too faint to see on the trace (blue columns, with their level over the noise in their own width)";

/// Colour of a faint signal.
pub const FAINT_COLOR: Color32 = Color32::from_rgb(80, 200, 255);
/// The narrowest mark, points (a find of one bin stays visible).
const MIN_W: f32 = 4.0;

/// The marks of `finds` in view (`view`: low and high Hz, `center`: the
/// spectrum's centre, `x`: screen x of a frequency).
pub fn paint(painter: &Painter, rect: Rect, view: (f64, f64), center: f64, finds: &FaintFinds, labels: bool, x: &dyn Fn(f64) -> f32) {
    let shown: Vec<&FaintSignal> = finds.signals.iter().filter(|s| !s.spur).collect();
    let font = FontId::proportional(11.0);
    // labels left to right, each only where the one before leaves room
    let mut order = shown.clone();
    order.sort_by(|a, b| a.lo_hz.total_cmp(&b.lo_hz));
    let mut free_x = f32::NEG_INFINITY;
    for s in &order {
        let (lo, hi) = (center + s.lo_hz, center + s.hi_hz);
        if hi < view.0 || lo > view.1 {
            continue;
        }
        let (mut x0, mut x1) = (x(lo).max(rect.left()), x(hi).min(rect.right()));
        if x1 - x0 < MIN_W {
            let c = (x0 + x1) / 2.0;
            (x0, x1) = (c - MIN_W / 2.0, c + MIN_W / 2.0);
        }
        if s.faint {
            painter.rect_filled(Rect::from_x_y_ranges(x0..=x1, rect.top()..=rect.bottom()), 0.0, FAINT_COLOR.gamma_multiply(0.12));
            painter.rect_filled(Rect::from_min_size(pos2(x0, rect.bottom() - 4.0), vec2(x1 - x0, 4.0)), 0.0, FAINT_COLOR);
            let text = format!("{:+.0} dB", s.snr_db);
            let half = 3.3 * text.len() as f32;
            let c = (x0 + x1) / 2.0;
            if labels && c - half > free_x {
                painter.text(pos2(c, rect.bottom() - 6.0), Align2::CENTER_BOTTOM, text, font.clone(), FAINT_COLOR);
                free_x = c + half + 4.0;
            }
        } else {
            painter.line_segment([pos2(x0, rect.bottom() - 1.5), pos2(x1, rect.bottom() - 1.5)], Stroke::new(2.0, FAINT_COLOR.gamma_multiply(0.5)));
        }
    }
    let faint = shown.iter().filter(|s| s.faint).count();
    // top left, under the line of the channel label
    painter.text(rect.left_top() + vec2(6.0, 34.0), Align2::LEFT_TOP, note(faint, shown.len(), finds.seconds), font, FAINT_COLOR.gamma_multiply(0.8));
}

/// "3 faint of 8 signals (10 s)": the corner note.
pub fn note(faint: usize, all: usize, seconds: f64) -> String {
    let s = seconds.min(FAINT_SECONDS).round();
    if all == 0 {
        format!("No faint signals ({s:.0} s average)")
    } else {
        format!("{faint} faint of {all} signals ({s:.0} s average)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_note() {
        assert_eq!(note(0, 0, 3.2), "No faint signals (3 s average)");
        assert_eq!(note(2, 5, 25.0), "2 faint of 5 signals (10 s average)");
    }
}
