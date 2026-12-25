// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Radio settings in the engine (port of the C++ `converter.h`, "Decimate in
//! RustyAirSDR" of `engine_start.cpp` and the rate choice of the tuner panel):
//! the converter between antenna and radio frequencies, the mirrored
//! spectrum of a high-side LNB, the rate asked of the radio.

use super::*;

impl Worker {
    /// What the next open asks of the source.
    pub(super) fn open_request(&self) -> deps::OpenRequest {
        deps::OpenRequest {
            mode: self.mode,
            rate: self.wanted_rate(),
            radio: self.radio.clone(),
        }
    }

    /// The rate to ask of a radio now (the choice, the mode, the decimation).
    pub(super) fn wanted_rate(&self) -> f64 {
        deps::wanted_rate(
            &self.kind,
            self.mode,
            self.rate_request,
            self.radio.decimation(),
        )
    }

    /// True when the open radio must be opened again to get `wanted_rate`.
    pub(super) fn rate_needs_reopen(&self) -> bool {
        (self.f.rate_follows_mode)(&self.kind)
            && self
                .source
                .as_ref()
                .is_some_and(|_| (self.asked_rate - self.wanted_rate()).abs() > 0.5)
    }

    /// `Command::SetRadioSettings`.
    pub(super) fn set_radio(&mut self, r: RadioSettings) {
        let old = std::mem::replace(&mut self.radio, r);
        if let Some(s) = self.source.as_mut()
            && let Err(e) = s.apply_radio_settings(&self.radio)
        {
            self.error = Some(format!("radio settings: {e}"));
        }
        if old.converter != self.radio.converter {
            // the antenna frequency stays; the radio moves
            let rf = self
                .center
                .unwrap_or_else(|| old.converter.if_to_rf(self.radio_center()));
            self.center = Some(rf);
            if let Some(s) = self.source.as_mut() {
                let conv = &self.radio.converter;
                match dc::tune(s.as_mut(), conv, self.beside.shift, rf) {
                    Ok(used) => self.center = Some(used),
                    Err(e) => self.error = Some(format!("tune: {e}")),
                }
                self.spectrum.reset();
                self.detail.reset();
            }
            self.tune_seq += 1;
            self.tune_receiver();
        }
        if self.rate_needs_reopen() {
            self.close_source();
            self.forget_picture();
        }
    }

    /// `Command::SetSampleRate`.
    pub(super) fn set_rate_request(&mut self, r: Option<f64>) {
        self.rate_request = r.filter(|v| v.is_finite() && *v > 0.0);
        if self.rate_needs_reopen() {
            self.close_source();
            self.forget_picture();
        }
    }

    /// The radio's own frequency (no converter).
    pub(super) fn radio_center(&self) -> Hz {
        match (self.source.as_ref(), self.center) {
            (Some(s), _) => s.center_frequency(),
            (None, Some(c)) => self.radio.converter.rf_to_if(c),
            (None, None) => 0.0,
        }
    }

    /// The part of the band between the filter edges that the source tells
    /// (`SourceControls::usable_hz`), Hz from the centre of the spectrum. The
    /// filter stays at the radio's own centre: a converter can mirror it, and
    /// "tune beside" has the radio below the centre by the shift.
    pub(super) fn usable_now(&self) -> Option<(Hz, Hz)> {
        let (lo, hi) = self.source.as_ref()?.controls().usable_hz?;
        let (lo, hi) = (Hz::from(lo), Hz::from(hi));
        let (lo, hi) = if self.radio.converter.inverts() { (-hi, -lo) } else { (lo, hi) };
        let shift = self.beside.shift;
        let (from, to) = crate::valid_span(self.rate, shift);
        let part = ((lo - shift).max(from), (hi - shift).min(to));
        (part.1 > part.0).then_some(part)
    }

    /// Mirror the block when the converter mirrors the spectrum.
    pub(super) fn unmirror(&self, block: &mut [Complex32]) {
        if self.radio.converter.inverts() {
            for v in block {
                *v = Complex32::new(v.im, v.re);
            }
        }
    }

    /// A note when the radio does not run at the rate asked for.
    pub(super) fn rate_note(&self) -> Option<String> {
        let s = self.source.as_ref()?;
        if !(self.f.rate_follows_mode)(&self.kind) || self.asked_rate <= 0.0 {
            return None;
        }
        let got = s.sample_rate();
        // Auto's source rate is a preference. The channelizer resamples a
        // complete channel even when the radio offers a lower capture rate.
        // Keep the manual mismatch and decimation diagnostics below.
        if self.rate_request.is_none() && self.radio.decimation() == 1 {
            // Same receiver margins as fastscan. The scan crate depends on
            // the engine, so we cannot import its radio profiles here.
            let fraction = match &self.kind {
                SourceKind::Device { driver, .. } if driver == "airspyhf" => Some(0.80),
                SourceKind::RtlUsb { .. } | SourceKind::RtlTcp { .. } => Some(0.75),
                SourceKind::Device { driver, .. } if driver == "rtlsdr" => Some(0.75),
                _ => None,
            };
            if let (Some(frac), Some(info)) = (fraction, self.mode_info())
                && info.bandwidth > 0.0
            {
                let (lo, hi) = info.band();
                let (from, to) = self.usable_now().unwrap_or_else(|| {
                    let edge = got * frac * 0.5;
                    (-edge - self.beside.shift, edge - self.beside.shift)
                });
                if self.offset + lo >= from && self.offset + hi <= to {
                    return None;
                }
                if self.mode == ModeId("fm") {
                    return Some(format!(
                        "The {:.0} kHz FM channel extends beyond the usable {:.1} kHz. Centre the station or choose a higher rate.",
                        info.bandwidth / 1e3,
                        (to - from) / 1e3
                    ));
                }
            }
        }
        if let Some(n) = self.narrow_note(got) {
            return Some(n);
        }
        ((got - self.asked_rate).abs() > 0.5).then(|| {
            let rates = s.sample_rates();
            let offer = if rates.is_empty() {
                String::new()
            } else {
                let list: Vec<String> = rates.iter().map(|r| format!("{:.3}", r / 1e6)).collect();
                format!(" (it offers {} Msps)", list.join(", "))
            };
            format!(
                "this radio runs at {:.3} Msps; {:.3} Msps were asked for{offer}",
                got / 1e6,
                self.asked_rate / 1e6
            )
        })
    }

