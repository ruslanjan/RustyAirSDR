// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The sound of the receiver: the DRA sound of the chosen audio service (cdr::sound) while it comes; otherwise, in the hybrid modes,
//! the analogue FM programme in the middle. Out at 48 kHz stereo.

use super::*;

/// Concealed frames in a row (about 1.3 s at 24 kHz) after which the analogue programme plays again.
const DIGITAL_GONE: u32 = 30;

pub(super) const SERVICES: [&str; 8] = ["1", "2", "3", "4", "5", "6", "7", "8"];

impl CdrReceiver {
    /// The service whose sound plays: the n-th service with audio, in the order the multiplex lists them.
    pub(super) fn chosen_service(&self) -> Option<u16> {
        self.svc_order.iter().copied().filter(|id| self.svc.get(id).is_some_and(|s| s.audio)).nth(self.service_pick)
    }

    fn follow_service(&mut self, id: u16) -> bool {
        if !self.digital_on || self.chosen_service() != Some(id) {
            return false;
        }
        if self.playing_id != Some(id) {
            self.playing_id = Some(id);
            self.sound.restart();
        }
        true
    }

    /// The audio units of one logical frame of service `id`.
    /// `damaged[i]`: unit i lies in an LDPC code word that failed, so it is concealed.
    pub(super) fn sound_units(&mut self, id: u16, units: &[AudioUnit], damaged: &[bool]) {
        if self.follow_service(id) {
            self.sound.units(units, damaged);
        }
    }

    /// The data of service `id` in a logical frame was lost.
    pub(super) fn sound_lost(&mut self, id: u16) {
        if self.follow_service(id) {
            self.sound.lost();
        }
    }

    /// What the DRA sound did so far.
    pub fn sound_stats(&self) -> &crate::cdr::sound::SoundStats {
        &self.sound.stats
    }

    pub(super) fn digital_playing(&self) -> bool {
        self.digital_on && self.sound.started() && self.sound.bad_run() < DIGITAL_GONE
    }

    /// Hands the sound made since the last call to `out`.
    pub(super) fn sound_output(&mut self, out: &mut RxOutput) {
        let digital = self.digital_playing();
        if digital != self.digital_was {
            self.digital_was = digital;
            self.out_log.push(match (digital, self.playing_id) {
                (true, Some(id)) => format!("CDR: digital sound of service {id:04X} ({})", self.sound.stats.text()),
                _ => "CDR: no digital sound".into(),
            });
        }
        let dig = self.sound.take();
        if digital {
            push_audio(out, crate::cdr::sound::OUT_RATE, 2, &dig);
        } else if !self.pcm.is_empty() {
            let st: Vec<f32> = self.pcm.iter().flat_map(|&v| [v, v]).collect();
            push_audio(out, 48_000, 2, &st);
        }
        self.pcm.clear();
    }

    pub(super) fn sound_status(&self) -> String {
        match self.playing_id {
            Some(id) if self.digital_playing() => format!(", sound: service {id:04X}, {}", self.sound.stats.text()),
            _ => String::new(),
        }
    }

    pub(super) fn sound_params(&self) -> Vec<Param> {
        vec![
            Param::choice(
                "service",
                "Audio service (in the order of the multiplex)",
                SERVICES[self.service_pick.min(SERVICES.len() - 1)],
                &SERVICES,
            ),
            Param::bool("digital", "Digital audio (DRA)", self.digital_on),
        ]
    }

    /// Sets "service" or "digital"; false for another key.
    pub(super) fn set_sound_param(&mut self, key: &str, value: &str) -> Result<bool> {
        match key {
            "service" => {
                Param::choice("service", "", "1", &SERVICES).kind.check(value)?;
                self.service_pick = SERVICES.iter().position(|s| *s == value).unwrap_or(0);
            }
            "digital" => {
                Param::bool("digital", "", true).kind.check(value)?;
                self.digital_on = value == "true";
            }
            _ => return Ok(false),
        }
        self.playing_id = None;
        self.sound.restart();
        Ok(true)
    }
}
