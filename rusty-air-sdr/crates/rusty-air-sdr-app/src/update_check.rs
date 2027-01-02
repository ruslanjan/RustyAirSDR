// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Menu presentation for the update service.
pub use rusty_air_sdr_updates::running_version;
use rusty_air_sdr_updates::Status;

#[derive(Clone, Default)]
pub struct UpdateCheck(rusty_air_sdr_updates::UpdateCheck);

impl UpdateCheck {
    /// The button in the menu bar. Pressing it checks; once a newer release
    /// is found, pressing it opens the release page. The F-Droid build has
    /// none: F-Droid brings its updates, and an APK from GitHub has another
    /// signature, so Android would not install it over the F-Droid one.
    pub fn button(&self, ui: &mut egui::Ui) {
        if cfg!(feature = "fdroid") {
            return;
        }
        let st = self.0.status();
        let (text, tip) = match &st {
            Status::Idle => (
                "Check for updates".to_owned(),
                format!(
                    "Ask GitHub whether a newer release than {} is out",
                    running_version()
                ),
            ),
            Status::Checking => (
                "Checking for updates…".to_owned(),
                "Asking GitHub for the releases".to_owned(),
            ),
            Status::UpToDate(t) => (
                "Up to date".to_owned(),
                format!("{t} is the newest release. Click to check again."),
            ),
            Status::Available(r) => (
                format!("Update available: {}", r.tag),
                format!(
                    "You run {}; {}{} is out. Click to open its download page.",
                    running_version(),
                    r.tag,
                    if r.prerelease { " (pre-release)" } else { "" }
                ),
            ),
            Status::DevBuild(r) => (
                format!("Latest release: {}", r.tag),
                format!(
                    "This is a development build ({}), not a release. Click to open the download page of {}.",
                    running_version(),
                    r.tag
                ),
            ),
            Status::NoRelease => (
                "No release yet".to_owned(),
                "GitHub has no release with files yet. Click to check again.".to_owned(),
            ),
            Status::Failed(e) => (
                "Update check failed".to_owned(),
                format!("{e}. Click to try again."),
            ),
        };
        let mut rich = egui::RichText::new(text);
        if matches!(st, Status::Available(_)) {
            rich = rich.strong().color(ui.visuals().warn_fg_color);
        }
        let b = ui
            .add_enabled(st != Status::Checking, egui::Button::new(rich).small())
            .on_hover_text(tip);
        if b.clicked() {
            match st {
                Status::Available(r) | Status::DevBuild(r) => {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(r.url))
                }
                _ => {
                    let ctx = ui.ctx().clone();
                    self.0.start(move || ctx.request_repaint());
                }
            }
        }
    }
}
