// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What the user does to one entry of the list: off, on, a mode by hand.

use super::*;

impl Auto {
    /// Switch an entry off or on.
    pub fn set_enabled(&mut self, id: u32, on: bool, bank: &mut Bank) {
        let Some(e) = self.entries.iter_mut().find(|e| e.id == id) else {
            return;
        };
        if !on {
            if let AutoState::Running(c) = e.state {
                bank.remove(c);
            }
            e.state = AutoState::Off;
            e.path = None;
            e.buf = Vec::new();
            // else it keeps one of the MAX_IDENT places for good
            e.job = None;
        } else if e.state == AutoState::Off {
            e.state = AutoState::Identifying;
            e.tries = 0;
        }
    }

    /// Give an entry a mode by hand (None: identify it again).
    pub fn set_mode(&mut self, id: u32, mode: Option<ModeId>, bank: &mut Bank) {
        let Some(e) = self.entries.iter_mut().find(|e| e.id == id) else {
            return;
        };
        if let AutoState::Running(c) = e.state {
            bank.remove(c);
        }
        e.manual = mode.is_some();
        e.dial = None;
        e.mode = mode;
        e.tries = 0;
        e.path = None;
        e.buf = Vec::new();
        e.job = None;
        e.state = AutoState::Identifying;
        if mode.is_some() {
            e.identity = "set by hand".into();
        } else if let Some(c) = self.finder.carriers().iter().find(|c| c.id == id) {
            // the name found before is the one the user doubts
            let abs = self.center + c.hz;
            self.learned.retain(|k| (k.0 - abs).abs() > LEARNED_NEAR);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const RATE: f64 = 250e3;
    const CENTER: f64 = 440e6;

    /// A search that follows one carrier at +50 kHz.
    fn one_carrier() -> (Auto, Bank, u32) {
        let (mut auto, mut bank) = (Auto::new(AutoConfig::default()), Bank::new());
        let mut seed = 1u32;
        let x: Vec<Complex32> = (0..RATE as usize)
            .map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let n = (seed >> 16) as f32 / 65_536.0 - 0.5;
                Complex32::from_polar(0.3, (TAU * (50e3 * i as f64 / RATE).fract()) as f32) + Complex32::new(n, -n) * 0.01
            })
            .collect();
        for b in x.chunks(16_384) {
            auto.process(b, CENTER, RATE, &mut bank);
        }
        let id = auto.entries()[0].id;
        (auto, bank, id)
    }

    /// An identification that never ends.
    fn give_job(auto: &mut Auto) -> std::sync::mpsc::Sender<sigid::IdResult> {
        let (tx, rx) = std::sync::mpsc::channel();
        auto.entries[0].job = Some(rx);
        tx
    }

    #[test]
    fn an_entry_switched_off_or_set_by_hand_gives_its_identification_up() {
        let (mut auto, mut bank, id) = one_carrier();
        let _t = give_job(&mut auto);
        auto.set_enabled(id, false, &mut bank);
        assert!(auto.entries[0].job.is_none());
        let _t = give_job(&mut auto);
        auto.set_mode(id, Some(ModeId("pocsag")), &mut bank);
        assert!(auto.entries[0].job.is_none());
    }

    #[test]
    fn identify_again_forgets_the_name_found_before() {
        let (mut auto, mut bank, id) = one_carrier();
        auto.learned = vec![(CENTER + 50e3, ModeId("pocsag")), (CENTER - 50e3, ModeId("aprs"))];
        auto.set_mode(id, None, &mut bank);
        assert_eq!(auto.learned, [(CENTER - 50e3, ModeId("aprs"))]);
        assert_eq!(auto.entries()[0].state, AutoState::Identifying);
    }
}
