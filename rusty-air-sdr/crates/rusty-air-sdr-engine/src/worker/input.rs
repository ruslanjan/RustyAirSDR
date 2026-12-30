// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The input of the worker: closing it, retrying it, and starting the
//! receivers again for another one.

use super::*;

/// Own the open handle from the moment the driver returns it. Even a
/// rejected sample rate or a panic during setup must release antenna power.
/// Device arguments can enable either output without a UI command.
pub(super) struct OpenSource(pub(super) Box<dyn Source>);

impl std::ops::Deref for OpenSource {
    type Target = Box<dyn Source>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for OpenSource {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Drop for OpenSource {
    fn drop(&mut self) {
        // A disconnected or faulty driver must not prevent the other
        // switch from being turned off, even while unwinding.
        fn off(label: &str, action: impl FnOnce() -> Result<()>) {
            match catch_unwind(AssertUnwindSafe(action)) {
                Ok(Ok(())) => {}
                Ok(Err(e)) => log::warn!("could not switch off {label} on close: {e}"),
                Err(_) => log::warn!("driver panicked switching off {label} on close"),
            }
        }
        off("antenna power", || {
            if self.0.controls().bias_tee {
                self.0.set_bias_tee(false)?;
            }
            Ok(())
        });
        off("RF amplifier", || {
            if self.0.controls().amp {
                self.0.set_amp(false)?;
            }
            Ok(())
        });
    }
}

impl Worker {
    pub(super) fn close_source(&mut self) {
        self.end_calls();
        self.reopened |= self.source.is_some();
        self.keep_hand_tune();
        self.source = None;
        self.retry_at = None;
        self.pace = None;
        self.clear_mix();
    }
    pub(super) fn retryable(&self) -> bool {
        matches!(
            self.kind,
            SourceKind::RtlTcp { .. } | SourceKind::RtlUsb { .. } | SourceKind::Device { .. }
        )
    }
    pub(super) fn schedule_retry(&mut self) {
        self.retry_at = Some(Instant::now() + self.backoff);
        self.backoff = (self.backoff * 2).min(BACKOFF_MAX);
    }
    /// Another input (`Command::SetSource`): forget all that
    /// was made of the samples of the old one (half messages, filter history,
    /// station names, the spectrum average, the DC and IQ estimates) and keep
    /// what the user set (mode, settings of the mode, offset, second mode).
    /// `rebuild`: build the receiver again too (false when it was just built
    /// for a new rate).
    pub(super) fn forget_input(&mut self, rebuild: bool) {
        if rebuild {
            self.build_pipeline();
        }
        self.status = RxStatus::default();
        self.status_stale = true;
        self.images.clear();
        self.tables.clear();
        self.images_out = Arc::default();
        self.tables_out = Arc::default();
        self.spectrum.reset();
        self.detail.reset();
        self.meter.reset();
        self.dc = DcMean::default();
        self.iq.reset();
        // built again for the new input at the next block
        self.second = None;
        for l in &mut self.listen {
            l.forget();
        }
    }
    /// The spectrum of before is of another band or rate than the one the snapshot now names: no picture until the
    /// next one comes. One that is of this band stays after Stop, to look at.
    pub(super) fn forget_picture(&mut self) {
        self.spec_out.clear();
        self.preview_rbw = None;
        self.spectrum.reset();
        self.detail.reset();
        self.faint = Default::default();
        self.dirty = true;
    }
    /// What the last run or the input of before showed as true now. (The images go when the next input opens.)
    pub(super) fn forget_values(&mut self) {
        self.forget_picture();
        self.meter.reset();
        self.status = RxStatus::default();
        self.status_stale = false;
        self.tables.clear();
        self.tables_out = Arc::default();
    }
    /// `Command::Start`.
    pub(super) fn forget_run(&mut self) {
        self.forget_values();
        // Start is a new try: "Starting", not the failure of before
        self.source_failed = false;
        if self.error.as_deref().is_some_and(|e| e.starts_with("source")) {
            self.error = None;
        }
    }
}
