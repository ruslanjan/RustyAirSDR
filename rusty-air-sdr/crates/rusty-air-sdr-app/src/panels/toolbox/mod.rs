// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! More tool windows of the C++ program: Insights, SSB conversations, the
//! Mode Builder, Plugins, passive radar, SatNOGS transmitters, the nRF24 /
//! ESP32 radio tool and the trunking follower. Each tool has its own file
//! (or folder) here; the back ends are in the crates.

use super::Panel;
use chrono::{DateTime, Utc};

mod esp32;
#[cfg(test)]
mod esp32_tests;
mod esp32_ui;
mod insights;
mod insights_field;
mod modebuilder;
mod modebuilder_form;
mod modebuilder_form_frame;
mod modebuilder_run;
mod modebuilder_signal;
#[cfg(test)]
mod modebuilder_tests;
mod plugins;
mod plugins_ui;
#[cfg(test)]
mod plugins_tests;
mod radar;
#[cfg(test)]
mod radar_tests;
mod satnogs;
#[cfg(test)]
mod satnogs_tests;
mod ssb;
#[cfg(test)]
mod tests;
mod trunking;
#[cfg(test)]
mod trunking_tests;

/// The panels of the tool windows, in menu order.
pub fn panels() -> Vec<Box<dyn Panel>> {
    let dir = rusty_air_sdr_store::default_root();
    vec![
        Box::new(insights::InsightsPanel::new(dir.clone())),
        Box::new(ssb::SsbPanel::new(dir.clone())),
        Box::new(modebuilder::ModeBuilderPanel::new(dir.clone())),
        Box::new(plugins::PluginsPanel::new()),
        Box::new(radar::RadarPanel::new(dir.clone())),
        Box::new(satnogs::SatnogsPanel::new(dir.clone())),
        Box::new(esp32::Esp32Panel::new()),
        Box::new(trunking::TrunkingPanel::new(dir)),
    ]
}

/// The Plugins window on this plugins folder, for the tests of the phone layout.
#[cfg(test)]
pub(crate) fn plugins_panel(user: std::path::PathBuf) -> Box<dyn Panel> {
    Box::new(plugins::PluginsPanel::with_dir(Some(user)))
}

/// The wall clock, Unix seconds.
pub(crate) fn now_unix() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// Unix seconds as "HH:MM" (or "YYYY-MM-DD HH:MM" with the date), UTC.
pub(crate) fn utc_text(t: f64, date: bool) -> String {
    let Some(d) = DateTime::<Utc>::from_timestamp(t as i64, 0) else {
        return "-".into();
    };
    d.format(if date { "%Y-%m-%d %H:%M" } else { "%H:%M" }).to_string()
}
