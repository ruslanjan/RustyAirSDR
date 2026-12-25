// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The gain of the Airspy and the HydraSDR: the tables of libairspy, and the
//! three stages one by one (LNA, mixer, VGA) as the steps of the R820T2. The
//! own driver and the one on the makers' libraries ([`crate::hydrasdr`])
//! share this: they differ only in the [`GainPort`].

use super::Board;
use rusty_air_sdr_core::{Error, GainStage, Result};

const GAIN_STEPS: usize = 22;
/// libairspy's linearity table (index = 21 - gain step).
const LIN_VGA: [u8; GAIN_STEPS] = [
    13, 12, 11, 11, 11, 11, 11, 10, 10, 10, 10, 10, 10, 10, 10, 10, 9, 8, 7, 6, 5, 4,
];
const LIN_MIXER: [u8; GAIN_STEPS] = [
    12, 12, 11, 9, 8, 7, 6, 6, 5, 0, 0, 1, 0, 0, 2, 2, 1, 1, 1, 1, 0, 0,
];
const LIN_LNA: [u8; GAIN_STEPS] = [
    14, 14, 14, 13, 12, 10, 9, 9, 8, 9, 8, 6, 5, 3, 1, 0, 0, 0, 0, 0, 0, 0,
];
/// libairspy's sensitivity table.
const SENS_VGA: [u8; GAIN_STEPS] = [
    13, 12, 11, 10, 9, 8, 7, 6, 5, 5, 5, 5, 5, 4, 4, 4, 4, 4, 4, 4, 4, 4,
];
const SENS_MIXER: [u8; GAIN_STEPS] = [
    12, 12, 12, 12, 11, 10, 10, 9, 9, 8, 7, 4, 4, 4, 3, 2, 2, 1, 0, 0, 0, 0,
];
const SENS_LNA: [u8; GAIN_STEPS] = [
    14, 14, 14, 14, 14, 14, 14, 14, 14, 13, 12, 12, 9, 9, 8, 7, 6, 5, 3, 2, 1, 0,
];

/// The three stages for a gain step 0..21 (21 = most gain): (lna, mixer, vga).
pub fn stages_for(step: i32, sensitivity: bool) -> (u8, u8, u8) {
    let i = GAIN_STEPS - 1 - step.clamp(0, 21) as usize;
    if sensitivity {
        (SENS_LNA[i], SENS_MIXER[i], SENS_VGA[i])
    } else {
        (LIN_LNA[i], LIN_MIXER[i], LIN_VGA[i])
    }
}

/// The VGA beside the radio's AGC, which rules the LNA and the mixer only.
pub const AUTO_VGA: u8 = 5;

/// Gain of the Airspy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AirspyGain {
    /// The radio's AGC (LNA and mixer), VGA 5.
    Auto,
    /// A step 0..21 of a table.
    Step { step: i32, sensitivity: bool },
    /// The stages by hand. None: the radio's AGC has this stage.
    Stages {
        lna: Option<u8>,
        mixer: Option<u8>,
        vga: u8,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Lna,
    Mixer,
    Vga,
}

impl Stage {
    const ALL: [Stage; 3] = [Stage::Lna, Stage::Mixer, Stage::Vga];

    fn key(self, board: Board) -> String {
        let name = match self {
            Stage::Lna => "lna",
            Stage::Mixer => "mixer",
            Stage::Vga => "vga",
        };
        format!("{}.{name}", board.family())
    }

    pub fn max(self) -> u8 {
        match self {
            Stage::Lna => 14,
            Stage::Mixer | Stage::Vga => 15,
        }
    }
}

/// Where the gain goes: to the radio, or to the maker's library.
pub trait GainPort {
    fn set_value(&mut self, stage: Stage, value: u8) -> Result<()>;
    /// The radio's AGC of the LNA or the mixer (the VGA has none).
    fn set_agc(&mut self, stage: Stage, on: bool) -> Result<()>;
}

/// (lna, mixer, vga); None: the radio's AGC.
type Values = (Option<u8>, Option<u8>, u8);

/// Sends `to`; `now` follows each request that the radio took.
fn send(to: Values, now: &mut Values, port: &mut dyn GainPort) -> Result<()> {
    let (lna, mixer, vga) = to;
    // of a stage that was by hand the old value stays until the new one is set
    let after_agc = |old: Option<u8>, new: Option<u8>| new.and(old.or(new));
    port.set_agc(Stage::Mixer, mixer.is_none())?;
    now.1 = after_agc(now.1, mixer);
    port.set_agc(Stage::Lna, lna.is_none())?;
    now.0 = after_agc(now.0, lna);
    port.set_value(Stage::Vga, vga)?;
    now.2 = vga;
    if let Some(v) = mixer {
        port.set_value(Stage::Mixer, v)?;
        now.1 = mixer;
    }
    if let Some(v) = lna {
        port.set_value(Stage::Lna, v)?;
        now.0 = lna;
    }
    Ok(())
}

