// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What an empty tab says: what comes there, why there is nothing now, and what to do about it.

use super::rx_state::{ELSEWHERE, RxState};
use crate::format::format_freq;
use egui::Ui;
use rusty_air_sdr_core::Hz;
use std::cell::Cell;

/// The text of an empty tab.
pub struct Empty {
    /// "Each ship and message appears here."
    pub what: String,
    pub rx: RxState,
    /// What failed, with [`RxState::Error`].
    pub error: String,
    /// The mode decodes at the end of a time slot, not as the signal comes.
    pub slots: bool,
    pub mode: &'static str,
    /// The frequency of the channel.
    pub channel: Hz,
    /// False: the button to start is somewhere else on the screen.
    pub button: bool,
    /// Set by a click on Start.
    pub start: Cell<bool>,
}

impl Empty {
    #[cfg(test)]
    pub fn test() -> Empty {
        Empty { what: "Each message appears here.".into(), rx: RxState::Stopped, error: String::new(), slots: false, button: true, mode: "AIS", channel: 162e6, start: Cell::default() }
    }

    /// Why the tab is empty now, and what the user can do.
    pub fn why(&self) -> String {
        let on = format!("No {} signal on {}", self.mode, format_freq(self.channel));
        match self.rx {
            RxState::Stopped => "The receiver is stopped.".to_owned(),
            RxState::Starting => "The receiver is starting. A radio can take a few seconds to open.".to_owned(),
            RxState::EndOfFile => "The recording was played to its end.".to_owned(),
            RxState::Error => format!("It cannot receive now. {}", self.error),
            RxState::Searching | RxState::Elsewhere if self.slots => format!(
                "{} decodes at the end of each time slot, so the first messages take up to a slot or two. The clock of the computer must be right to a second.",
                self.mode
            ),
            RxState::Searching => format!("{on} yet. Tune to a signal on the spectrum; Identify says what a signal is."),
            RxState::Elsewhere => format!("{on} yet, but {ELSEWHERE}. Tune to a signal on the spectrum; Identify says what a signal is."),
            RxState::Receiving => "A signal is there, nothing has come yet.".to_owned(),
        }
    }

    pub fn show(&self, ui: &mut Ui) {
        ui.add_space(8.0);
        ui.add(egui::Label::new(&self.what).wrap());
        self.show_why(ui);
    }

    /// Only why nothing comes and the button, above something that is not empty.
    pub fn show_why(&self, ui: &mut Ui) {
        ui.add(egui::Label::new(egui::RichText::new(self.why()).weak()).wrap());
        let button = match self.rx {
            RxState::Stopped => "Start the receiver",
            RxState::EndOfFile => "Play again",
            RxState::Error => "Retry",
            _ => return,
        };
        if self.button && ui.button(button).clicked() {
            self.start.set(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_why() {
        let e = |rx| Empty { rx, channel: 162e6, ..Empty::test() };
        assert!(e(RxState::Stopped).why().contains("stopped"));
        let s = e(RxState::Elsewhere).why();
        assert!(s.contains("No AIS signal on 162.0000 MHz yet, but another channel is active."), "{s}");
        assert!(!e(RxState::Receiving).why().contains("No AIS"));
        // the real reason, not advice to tune a radio that is not there
        let s = Empty { error: "The radio is used by another program".into(), ..e(RxState::Error) }.why();
        assert!(s.contains("used by another program") && !s.contains("Tune"), "{s}");
        // a slot mode is silent for 15 s with a good signal
        let s = Empty { slots: true, ..e(RxState::Searching) }.why();
        assert!(s.contains("time slot") && !s.contains("No AIS"), "{s}");
    }
}
