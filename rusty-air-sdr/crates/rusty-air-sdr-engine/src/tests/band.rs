// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The channel and the captured band (worker/band.rs): no samples of the
//! channel of before after a retune by hand, and silence plus an error for
//! a channel outside the band instead of the signal that aliases there.

use super::*;
use crate::OUT_OF_BAND;

/// Keeps the largest sample size it was given since the last tuning:
/// status text "offset:max:blocks".
struct PeakRx {
    mode: ModeId,
    offset: Hz,
    peak: f32,
    blocks: u64,
}

impl Receiver for PeakRx {
    fn mode(&self) -> ModeId {
        self.mode
    }
    fn process(&mut self, iq: &[Complex32], _out: &mut RxOutput) {
        if iq.is_empty() {
            return;
        }
        self.peak = iq.iter().map(|v| v.norm()).fold(self.peak, f32::max);
        self.blocks += 1;
    }
    fn status(&self) -> RxStatus {
        RxStatus {
            text: format!("{:.0}:{:.4}:{}", self.offset, self.peak, self.blocks),
            ..RxStatus::default()
        }
    }
    fn reset(&mut self) {}
    fn set_tuning(&mut self, _center: Hz, offset: Hz) {
        self.offset = offset;
        self.peak = 0.0;
        self.blocks = 0;
    }
}

fn peak_factories(tone: Hz) -> Factories {
    let (mut f, _) = factories(tone_src(tone), 0, None);
    f.make_receiver = Box::new(|mode| {
        registry::info(mode)?;
        Some(Box::new(PeakRx {
            mode,
            offset: 0.0,
            peak: 0.0,
            blocks: 0,
        }) as Box<dyn Receiver>)
    });
    f
}

/// Waits for `blocks` blocks at `offset`; gives the peak the receiver saw.
fn peak_at(e: &Engine, offset: Hz, blocks: u64) -> (f32, Arc<crate::Snapshot>) {
    let mut peak = f32::NAN;
    let s = wait_for(e, 5.0, |s| {
        let mut it = s.status.text.split(':');
        let (Some(o), Some(p), Some(b)) = (it.next(), it.next(), it.next()) else {
            return false;
        };
        let ok = o.parse::<f64>().ok() == Some(offset.round())
            && b.parse::<u64>().is_ok_and(|b| b >= blocks);
        if ok {
            peak = p.parse().unwrap_or(f32::NAN);
        }
        ok
    });
    (peak, s)
}

#[test]
fn a_retune_by_hand_leaks_nothing_of_the_channel_before() {
    // a tone at +40 kHz, in the channel; then the channel moves 100 kHz away
    let e = Engine::spawn_with(
        cfg(ModeId("nfm"), 40_000.0, true),
        true,
        peak_factories(40_000.0),
    );
    let (peak, _) = peak_at(&e, 40_000.0, 5);
    assert!(peak > 0.9, "the tone in the channel: {peak}");
    assert!(e.send(Command::SetOffset(-60_000.0)));
    let (peak, _) = peak_at(&e, -60_000.0, 5);
    // without the reset about 1.07 (the old tone, still in the filters); with it
    // only the start of the filters on the tone outside the channel, about 0.13
    assert!(
        peak < 0.3,
        "the channel of before leaked into the new one: {peak}"
    );
}

#[test]
fn an_offset_outside_the_band_gives_silence_and_an_error() {
    // +232 kHz at 192 kS/s cuts the same samples as +40 kHz, where the tone is
    let alias = 40_000.0 + RATE;
    let e = Engine::spawn_with(
        cfg(ModeId("nfm"), alias, true),
        true,
        peak_factories(40_000.0),
    );
    let (peak, s) = peak_at(&e, alias, 5);
    assert_eq!(peak, 0.0, "the receiver got the signal that aliases there");
    let err = s.error.as_deref().unwrap_or_default();
    assert!(err.starts_with(OUT_OF_BAND), "{err}");
    // back in the band: the tone, and the error goes
    assert!(e.send(Command::SetOffset(40_000.0)));
    let (peak, _) = peak_at(&e, 40_000.0, 5);
    assert!(peak > 0.9, "{peak}");
    wait_for(&e, 5.0, |s| s.error.is_none());
    // the band is half-open: -rate/2 is in it, +rate/2 (the same samples) is not
    assert!(e.send(Command::SetOffset(-RATE / 2.0)));
    let (_, s) = peak_at(&e, -RATE / 2.0, 3);
    assert!(s.error.is_none(), "{:?}", s.error);
    assert!(e.send(Command::SetOffset(RATE / 2.0)));
    let (peak, s) = peak_at(&e, RATE / 2.0, 3);
    assert_eq!(peak, 0.0);
    let err = s.error.as_deref().unwrap_or_default();
    assert!(err.starts_with(OUT_OF_BAND), "{err}");
}

#[test]
fn a_channel_outside_the_band_is_no_lost_source_after_stop() {
    let e = Engine::spawn_with(cfg(ModeId("nfm"), 40_000.0 + RATE, true), true, peak_factories(40_000.0));
    let s = wait_for(&e, 5.0, |s| s.error.is_some());
    assert!(!s.failed);
    assert!(e.send(Command::Stop));
    let s = wait_for(&e, 5.0, |s| !s.running);
    assert!(s.error.is_some() && !s.failed, "{:?}", s.error);
}
