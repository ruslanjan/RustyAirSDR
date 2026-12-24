// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The pages of the TX, Ham and Scan workspace tabs, as in the C++ app: each
//! tab is a whole page under the tab buttons; Ham and Scan have a row of
//! sub-tabs. A page shows the platform panels of its package (they then
//! have no window). A sub-tab whose back end is not in the Rust port yet
//! says so in one line.

use super::RustyAirSdrApp;
use crate::settings::Workspace;
use egui::{RichText, Ui};

/// What a sub-tab shows.
#[derive(Clone, Copy)]
pub(super) enum Show {
    /// A panel (by id), and the part of it (see `Panel::section_ui`).
    Panel(&'static str, Option<&'static str>),
    /// Panels one under the other, each under a heading that opens.
    Stack(&'static [(&'static str, &'static str)]),
}

/// One sub-tab: its name, its hover text and what it shows.
pub(super) type SubTab = (&'static str, &'static str, Show);

/// The sub-tabs of the Scan tab (C++ `scan_view.cpp`).
pub(super) const SCAN_TABS: &[SubTab] = &[
    ("Sweep range", "Sweep a frequency range step by step, until you stop it: traces of the whole range and a list of the channels found", Show::Panel("scan_fastscan", None)),
    (
        "Panorama",
        "A range wider than the radio's sample rate as one live spectrum and waterfall: the radio hops and the steps are stitched",
        Show::Panel("scan_panorama", None),
    ),
    ("Hunt", "Step through a channel list and stop on each active one: lockouts, hit log", Show::Panel("scan_scanner", None)),
    (
        "Channels",
        "The listening set: several channels of the captured band at the same time, with mute, solo and record",
        Show::Panel("scan_channels", None),
    ),
    ("Radios", "The radio that scans, and what each radio family can do", Show::Panel("scan_radios", None)),
    ("Lists", "The channel lists of the hunt", Show::Panel("scan_lists", None)),
    ("Log", "Every hit of the sweep and the hunt", Show::Panel("scan_log", None)),
    (
        "Automate",
        "Do something by itself: watchlists, automation rules, decode triggers and the scheduler (timed jobs that tune the radio)",
        Show::Stack(&[
            ("Watchlists", "scan_watchlists"),
            ("Automation rules", "scan_rules"),
            ("Decode triggers", "scan_triggers"),
            ("Scheduler", "scan_scheduler"),
        ]),
    ),
    (
        "Trunking",
        "Trunking follower: follows the calls that a trunked control channel grants (DMR Tier III, P25, NXDN, TETRA, MPT 1327 ...)",
        Show::Panel("toolbox_trunking", None),
    ),
];

/// The sub-tabs of the Ham tab (C++ `ham_ui.cpp`), then the ham panels
/// that the C++ app has in other places.
pub(super) const HAM_TABS: &[SubTab] = &[
    ("Operate", "Weak-signal operating (FT8, FT4 ...): the decodes, CQ, the auto-sequence, the TX slots", Show::Panel("ham_operate", None)),
    ("Log", "The logbook", Show::Panel("ham_log", None)),
    ("Awards", "DXCC, WAS and the other awards of the logbook", Show::Panel("ham_log", Some("awards"))),
    ("Map", "The map", Show::Panel("geo_map", None)),
    ("Heard", "The stations heard by your own decoders", Show::Panel("ham_heard", None)),
    ("Cluster", "The DX cluster connection and its spots", Show::Panel("ham_spots", None)),
    ("Contest", "Contest mode: exchange, dupes, serials, score, Cabrillo", Show::Panel("ham_contest", None)),
    ("Activate", "POTA, SOTA and WWFF activations", Show::Panel("ham_activate", None)),
    ("Guide", "A guide to the ham pages", Show::Panel("ham_guide", None)),
    ("APRS", "APRS stations and messages", Show::Panel("ham_aprs", None)),
    ("Keyer", "The CW keyer", Show::Panel("ham_keyer", None)),
    ("Antenna", "Antenna design", Show::Panel("ham_antenna", None)),
    ("Repeaters", "Repeaters near you", Show::Panel("ham_repeaters", None)),
    ("Winlink", "Winlink mail", Show::Panel("ham_winlink", None)),
    ("EchoLink", "EchoLink", Show::Panel("ham_echolink", None)),
];

/// The index of the sub-tab named `name` (the first when unknown).
pub(super) fn tab_index(tabs: &[SubTab], name: &str) -> usize {
    // names of before, in saved settings
    let name = match name {
        "Learn" => "Automate",
        "Spots" => "Heard",
        n => n,
    };
    tabs.iter().position(|t| t.0 == name).unwrap_or(0)
}

/// What the ham header of a sub-tab shows: the mode, the band, the station and Arm TX where one operates; the
/// station where the callsign is used; only a transmission that is on or armed where neither matters (the map, the
/// antennas), so the page has the room.
pub(super) fn ham_header(tab: &str) -> &'static str {
    match tab {
        "Operate" | "Contest" => "header",
        "Log" | "Cluster" | "Activate" | "APRS" | "Keyer" | "Winlink" | "EchoLink" => "station",
        _ => "guard",
    }
}

