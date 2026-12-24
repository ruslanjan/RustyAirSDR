// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Which sound "Record audio" saves, and the copy on a second output plays,
//! while more than one thing can play. The recorder
//! saves the tuned channel, also while Scan channels play in its place; a
//! second mode that plays is saved instead of the first. Without a line on
//! the screen the user would expect the file to hold what is heard.

use rusty_air_sdr_engine::Snapshot;
use rusty_air_sdr_modes::registry;

/// The hover text of "Record audio".
pub(super) const TIP: &str = "Record the sound of the tuned channel. The channels of Scan > Channels have their own Rec.";

/// Who takes the sound, as the start of the line.
pub(super) const RECORD: &str = "Record audio saves";
pub(super) const COPY: &str = "The copy plays";

/// What `who` takes now; None when only the tuned channel can play.
fn text(s: &Snapshot, who: &str) -> Option<String> {
    if let Some(m) = s.second.spec.filter(|m| m.audio && s.second.active && s.running) {
        return Some(format!("{who} the second mode ({}, {:.5} MHz), which plays now.", registry::name(m.mode), m.freq / 1e6));
    }
    (!s.listen.is_empty()).then(|| {
        let own = if who == RECORD { ": each of those has its own Rec" } else { "" };
        format!("{who} the tuned channel, not the channels of Scan > Channels{own}.")
    })
}

/// The line under the Record audio button and under the switch of the copy.
pub(super) fn line(ui: &mut egui::Ui, s: &Snapshot, who: &str) {
    if let Some(t) = text(s, who) {
        ui.add(egui::Label::new(egui::RichText::new(t).weak()).wrap());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_air_sdr_core::ModeId;
    use rusty_air_sdr_engine::{ListenState, SecondSpec};

    #[test]
    fn says_what_is_saved_when_more_can_play() {
        let mut s = Snapshot { running: true, ..Snapshot::default() };
        assert_eq!(text(&s, RECORD), None);
        s.listen = vec![ListenState::default()];
        assert!(text(&s, RECORD).unwrap().contains("own Rec"));
        assert_eq!(text(&s, COPY).unwrap(), "The copy plays the tuned channel, not the channels of Scan > Channels.");
        s.second.spec = Some(SecondSpec { mode: ModeId("dmr"), freq: 446e6, audio: true });
        assert!(text(&s, RECORD).unwrap().contains("own Rec"), "the second mode does not run");
        s.second.active = true;
        assert!(text(&s, RECORD).unwrap().contains("446.00000 MHz"));
        s.running = false; // a stopped engine leaves the second mode active
        assert!(!text(&s, RECORD).unwrap().contains("plays now"));
    }
}
