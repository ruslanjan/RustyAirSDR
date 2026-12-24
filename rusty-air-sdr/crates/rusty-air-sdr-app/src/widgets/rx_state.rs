// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What the receiver does now, in one word that is the same in every place (docs/UI_DESIGN.md, "The state of
//! reception").

use crate::widgets::tone::Tone;
use egui::{Color32, RichText, Ui};
use rusty_air_sdr_engine::Snapshot;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RxState {
    Stopped,
    /// The source is being opened.
    Starting,
    /// No signal of the mode on the tuned channel.
    Searching,
    /// The same, and another channel of the span has one.
    Elsewhere,
    Receiving,
    /// The recording was played to its end.
    EndOfFile,
    /// The source, the radio, the engine or the plugin of the mode failed; the engine may still try to open a source again.
    Error,
}

/// Said beside "Searching" when only another channel of the span is locked.
pub const ELSEWHERE: &str = "another channel is active";

impl RxState {
    /// `failed`: the engine itself has an error.
    pub fn of(snap: &Snapshot, failed: bool) -> RxState {
        // FM broadcast is locked by the pilot of its stereo: a station in mono is received without it
        let mono = snap.mode.is_some_and(|m| m.0 == "fm") && snap.margin.as_ref().is_some_and(|m| !m.below_noise && m.margin_db >= 0.0);
        // first, because the receiver keeps its last lock when the radio is lost
        if failed || snap.failed {
            RxState::Error
        } else if snap.starting {
            // before the lock, which is still that of the last run
            RxState::Starting
        } else if crate::app::plugin_stop::now(snap).is_some() {
            // the source runs, the receiver of the plugin gives nothing more
            RxState::Error
        } else if snap.running && (snap.receiver_status.locked || mono) {
            RxState::Receiving
        } else if snap.finished {
            RxState::EndOfFile
        } else if !snap.running {
            RxState::Stopped
        } else if snap.status.locked {
            RxState::Elsewhere
        } else {
            RxState::Searching
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            RxState::Stopped => "Stopped",
            RxState::Starting => "Starting",
            RxState::Searching | RxState::Elsewhere => "Searching",
            RxState::Receiving => "Receiving",
            RxState::EndOfFile => "End of file",
            RxState::Error => "Error",
        }
    }

    /// The word, with what is beside it, on one line.
    pub fn text(self) -> String {
        if self == RxState::Elsewhere { format!("{}, {ELSEWHERE}", self.word()) } else { self.word().to_owned() }
    }

    /// The word in its colour. What is beside it is under the pointer, and on a finger-sized screen under the word.
    pub fn label(self, ui: &mut Ui) {
        match self {
            RxState::Receiving => {
                ui.colored_label(Color32::from_rgb(110, 200, 120), self.word());
            }
            RxState::Error => {
                ui.colored_label(Tone::Error.color(ui), self.word());
            }
            _ => {
                ui.weak(self.word()).on_hover_text(match self {
                    RxState::Elsewhere => ELSEWHERE,
                    RxState::Starting => "The radio or the file is being opened",
                    RxState::Searching => "No signal of this mode on the channel",
                    _ => "The receiver does not run",
                });
            }
        }
    }

    /// The same on the phone, where nothing hovers.
    pub fn phone_label(self, ui: &mut Ui) {
        if self == RxState::Elsewhere {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.weak(self.word());
                ui.weak(RichText::new(ELSEWHERE).small());
            });
        } else {
            self.label(ui);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_comes_from_the_whole_snapshot() {
        let mut s = Snapshot::default();
        assert_eq!(RxState::of(&s, false), RxState::Stopped);
        s.running = true;
        assert_eq!(RxState::of(&s, false), RxState::Searching);
        s.status.locked = true;
        assert_eq!(RxState::of(&s, false).text(), "Searching, another channel is active");
        s.receiver_status.locked = true;
        assert_eq!(RxState::of(&s, false), RxState::Receiving);
        s.starting = true;
        assert_eq!(RxState::of(&s, false), RxState::Starting, "the lock is of the last run");
        s.starting = false;
        // the radio is unplugged: the last lock stays in the status, the engine tries to open it again
        (s.failed, s.error) = (true, Some("source: no such device".into()));
        assert_eq!(RxState::of(&s, false), RxState::Error);
        // no sound card: the receiver works
        (s.failed, s.error) = (false, Some("audio: no output device".into()));
        assert_eq!(RxState::of(&s, false), RxState::Receiving);
        (s.status.locked, s.receiver_status.locked) = (false, false);
        assert_eq!(RxState::of(&s, false), RxState::Searching);
        // the plugin of the mode failed, another channel of the span is locked
        s.receiver_status.text = "plugin stopped: it panicked".into();
        s.status.locked = true;
        assert_eq!(RxState::of(&s, false), RxState::Error);
        (s.receiver_status.text, s.status.locked) = (String::new(), false);
        // FM in mono
        s.mode = Some(rusty_air_sdr_core::ModeId("fm"));
        s.margin = Some(crate::widgets::margin::tests::m(20.0, false));
        assert_eq!(RxState::of(&s, false), RxState::Receiving);
        s.margin = Some(crate::widgets::margin::tests::m(-20.0, true));
        assert_eq!(RxState::of(&s, false), RxState::Searching);
        (s.error, s.running, s.finished) = (None, false, true);
        assert_eq!(RxState::of(&s, false), RxState::EndOfFile);
        assert_eq!(RxState::of(&s, true), RxState::Error);
    }
}
