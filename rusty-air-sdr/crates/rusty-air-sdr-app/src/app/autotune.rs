// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! One press, one fresh channel capture. Only the UI can apply a result.

use super::RustyAirSdrApp;
use crate::widgets::{
    act_button,
    spectrum::{TunePlan, tune_plan},
};
use crossbeam_channel::{Sender, bounded};
use rusty_air_sdr_core::{Complex32, Param};
use rusty_air_sdr_engine::{Tap, TapCtx, TapEvent, TapId, TapMask, Tuning};
use rusty_air_sdr_tools::{
    Job,
    autotune::{self, Fit},
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(4);

struct Capture {
    tuning: Tuning,
    started: bool,
    remaining: usize,
    blocks: Sender<Arc<[Complex32]>>,
    cancelled: Arc<AtomicBool>,
}

impl Tap for Capture {
    fn name(&self) -> &str {
        "Auto tune"
    }

    fn wants(&self) -> TapMask {
        if self.cancelled.load(Ordering::Relaxed) {
            TapMask::NONE
        } else if self.remaining == 0 {
            TapMask::STATE
        } else {
            TapMask::STATE | TapMask::CHANNEL_IQ
        }
    }

    fn event(&mut self, event: &TapEvent<'_>, ctx: &mut TapCtx) {
        match event {
            TapEvent::Started if !self.started => self.started = true,
            TapEvent::Tuned(t) if **t == self.tuning => {}
            TapEvent::ChannelIq { samples, tuning } if **tuning == self.tuning => {
                if self.remaining > 0 && !samples.is_empty() {
                    if self.blocks.try_send(ctx.share(samples)).is_err() {
                        self.cancelled.store(true, Ordering::Relaxed);
                    }
                    self.remaining = self.remaining.saturating_sub(samples.len());
                }
            }
            // Including another Started (source reopened at the same frequency).
            _ => self.cancelled.store(true, Ordering::Relaxed),
        }
    }
}

pub(super) struct Measurement {
    tap: TapId,
    job: Job<Option<Fit>>,
    cancelled: Arc<AtomicBool>,
    start: Instant,
    shown: bool,
    tuning: Tuning,
    requested: (f64, Option<f64>, f64),
    params: Vec<Param>,
    saved: Option<BTreeMap<String, String>>,
}

impl Measurement {
    pub(super) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl RustyAirSdrApp {
    fn auto_channel(&self) -> Tuning {
        Tuning {
            mode: self.s.mode,
            center: self.snap.center,
            offset: self.s.offset,
            source_rate: self.snap.sample_rate,
            channel_rate: autotune::RATE as f64,
            dc_shift: self.snap.dc_shift,
        }
    }

    fn unavailable(&self) -> Option<&'static str> {
        if !self.snap.running || self.snap.failed || self.stop_asked || !self.engine.is_ok() {
            Some("Start reception to use Auto tune.")
        } else if self.snap.starting
            || self.snap.mode != Some(self.s.mode)
            || self.snap.offset != self.s.offset
            || self.snap.sample_rate <= 0.0
            || self.snap.params.is_empty()
        {
            Some("Wait for the channel to open.")
        } else {
            None
        }
    }

    pub(super) fn auto_tune_button(&mut self, ui: &mut egui::Ui) -> Option<&'static str> {
        if self.snap.mode == Some(self.s.mode)
            && self
                .snap
                .params
                .iter()
                .any(|p| p.key == "detector" && p.value == "CW")
        {
            return None;
        }
        if let Some(pending) = &mut self.auto_tune {
            pending.shown = true;
            act_button(ui, "Tuning…", false, "Measuring this channel");
            return None;
        }
        let why = self.unavailable();
        if act_button(ui, "Auto tune", why.is_none(), why.unwrap_or_default())
            .on_hover_text("Fine-tune and fit the filter once. For LSB or USB, wait for speech.")
            .clicked()
        {
            if !self.start_auto_tune() {
                crate::notice::show(ui.ctx(), "Auto tune could not start. Try again.");
            }
            ui.ctx().request_repaint();
        }
        why
    }

    fn start_auto_tune(&mut self) -> bool {
        let tuning = self.auto_channel();
        let Some(count) = autotune::samples(tuning.mode) else {
            return false;
        };
        let (blocks, rx) = bounded(128);
        let cancelled = Arc::<AtomicBool>::default();
        let capture = Capture {
            tuning,
            started: false,
            remaining: count,
            blocks,
            cancelled: cancelled.clone(),
        };
        let Some(tap) = self.engine.add_tap(Box::new(capture)) else {
            return false;
        };
        let start = Instant::now();
        let job = Job::spawn("auto-tune", move || {
            let mut iq = Vec::with_capacity(count);
            while iq.len() < count {
                let block = rx.recv_deadline(start + TIMEOUT).ok()?;
                iq.extend_from_slice(&block[..block.len().min(count - iq.len())]);
            }
            autotune::measure(tuning.mode, &iq)
        });
        self.auto_tune = Some(Measurement {
            tap,
            job,
            cancelled,
            start,
            shown: true,
            tuning,
            requested: (self.s.center, self.s.sample_rate, self.s.ppm),
            params: self.snap.params.clone(),
            saved: self.s.params.get(self.s.mode.0).cloned(),
        });
        true
    }

    // After all controls have run, including manual changes later in the
    // same frame. Leaving the spectrum also cancels the request.
    pub(super) fn finish_auto_tune(&mut self, ctx: &egui::Context) {
        let Some(mut m) = self.auto_tune.take() else {
            return;
        };
        let message = if !m.shown || self.background {
            "Auto tune cancelled.".to_owned()
        } else if self.unavailable().is_some()
            || m.cancelled.load(Ordering::Relaxed)
            || m.tuning != self.auto_channel()
            || m.requested != (self.s.center, self.s.sample_rate, self.s.ppm)
            || m.params != self.snap.params
            || m.saved.as_ref() != self.s.params.get(self.s.mode.0)
        {
            "Auto tune cancelled. The channel changed.".to_owned()
        } else if m.start.elapsed() >= TIMEOUT {
            "Auto tune timed out. Check reception.".to_owned()
        } else {
            match m.job.poll() {
                Some(Ok(Some(fit))) => self.apply_fit(fit),
                Some(Ok(None)) => "No clear signal. Try Auto tune during speech.".to_owned(),
                Some(Err(_)) => "Auto tune failed. Try again.".to_owned(),
                None => {
                    m.shown = false;
                    self.auto_tune = Some(m);
                    ctx.request_repaint_after(Duration::from_millis(80));
                    return;
                }
            }
        };
        m.cancel();
        self.engine.remove_tap(m.tap);
        crate::notice::show(ctx, message);
        ctx.request_repaint();
    }

    fn apply_fit(&mut self, fit: Fit) -> String {
        let band = self.band();
        let offset = self.s.offset + fit.correction_hz;
        let target = band.center + offset;
        let (lo, hi) = self.auto_channel().valid_span();
        if target < 0.0
            || !(lo..=hi).contains(&offset)
            || !matches!(
                tune_plan(target, band.center, band.rate, self.can_retune()),
                TunePlan::Offset(_)
            )
        {
            return "Auto tune stopped at the band edge.".into();
        }
        self.tune_to_in_band(target, false, band);
        let delta = fit.correction_hz;
        if fit.carrier_only {
            return format!("Carrier {delta:+} Hz. Too little modulation to fit the filter.");
        }
        if matches!(self.s.mode.0, "usb" | "lsb") {
            self.set_param("high_cut_hz".into(), fit.filter_hz.to_string());
            format!("Tuned {delta:+} Hz. High cut {} Hz.", fit.filter_hz)
        } else {
            let width = fit.filter_hz / 1000.0;
            self.set_param("bandwidth_khz".into(), width.to_string());
            format!("Tuned {delta:+} Hz. Bandwidth {width} kHz.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_air_sdr_core::ModeId;

    #[test]
    fn source_restart_invalidates_even_a_complete_capture() {
        let (blocks, _rx) = bounded(1);
        let tuning = Tuning {
            mode: ModeId("usb"),
            center: 14_200_000.0,
            offset: 123.0,
            source_rate: 768_000.0,
            channel_rate: 48_000.0,
            dc_shift: 0.0,
        };
        let mut tap = Capture {
            tuning,
            started: false,
            remaining: 1,
            blocks,
            cancelled: Arc::default(),
        };
        let mut ctx = TapCtx::default();
        tap.event(&TapEvent::Started, &mut ctx);
        tap.event(&TapEvent::Tuned(&tuning), &mut ctx);
        tap.event(
            &TapEvent::ChannelIq {
                samples: &[Complex32::default()],
                tuning: &tuning,
            },
            &mut ctx,
        );
        assert_eq!(tap.wants(), TapMask::STATE);
        tap.event(&TapEvent::Started, &mut ctx);
        assert!(tap.cancelled.load(Ordering::Relaxed));
        assert_eq!(tap.wants(), TapMask::NONE);
    }
}
