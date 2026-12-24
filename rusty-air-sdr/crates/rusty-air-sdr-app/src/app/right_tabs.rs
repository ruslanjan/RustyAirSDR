// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Which tabs of the right panel a mode has, which one is its main tab, and what a tab says while it is empty.
//!
//! What a mode gives is known before any signal (`rusty_air_sdr_modes::outputs`, measured with its test signal), so
//! a mode has no tab that it never fills. Something it was not known to give adds its tab when it comes, and the tab
//! then stays for that mode until the app closes.

use super::Tab;
use crate::app::RustyAirSdrApp;
use crate::widgets::empty::Empty;
use crate::widgets::rx_state::RxState;
use crate::widgets::{aircraft, band_scan};
use rusty_air_sdr_core::ModeId;
use rusty_air_sdr_modes::outputs::{self, Outputs};
use rusty_air_sdr_modes::registry;
use std::collections::HashMap;

/// The outputs each mode has given this session.
#[derive(Default)]
pub(in crate::app) struct SeenOutputs {
    seen: HashMap<&'static str, Outputs>,
}

fn or(a: Outputs, b: Outputs) -> Outputs {
    Outputs {
        decodes: a.decodes || b.decodes,
        calls: a.calls || b.calls,
        text: a.text || b.text,
        images: a.images || b.images,
        tables: a.tables || b.tables,
    }
}

impl SeenOutputs {
    /// What `mode` gives: what it has now (`now`), what it had before this session, and what it is known to give.
    pub(in crate::app) fn tabs(&mut self, mode: ModeId, now: Outputs) -> Outputs {
        let seen = self.seen.entry(mode.0).or_default();
        *seen = or(*seen, now);
        or(*seen, outputs::of(mode))
    }
}

/// The tabs of `mode`, which gives `has`, in their order.
pub(in crate::app) fn shown(mode: ModeId, has: Outputs) -> Vec<Tab> {
    [
        (Tab::Aircraft, aircraft::is_aviation(mode.0)),
        (Tab::BandScan, band_scan::supports(mode.0)),
        (Tab::Calls, has.calls),
        (Tab::Decodes, has.decodes),
        (Tab::Text, has.text),
        (Tab::Images, has.images),
        (Tab::Tables, has.tables),
        (Tab::Reception, true),
        (Tab::Params, true),
    ]
    .into_iter()
    .filter_map(|(t, there)| there.then_some(t))
    .collect()
}

/// The tab that opens when the user picks `mode`: the one with what people pick the mode for.
pub(in crate::app) fn main_tab(mode: ModeId) -> Tab {
    let has = outputs::of(mode);
    let (group, sound) = registry::info(mode).map_or(("", false), |i| (i.group, i.audio));
    if aircraft::is_aviation(mode.0) {
        Tab::Aircraft
    } else if has.calls {
        Tab::Calls
    } else if has.images && (group == "TV" || group.starts_with("Weather Sats") || matches!(mode.0, "sstv" | "weather_fax") || !has.decodes) {
        Tab::Images
    } else if sound && (group == "Broadcast Radio" || !(has.decodes || has.text || has.tables)) {
        // for listening: the bandwidth, the stereo and the station are what one changes
        Tab::Params
    } else if has.text && (has.decodes || !has.tables) && (group == "Amateur - Text Modes" || mode.0 == "navtex") {
        // the words as they come; a decode is there only once a whole line or message is in
        Tab::Text
    } else if has.decodes {
        Tab::Decodes
    } else if has.tables {
        Tab::Tables
    } else if has.text {
        Tab::Text
    } else {
        Tab::Reception
    }
}

impl Tab {
    pub(in crate::app) fn tip(self) -> &'static str {
        match self {
            Tab::Aircraft => "The aircraft heard, in a table and on a map",
            Tab::BandScan => "Step through the channels of the band to find the multiplexes",
            Tab::Calls => "The voice calls: who talks to whom, how long, encrypted or not",
            Tab::Decodes => "One row for each message",
            Tab::Text => "The running text",
            Tab::Images => "The pictures, also while they come in",
            Tab::Tables => "The lists that the mode keeps up to date",
            Tab::Reception => "How good the signal is, and why it decodes well or badly",
            Tab::Params => "The settings of this mode",
        }
    }

    /// What comes in the tab, for its empty state.
    fn what(self, mode: &str) -> String {
        match self {
            Tab::Aircraft => "Each aircraft heard appears here, in the table and on the map.".to_owned(),
            Tab::Calls => format!("Each {mode} call appears here: who talks to whom, for how long, and whether it is encrypted."),
            Tab::Text => format!("The text that {mode} receives runs here."),
            Tab::Images => format!("The pictures that {mode} receives appear here."),
            Tab::Tables => format!("The lists that {mode} builds from the signal appear here."),
            Tab::Params => format!("The settings of {mode} show here once the receiver runs."),
            _ => format!("Each {mode} message appears here, the newest at the top."),
        }
    }
}

impl RustyAirSdrApp {
    /// What `tab` of `mode` says while it is empty.
    pub(in crate::app) fn empty_text(&self, tab: Tab, mode: ModeId) -> Empty {
        // the right panel has the reason and Retry of a stopped plugin above its tabs; Aircraft has a window of its own
        let above = tab != Tab::Aircraft && !self.mobile.on && crate::app::plugin_stop::now(&self.snap).is_some();
        let error = if above { "The reason is above.".to_owned() } else { self.reception_error().unwrap_or_default() };
        let slots = matches!(mode.0, "ft8" | "ft4" | "ft2" | "wspr" | "jt65" | "jt9" | "q65" | "fst4" | "msk144" | "jt4");
        let mode = registry::name(mode);
        let rx = self.rx_state();
        // the phone has the button in the line under its top bar
        let button = !above && !(self.mobile.on && matches!(rx, RxState::Error | RxState::EndOfFile));
        Empty { what: tab.what(mode), rx, button, error, slots, mode, channel: self.band().center + self.s.offset, start: Default::default() }
    }
}
