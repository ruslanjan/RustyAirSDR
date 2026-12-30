// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The panels of the platform package `wide` (rusty-air-sdr-wide); see
//! `docs/PLATFORM_PLAN.md`. Only that package edits this file.
//!
//! * "Wide receivers": more receivers of any mode on the span of the radio
//!   (the channels, their level, quality and decodes).
//! * "Signal identifier": what is this signal; the transponders of a wide
//!   capture.
//! * "Wide search": find the carriers of the span, identify them and give
//!   each one a receiver (whole-span decoding).

use super::{EngineHost, Panel, PanelCtx, PanelGroup};
use egui::Ui;
use rusty_air_sdr_core::{ModeId, Station};
use rusty_air_sdr_modes::registry;
use rusty_air_sdr_wide::auto::{AUTO_ID_BASE, AutoConfig, AutoState};
use rusty_air_sdr_wide::capture::{Capture, CaptureState, Cut, Job, plan_seconds};
use rusty_air_sdr_wide::quality::QualityMeter;
use rusty_air_sdr_wide::sigid::{self, Verdict};
use rusty_air_sdr_wide::transponders::{Transponder, TransponderParams, detect_transponders};
use rusty_air_sdr_wide::{ChannelId, ChannelSpec, ChannelState, Wide, WideConfig};
use std::collections::HashMap;
use std::rc::Rc;

mod identifier;
mod identifier_ui;
#[cfg(test)]
mod identifier_tests;
mod receivers;
mod search;

use identifier::*;
use receivers::*;
use search::*;

pub use search::{follows_grants_only, mode_supports_whole_span};
pub(crate) use search::follows_analogue;

/// The panels of this package, in menu order.
pub fn panels() -> Vec<Box<dyn Panel>> {
    let wide = Rc::new(Wide::spawn(WideConfig::default()));
    vec![
        Box::new(Receivers::new(wide.clone())),
        Box::new(Identifier::new(wide.clone())),
        Box::new(Search::new(wide)),
    ]
}

fn mhz(hz: f64) -> String {
    format!("{:.4}", hz / 1e6)
}

/// The mode picker of the app, with its favourites.
fn mode_picker(ui: &mut Ui, id: &str, mode: &mut ModeId, search: &mut String) {
    crate::widgets::mode_picker::mode_picker(ui, id, mode, search, false);
}
