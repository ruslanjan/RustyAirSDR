// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! A mode of a plugin that failed (docs/PLUGINS.md, section 9). The engine runs on, but this receiver gives nothing
//! more until it is made again. For the user that is an error, as a source that failed is: it goes into the error of
//! the snapshot, so the status bar, the phone's line with Retry and the right panel show it as one.

use super::RustyAirSdrApp;
use egui::Ui;
use rusty_air_sdr_core::RxStatus;
use rusty_air_sdr_engine::Snapshot;
use std::sync::Arc;

/// Why the plugin mode stopped; `None` while it runs, and for each other mode.
pub(crate) fn reason(st: &RxStatus) -> Option<&str> {
    st.text.strip_prefix(rusty_air_sdr_plugin::STOPPED).map(str::trim)
}

/// The reason while the receiver runs: after Stop it is no error any more.
pub(crate) fn now(snap: &Snapshot) -> Option<&str> {
    if snap.running { reason(&snap.receiver_status) } else { None }
}

/// The path to the Plugins window in the layout of now.
pub(super) fn plugins_path(phone: bool) -> &'static str {
    if phone { "More > Tools > Plugins" } else { "Tools > Plugins" }
}

/// The snapshot with the failure of its plugin mode as its error. An error of the source stays.
fn marked(mut snap: Arc<Snapshot>, phone: bool) -> Arc<Snapshot> {
    let Some(why) = now(&snap) else { return snap };
    let name = snap.mode.map_or("The mode", rusty_air_sdr_modes::registry::name);
    let error = format!("{name} stopped: {why}. Retry starts it again; {} shows the plugin.", plugins_path(phone));
    let s = Arc::make_mut(&mut snap);
    s.error.get_or_insert(error);
    // `status` can have the lock of another channel of the span: the state of this receiver is the failure
    s.status = s.receiver_status.clone();
    snap
}

impl RustyAirSdrApp {
    /// Called in each frame, after `poll` and when the layout is known.
    pub(super) fn mark_stopped_plugin(&mut self) {
        self.snap = marked(std::mem::take(&mut self.snap), self.mobile.on);
    }

    /// At the top of the right panel, on every tab: the error with Retry. The phone has the two in the line under its
    /// top bar.
    pub(super) fn stopped_plugin_line(&mut self, ui: &mut Ui) {
        let Some(e) = self.snap.error.clone().filter(|_| !self.mobile.on && now(&self.snap).is_some()) else {
            return;
        };
        crate::widgets::tone::Tone::Error.label(ui, format!("Error: {e}"));
        if ui.button("Retry").clicked() {
            self.stop();
            self.start();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_air_sdr_core::ModeId;

    #[test]
    fn a_stopped_plugin_is_an_error_and_a_running_one_is_not() {
        let mut s = Snapshot { running: true, mode: Some(ModeId("acme")), ..Snapshot::default() };
        s.receiver_status.text = "waiting for a burst".into();
        assert_eq!(marked(Arc::new(s.clone()), false).error, None);
        s.receiver_status.text = "plugin stopped: it panicked at src/lib.rs:7: no table".into();
        let e = marked(Arc::new(s.clone()), false).error.clone().unwrap();
        assert!(e.starts_with("acme stopped: it panicked at src/lib.rs:7: no table. Retry"), "{e}");
        let e = marked(Arc::new(s.clone()), true).error.clone().unwrap();
        assert!(e.contains("; More > Tools > Plugins shows"), "{e}");
        // another channel of the span is locked: this receiver is not
        s.status.locked = true;
        assert!(!marked(Arc::new(s.clone()), false).status.locked);
        // the source is the first cause
        s.error = Some("no such device".into());
        assert_eq!(marked(Arc::new(s.clone()), false).error.as_deref(), Some("no such device"));
        (s.error, s.running) = (None, false);
        assert_eq!(now(&s), None, "after Stop");
        assert_eq!(marked(Arc::new(s), false).error, None);
    }
}