impl AirspyGain {
    pub(crate) fn control(self) -> rusty_air_sdr_core::GainControl {
        let value = match self {
            Self::Step { step, .. } => Some(step as f32),
            _ => None,
        };
        rusty_air_sdr_core::GainControl {
            unit: "",
            manual_stages: matches!(self, Self::Stages { .. }),
            ..rusty_air_sdr_core::GainControl::db(0.0, 21.0, 1.0, value)
        }
    }

    /// (lna, mixer, vga); None where the radio's AGC sets the value, which
    /// the radio does not tell.
    pub fn values(self) -> Values {
        match self {
            AirspyGain::Auto => (None, None, AUTO_VGA),
            AirspyGain::Step { step, sensitivity } => {
                let (l, m, v) = stages_for(step, sensitivity);
                (Some(l), Some(m), v)
            }
            AirspyGain::Stages { lna, mixer, vga } => (lna, mixer, vga),
        }
    }

    /// Gives a radio that starts all of this gain.
    pub fn apply(self, port: &mut dyn GainPort) -> Result<()> {
        let mut now = self;
        now.change(self, port)
    }

    /// Gives the radio all of `to`, in the order of libairspy. When a request
    /// fails, `self` is what the radio has then: a stage whose AGC went off
    /// shows the value asked for, never "auto".
    pub fn change(&mut self, to: AirspyGain, port: &mut dyn GainPort) -> Result<()> {
        let mut now = self.values();
        let r = send(to.values(), &mut now, port);
        if r.is_ok() {
            *self = to;
        } else if now != self.values() {
            let (lna, mixer, vga) = now;
            *self = AirspyGain::Stages { lna, mixer, vga };
        }
        r
    }

    /// Sets one stage by its key ("airspy.lna"). The others keep what they
    /// have, and nothing is sent for them: of the AGCs only that of this
    /// stage ends.
    pub fn set_stage(
        &mut self,
        port: &mut dyn GainPort,
        board: Board,
        key: &str,
        value: f32,
    ) -> Result<()> {
        let Some((stage, st)) = Stage::ALL
            .into_iter()
            .zip(self.stages(board))
            .find(|(_, st)| st.key == key)
        else {
            let b = board.label();
            return Err(Error::Unsupported(format!("{b}: gain stage {key}")));
        };
        let x = st.snap(value) as u8;
        if st.auto {
            port.set_agc(stage, false)?;
            // from here by hand, also when the value fails
            *self = self.with(stage, x);
        }
        port.set_value(stage, x)?;
        *self = self.with(stage, x);
        Ok(())
    }

    /// This gain with one stage by hand.
    fn with(self, stage: Stage, x: u8) -> AirspyGain {
        let (mut lna, mut mixer, mut vga) = self.values();
        match stage {
            Stage::Lna => lna = Some(x),
            Stage::Mixer => mixer = Some(x),
            Stage::Vga => vga = x,
        }
        AirspyGain::Stages { lna, mixer, vga }
    }

    /// The stages with the values the radio has, for `Source::gain_stages`.
    pub fn stages(self, board: Board) -> Vec<GainStage> {
        let (lna, mixer, vga) = self.values();
        [("LNA", lna), ("Mixer", mixer), ("VGA", Some(vga))]
            .into_iter()
            .zip(Stage::ALL)
            .map(|((label, value), s)| {
                let max = f32::from(s.max());
                let now = f32::from(value.unwrap_or(0));
                let mut st = GainStage::new(&s.key(board), label, (0.0, max), 1.0, "", now);
                st.auto = value.is_none();
                st
            })
            .collect()
    }

    /// For the status line.
    pub fn text(self) -> String {
        let v = |x: Option<u8>| x.map_or("AGC".to_owned(), |x| x.to_string());
        match self {
            AirspyGain::Auto => "AGC".to_owned(),
            AirspyGain::Step { step, sensitivity } => {
                let table = if sensitivity {
                    "sensitivity"
                } else {
                    "linearity"
                };
                format!("gain {step} ({table})")
            }
            AirspyGain::Stages { lna, mixer, vga } => {
                format!("LNA {} mixer {} VGA {vga}", v(lna), v(mixer))
            }
        }
    }
}
