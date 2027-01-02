// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The "Whole span" and "Follow calls" switches above the spectrum (the C++
//! `wideDecode` and `wideFollow`). The switches are settings; the "Wide
//! search" panel (`panels::wide`) reads them each frame and does the
//! work.

use super::RustyAirSdrApp;
use crate::panels::wide::{follows_analogue, follows_grants_only, mode_supports_whole_span};
use egui::Ui;
use rusty_air_sdr_scan::trunkfollow::is_trunk_mode;

impl RustyAirSdrApp {
    /// The two switches, in the header of the spectrum.
    pub(super) fn whole_span_buttons(&mut self, ui: &mut Ui) {
        let ok = mode_supports_whole_span(self.s.mode);
        let off_text =
            "This mode has one wide channel. Whole span is for modes with narrow channels.";
        // each switch on its own (no child scope), so that the wrapped
        // header of the phone layout wraps them as the other buttons
        let toggle = |ui: &mut Ui, on: &mut bool, text: &str, tip: &str| {
            let r = ui.add_enabled(ok, egui::Button::selectable(*on, text)).on_hover_text(tip).on_disabled_hover_text(off_text);
            if r.clicked() {
                *on = !*on;
            }
            r.clicked()
        };
        let text = if self.s.whole_span { "Whole span: on" } else { "Whole span" };
        if toggle(
            ui,
            &mut self.s.whole_span,
            text,
            "Decode every signal in the span in this mode, not only the tuned one (the Wide search window shows the list). \
             Monitor all signals (every carrier found, identified and decoded) goes off: one or the other.",
        ) {
            if !self.s.whole_span && !follows_grants_only(self.s.mode) {
                // Follow calls needs the receivers of Whole span (a control channel's grants do not)
                self.s.follow_calls = false;
            }
            self.whole_span_wins();
        }
        if self.mode_reports_calls() {
            let text = if self.s.follow_calls { "Follow calls: on" } else { "Follow calls" };
            // a trunked mode follows its control channel's grants: it does not need Whole span
            let r = ui
                .add_enabled(ok || follows_grants_only(self.s.mode), egui::Button::selectable(self.s.follow_calls, text))
                .on_hover_text(if follows_analogue(self.s.mode) {
                    "Listen for activity across the capture. Stay through short pauses, then move to the strongest active channel. Noise and data can trigger a move. Sideband tuning is approximate."
                } else if self.s.mode.0 == "nxdn" {
                    "Whole span looks for clear NXDN calls across the spectrum. When a control channel announces calls, follow its grants instead. Turn off Whole span to follow only grants from the tuned channel."
                } else {
                    "Go to each voice call and stay until it ends. On a control channel that grants the calls \
                     (P25, NXDN, DMR Tier III, TETRA, MPT 1327, EDACS, LTR) the receiver stays on it and each \
                     call is followed from its grant, with a retune for a call outside the capture (a radio, not a \
                     recording). Channel numbers without a frequency are learnt while listening (DMR, NXDN). \
                     On DMR Capacity Plus it goes to the carrier that has the call."
                })
                .on_disabled_hover_text(off_text);
            if r.clicked() {
                self.s.follow_calls = !self.s.follow_calls;
                // the receivers of Whole span hear the voice channels (Capacity Plus, and learning channels)
                if self.s.follow_calls && ok {
                    self.s.whole_span = true;
                    self.whole_span_wins();
                }
            }
        }
        // the search of the Wide search window runs in the background, whatever the mode is
        if self.search_on {
            let mut on = true;
            if ui
                .toggle_value(&mut on, "Monitoring all: stop")
                .on_hover_text(
                    "Monitor continuously: every carrier of the span is found, identified and decoded in the background, \
                     whatever the mode is (its decodes are in the list). Click to stop. \
                     The Wide search window shows the carriers.",
                )
                .clicked()
            {
                self.identify_all = Some(false);
            }
        }
    }

    /// Analogue receivers estimate activity. A sideband receiver in CW mode
    /// has no voice calls. Trunked modes can also follow channel grants.
    fn mode_reports_calls(&self) -> bool {
        if matches!(self.s.mode.0, "usb" | "lsb") {
            return self.snap.mode != Some(self.s.mode)
                || self.extras.edges.detector(self.s.mode, &self.snap.params) != Some("CW");
        }
        follows_analogue(self.s.mode) || self.s.mode.0 == "dmr" || is_trunk_mode(self.s.mode.0)
    }

    /// "Monitor all signals continuously": every carrier is identified and decoded in
    /// the mode found. Whole span (every carrier decoded in this mode) would
    /// give each carrier this mode before it is identified, so it goes off:
    /// the user chooses one or the other.
    pub(super) fn start_identify_all(&mut self) {
        self.identify_all = Some(true);
        self.search_on = true;
        self.s.whole_span = false;
        if !follows_grants_only(self.s.mode) {
            self.s.follow_calls = false;
        }
    }

    /// Whole span went on: it decodes every carrier in this mode, so Monitor all stops.
    fn whole_span_wins(&mut self) {
        if self.s.whole_span && self.search_on {
            self.identify_all = Some(false);
            self.search_on = false;
        }
    }

    /// Do not retune while the switch is hidden or a filter edge is moving.
    pub(super) fn follow_calls_here(&self) -> bool {
        self.s.follow_calls && self.mode_reports_calls() && self.extras.edges.dragged().is_none()
    }
}

