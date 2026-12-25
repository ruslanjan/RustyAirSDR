// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What the app last told the engine.

mod begun;

pub(super) use begun::Begun;
use rusty_air_sdr_core::{Hz, ModeId, SourceKind, Station};
use crate::settings::{SourceForm, SourceType};
use rusty_air_sdr_engine::{CleanupBank, Snapshot};

/// What the engine was last told, so a setting is sent once per change (`None` = not sent yet).
#[derive(Debug, Default, Clone)]
pub(super) struct Sent {
    pub(super) source: Option<SourceKind>,
    pub(super) mode: Option<ModeId>,
    pub(super) center: Option<Hz>,
    pub(super) offset: Option<Hz>,
    pub(super) gain: Option<Option<f32>>,
    pub(super) gain_pending: Option<Option<f32>>,
    /// The gain stages as the engine has them (`Command::SetGainStage`).
    pub(super) stages: std::collections::BTreeMap<String, f32>,
    pub(super) volume: Option<f32>,
    pub(super) muted: Option<bool>,
    pub(super) audio_device: Option<String>,
    pub(super) fft: Option<usize>,
    /// The part of the band on the screen (`Command::SetSpectrumView`).
    pub(super) view: Option<Option<(f64, f64)>>,
    pub(super) station: Option<Station>,
    pub(super) dc_mode: Option<rusty_air_sdr_engine::DcMode>,
    pub(super) station_search: Option<bool>,
    /// The saved settings of the mode, as the engine has them.
    pub(super) params: Option<std::collections::BTreeMap<String, String>>,
    pub(super) iq_correction: Option<bool>,
    pub(super) bias_tee: Option<bool>,
    pub(super) rf_amp: Option<bool>,
    pub(super) ppm: Option<f64>,
    pub(super) cleanup: Option<CleanupBank>,
    pub(super) radio: Option<rusty_air_sdr_core::RadioSettings>,
    pub(super) rate: Option<Option<f64>>,
    pub(super) second: Option<Option<rusty_air_sdr_engine::SecondSpec>>,
    /// A network server (KiwiSDR, OpenWebRX ...) just opened: it goes to the
    /// saved servers only once samples come from it, so a mistyped address
    /// is not kept.
    pub(super) server: Option<PendingServer>,
    /// Start, until the engine answers.
    pub(super) begun: Option<Begun>,
}

/// Spectrum frames a newly opened server must send before it is saved
/// (half a second).
const SERVER_FRAMES: u64 = 15;

/// A network server waiting for its first samples.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PendingServer {
    driver: String,
    args: String,
    seq: Option<u64>,
    frames: u64,
}

impl PendingServer {
    /// The server in the form, if it is a network radio with an address.
    pub(super) fn of(form: &SourceForm) -> Option<Self> {
        let (driver, args) = (form.device_driver.trim(), form.device_args.trim());
        let network = form.kind == SourceType::Device && !args.is_empty() && crate::widgets::source::is_network(driver);
        network.then(|| PendingServer { driver: driver.to_owned(), args: args.to_owned(), seq: None, frames: 0 })
    }

    /// True once the server has sent [`SERVER_FRAMES`] spectrum frames
    /// without an error. The first snapshot only sets the count's start
    /// (it may still be of the source before).
    pub(super) fn heard(&mut self, snap: &Snapshot) -> bool {
        if !snap.running || snap.error.is_some() {
            self.frames = 0;
        } else if let Some(last) = self.seq.filter(|&s| s != snap.spectrum_seq) {
            // frames the screen did not see count too; a restarted count is one
            self.frames += snap.spectrum_seq.checked_sub(last).filter(|&d| d < 1000).unwrap_or(1);
        }
        self.seq = Some(snap.spectrum_seq);
        self.frames >= SERVER_FRAMES
    }

    /// The form still holds this server (not changed while it opened).
    pub(super) fn is_in(&self, form: &SourceForm) -> bool {
        Self::of(form).is_some_and(|p| p.driver == self.driver && p.args == self.args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(running: bool, seq: u64, error: bool) -> Snapshot {
        Snapshot { running, spectrum_seq: seq, error: error.then(|| "no route".to_owned()), ..Snapshot::default() }
    }

    #[test]
    fn a_server_is_saved_only_once_it_sends_samples() {
        let mut form = SourceForm { kind: SourceType::Device, device_driver: "kiwisdr".into(), device_args: "host=kiwi.example:8073".into(), ..SourceForm::default() };
        let mut p = PendingServer::of(&form).unwrap();
        // the snapshot of the old source keeps nothing going
        assert!(!p.heard(&snap(true, 500, false)));
        // connecting: no frames, then an error
        assert!(!p.heard(&snap(true, 500, false)));
        assert!(!p.heard(&snap(true, 500, true)));
        // samples: a few frames are not enough, half a second is
        assert!(!p.heard(&snap(true, 505, false)));
        assert!(p.heard(&snap(true, 520, false)));
        assert!(p.is_in(&form));
        form.device_args = "host=other".into();
        assert!(!p.is_in(&form));
        // a radio on USB or an empty address is no server
        form.device_driver = "rtlsdr".into();
        assert!(PendingServer::of(&form).is_none());
        form.device_driver = "kiwisdr".into();
        form.device_args = " ".into();
        assert!(PendingServer::of(&form).is_none());
    }
}