    /// A note when the mode wants more band than the radio gives (a wideband
    /// mode on an RTL-SDR): the radio runs at the rate it can, and the mode
    /// sees only the middle of its band.
    fn narrow_note(&self, got: f64) -> Option<String> {
        let want = deps::source_rate(self.mode);
        let decim = f64::from(self.radio.decimation().max(1));
        (self.rate_request.is_none() && want > got / decim * 1.05).then(|| {
            format!(
                "{} wants {:.2} Msps; this radio gives {:.2} Msps, so only the middle {:.2} MHz \
                 of its band is received (a wider radio such as a HackRF or Airspy gets all of it)",
                registry::name(self.mode),
                want / 1e6,
                got / 1e6,
                got / decim / 1e6
            )
        })
    }

    /// The kept gain stages to the open radio (after an overall gain).
    pub(super) fn apply_gain_stages(&mut self) {
        if let Some(s) = self.source.as_mut()
            && let Some(e) = apply_gain_stages(s.as_mut(), self.gain, &self.stage_gains)
        {
            self.error = Some(e);
        }
    }

    /// `Command::SetGainStage`: keep one stage and give it to the radio, or
    /// forget it and let the overall gain set that stage again.
    pub(super) fn set_gain_stage(&mut self, key: String, value: Option<f32>) {
        let Some(v) = value else {
            if self.stage_gains.remove(&key).is_some()
                && self.gain.is_some()
                && let Some(s) = self.source.as_mut()
            {
                if let Err(e) = set_gain(s.as_mut(), self.gain) {
                    self.error = Some(format!("gain: {e}"));
                } else if let Some(e) = apply_gain_stages(s.as_mut(), self.gain, &self.stage_gains) {
                    self.error = Some(e);
                }
            }
            return;
        };
        // a radio that has no such stage keeps the value for the one that has
        if let Some(s) = self.source.as_mut()
            && s.gain_stages().iter().any(|g| g.key == key)
            && let Err(e) = s.set_gain_stage(&key, v)
        {
            self.error = Some(format!("gain: {e}"));
            return;
        }
        self.stage_gains.insert(key, v);
    }

    /// The radio fields of the snapshot.
    pub(super) fn radio_snapshot(&self, snap: &mut Snapshot) {
        snap.radio = self.radio.clone();
        snap.gain_control = self.source.as_ref().and_then(|s| s.gain_control());
        snap.gain_request = self.gain_request;
        snap.gain = self.source.as_ref().and_then(|_| snap.gain_control.as_ref().map_or(self.gain, |g| g.value));
        snap.gain_stages = self
            .source
            .as_ref()
            .map(|s| s.gain_stages())
            .unwrap_or_default();
        snap.radio_center = self.radio_center();
        snap.rate_request = self.rate_request;
        snap.auto_rate = deps::wanted_rate(&self.kind, self.mode, None, 1);
        snap.asked_rate = if self.source.is_some() {
            self.asked_rate
        } else {
            self.wanted_rate()
        };
        if let Some(s) = self.source.as_ref() {
            snap.rates = s.sample_rates();
            snap.source_notes = s.notes();
        }
        snap.rate_note = self.rate_note();
    }
}

pub(super) fn tuner_bypassed(kind: &SourceKind, s: &dyn Source) -> bool {
    (matches!(kind, SourceKind::RtlUsb { .. })
        || matches!(kind, SourceKind::Device { driver, .. } if driver == "rtlsdr"))
        && s.gain_control().is_some_and(|c| !c.auto && c.max <= c.min)
}

pub(super) fn set_gain(s: &mut dyn Source, gain: Option<f32>) -> rusty_air_sdr_core::Result<()> {
    if let Some(c) = s.gain_control()
        && (if gain.is_none() { !c.auto } else { c.max <= c.min })
    {
        return Err(Error::Unsupported("this source does not support that gain mode".into()));
    }
    s.set_gain(gain)
}

/// Gives the radio the kept stages that it has, when the gain is set by
/// hand (automatic gain rules all stages). Returns the first error.
pub(super) fn apply_gain_stages(
    s: &mut dyn Source,
    gain: Option<f32>,
    kept: &std::collections::BTreeMap<String, f32>,
) -> Option<String> {
    // A radio opened with individual stages has no overall value either.
    if kept.is_empty() || (gain.is_none() && !s.gain_control().is_some_and(|c| c.manual_stages)) {
        return None;
    }
    let mut error = None;
    for st in s.gain_stages() {
        if let Some(&v) = kept.get(&st.key)
            && let Err(e) = s.set_gain_stage(&st.key, v)
        {
            error.get_or_insert(format!("gain: {e}"));
        }
    }
    error
}
