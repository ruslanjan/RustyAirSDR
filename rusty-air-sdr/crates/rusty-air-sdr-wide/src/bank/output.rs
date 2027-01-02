// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;

/// The width a receiver needs clean: its marked band, but at least 80 % of
/// its input rate (many receivers look at more than the marker shows, for
/// example AIS with two channels 50 kHz apart).
pub fn need_bw(info: &ModeInfo) -> f64 {
    info.bandwidth.abs().max(0.8 * info.sample_rate)
}

fn tetra_slot(slot: &str) -> Option<usize> {
    ["1", "2", "3", "4"].iter().position(|&s| slot == s)
}

/// A recorder route unique to a wide channel, slot and transmission.
/// Reusing a slot must never feed a later call from the old pre-roll.
pub fn tetra_stream(id: ChannelId, slot: &str, transmission: u64) -> Option<String> {
    tetra_slot(slot)?;
    Some(format!("wide:tetra:{}:{slot}:{transmission}", id.0))
}

fn announce(c: &mut Chan, d: &mut Decode) -> Option<usize> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);

    // Only the bank assigns recorder routes.
    d.fields.retain(|(k, _)| k != "wide_stream");
    if c.spec.mode.0 != "tetra" || d.mode != c.spec.mode {
        return None;
    }
    let get = |key: &str| d.fields.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
    if get("voice") != Some("on") {
        return None;
    }
    let slot = get("timeslot")?;
    let index = tetra_slot(slot)?;
    let key = tetra_stream(c.id, slot, NEXT.fetch_add(1, Ordering::Relaxed))?;
    c.streams[index] = Some(key.clone());
    d.fields.push(("wide_stream".into(), key));
    Some(index)
}

/// Keep and pass on what one receiver block gave.
pub(super) fn take_output(
    c: &mut Chan,
    o: &mut RxOutput,
    out: Option<&dyn DecodeOut>,
    dropped: &mut u64,
) {
    let label = c.spec.label();
    for d in o.decodes.drain(..) {
        c.decodes += 1;
        c.recent.push_back((d.time, d.summary.clone()));
        while c.recent.len() > RECENT_DECODES {
            c.recent.pop_front();
        }
        let mut d = d
            .field(FIELD_CHANNEL, &label)
            .field(FIELD_FREQ, format!("{:.0}", c.spec.freq_hz));
        let announced = announce(c, &mut d);
        if !out.is_some_and(|o| o.send(d)) {
            if let Some(slot) = announced {
                c.streams[slot] = None;
            }
            *dropped += 1;
        }
    }
    // Use only the per-slot recorder output. The selected speaker track
    // duplicates one slot and must not enter another receiver's main audio.
    if c.spec.mode.0 == "tetra" && let Some(sink) = out {
        for mut a in o.streams.drain(..) {
            if let Some(key) = tetra_slot(&a.stream).and_then(|i| c.streams[i].as_ref()) {
                a.stream.clone_from(key);
                sink.stream(a);
            }
        }
    }
    for t in o.text.drain(..) {
        c.text.push_str(&t.text);
    }
    if c.text.len() > MAX_TEXT {
        let mut cut = c.text.len() - MAX_TEXT;
        while !c.text.is_char_boundary(cut) {
            cut += 1;
        }
        c.text.drain(..cut);
    }
    for t in o.tables.drain(..) {
        if let Some(old) = c.tables.iter_mut().find(|x| x.key == t.key) {
            *old = Arc::new(t);
        } else {
            if c.tables.len() >= MAX_TABLES {
                c.tables.remove(0);
            }
            c.tables.push(Arc::new(t));
        }
    }
    if let Some(img) = o.images.drain(..).rfind(|i| i.is_valid()) {
        c.image = Some(Arc::new(img));
    }
}

/// The bank reports to the output at most this often.
pub(super) const REPORT_EVERY: std::time::Duration = std::time::Duration::from_millis(100);

impl Bank {
    /// Report the best locked channel: at most each [`REPORT_EVERY`], and at
    /// once when a channel locks or no channel stays locked.
    pub(super) fn report(&mut self, s: Option<rusty_air_sdr_engine::SpanStatus>) {
        let Some(out) = self.out.as_deref() else {
            return;
        };
        let now = Instant::now();
        let due = self.last_report.is_none_or(|(t, had)| {
            had != s.is_some() || now.saturating_duration_since(t) >= REPORT_EVERY
        });
        if due {
            self.last_report = Some((now, s.is_some()));
            out.report(s);
        }
    }
}

impl Bank {
    /// Tune beside the DC spike: the radio is tuned `shift` Hz below the
    /// centre, and an edge of the span holds no real signal. Channels there
    /// are out of span.
    pub fn set_dc_shift(&mut self, shift: Hz) {
        let shift = if shift.is_finite() { shift } else { 0.0 };
        if shift != self.dc_shift {
            self.dc_shift = shift;
            self.replan = true;
        }
    }

    /// The part of the span where channels can run (Hz from the centre, low
    /// and high): the valid span (`rusty_air_sdr_engine::valid_span`) less the
    /// edges outside [`USABLE_FRAC`].
    pub fn usable_span(&self) -> (Hz, Hz) {
        usable_span(self.rate, self.dc_shift)
    }

    /// The shift of [`Bank::set_dc_shift`].
    pub fn dc_shift(&self) -> Hz {
        self.dc_shift
    }
}

/// The usable part of a span of `rate` with the tune-beside `shift` (see
/// [`Bank::usable_span`]).
pub fn usable_span(rate: f64, shift: Hz) -> (Hz, Hz) {
    let (lo, hi) = rusty_air_sdr_engine::valid_span(rate, shift);
    let edge = (0.5 - USABLE_FRAC) * rate.max(0.0);
    (lo + edge, hi - edge)
}
