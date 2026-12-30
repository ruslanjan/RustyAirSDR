// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The settings of an engine at its start, and where a spectrum frame was made.

use crate::Snapshot;
use rusty_air_sdr_core::{Hz, ModeId, SourceKind};

/// Engine settings at start.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub source: SourceKind,
    pub mode: ModeId,
    pub offset: Hz,
    /// FFT size (as `Command::SetFftSize`; 0 = Auto).
    pub fft_size: usize,
    /// Spectrum frames per second sent to the UI.
    pub spectrum_fps: f32,
    /// Play audio, on `audio_device` (as `Command::SetAudioDevice`; "": default).
    pub audio: bool,
    pub audio_device: String,
    /// Run as fast as possible with no real-time pacing (CLI file decode).
    pub unpaced: bool,
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            source: SourceKind::TestSignal(ModeId("fm")),
            mode: ModeId("fm"),
            offset: 0.0,
            fft_size: 2048,
            spectrum_fps: 25.0,
            audio: true,
            audio_device: String::new(), // opened first: no sound elsewhere before the command
            unpaced: false,
        }
    }
}

/// Where the radio was when a spectrum frame was made.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SpectrumAt {
    /// The centre frequency of the frame.
    pub center: Hz,
    /// `Snapshot::dc_shift` of the frame.
    pub dc_shift: Hz,
}

impl Snapshot {
    /// A short drag preview is interpolated onto the full waterfall grid.
    /// Count its measured bins using the FFT window's noise bandwidth.
    pub fn measured_bins(&self) -> usize {
        let n = self.spectrum.len();
        if self.spectrum_rbw_hz > 0.0 {
            let bins = (self.sample_rate * crate::deps::WINDOW_ENBW_BINS / self.spectrum_rbw_hz).round() as usize;
            if bins > 0 && bins < n {
                return bins;
            }
        }
        n
    }

    /// The centre and the DC shift that `spectrum` and `detail` were made at. They are those of the snapshot, but
    /// for the time between a retune and the first frame after it.
    pub fn picture(&self) -> SpectrumAt {
        self.spectrum_at
            .filter(|a| !self.spectrum.is_empty() && a.center.is_finite() && a.center > 0.0)
            .unwrap_or(SpectrumAt { center: self.center, dc_shift: self.dc_shift })
    }
}