impl RustyAirSdrApp {
    /// The page of the TX, Ham or Scan tab.
    pub(super) fn workspace_page(&mut self, ui: &mut Ui) {
        match self.s.workspace {
            Workspace::Rx => {}
            Workspace::Tx => {
                egui::ScrollArea::vertical().id_salt("tx-page").auto_shrink([false, false]).show(ui, |ui| {
                    self.show(ui, Show::Panel("tx_transmit", None));
                });
            }
            Workspace::Ham => {
                let mut name = std::mem::take(&mut self.s.ham_tab);
                self.sub_tabs(ui, HAM_TABS, &mut name, "ham");
                self.s.ham_tab = name;
            }
            Workspace::Scan => {
                let mut name = std::mem::take(&mut self.s.scan_tab);
                self.sub_tabs(ui, SCAN_TABS, &mut name, "scan");
                self.s.scan_tab = name;
            }
        }
    }

    /// A row of sub-tabs and the page of the selected one.
    fn sub_tabs(&mut self, ui: &mut Ui, tabs: &[SubTab], name: &mut String, salt: &str) {
        let cur = tab_index(tabs, name);
        ui.horizontal_wrapped(|ui| {
            for (i, (n, tip, _)) in tabs.iter().enumerate() {
                if ui.selectable_label(i == cur, *n).on_hover_text(*tip).clicked() {
                    *name = (*n).to_owned();
                }
            }
        });
        ui.separator();
        let cur = tab_index(tabs, name);
        if name.is_empty() {
            *name = tabs[cur].0.to_owned();
        }
        let show = tabs[cur].2;
        // the ham header is under the row of tabs, so that the tabs stay where they are; on the phone it scrolls with
        // the page, which had no room left under it, but Halt TX never scrolls away while something is armed or on
        // the air
        let ham = matches!(self.s.workspace, Workspace::Ham);
        if ham && !self.mobile.on {
            self.ham_header_ui(ui, tabs[cur].0);
        }
        if ham && self.mobile.on {
            self.show(ui, Show::Panel("ham_operate", Some("phone guard")));
        }
        // the Sweep and Panorama pages lay out their own plots to the bottom
        if matches!(show, Show::Panel("scan_fastscan" | "scan_panorama", _)) {
            self.show(ui, show);
            return;
        }
        // as wide without the scroll bar as with it: a page that gets one line longer must not move its buttons
        let width = ui.available_width() - ui.spacing().scroll.allocated_width();
        egui::ScrollArea::vertical().id_salt((salt, "page", cur)).auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(width);
            if ham && self.mobile.on {
                self.ham_header_ui(ui, tabs[cur].0);
            }
            self.show(ui, show);
        });
    }

    fn ham_header_ui(&mut self, ui: &mut Ui, tab: &str) {
        let part = match ham_header(tab) {
            // the guard is above the scrolled page
            "guard" if self.mobile.on => return,
            "station" if self.mobile.on => "phone station",
            "header" if self.mobile.on => "phone header",
            p => p,
        };
        self.show(ui, Show::Panel("ham_operate", Some(part)));
        if part != "guard" {
            ui.separator();
        }
    }

    fn show(&mut self, ui: &mut Ui, show: Show) {
        match show {
            Show::Panel(id, section) => {
                if !self.panel_page(ui, id, section) {
                    ui.label(RichText::new(format!("The panel {id} is not in this build.")).weak());
                }
            }
            Show::Stack(list) => {
                for (title, id) in list {
                    egui::CollapsingHeader::new(*title).id_salt(("stack", *id)).default_open(true).show(ui, |ui| {
                        self.show(ui, Show::Panel(id, None));
                    });
                }
            }
        }
    }
}
