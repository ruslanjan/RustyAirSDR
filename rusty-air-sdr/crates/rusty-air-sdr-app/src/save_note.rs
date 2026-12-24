// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The line at the top of the window, on the desktop and on the phone, when
//! the app cannot save its own files or found its settings damaged. It stays
//! until the save works or the user closes it.

use crate::colors;
use egui::{Align, Layout, Panel, RichText, Ui, Vec2, vec2};
use rusty_air_sdr_store::saves::{self, Failure};
use std::io::ErrorKind;
use std::time::Duration;

/// The height of a button for a finger (UI_DESIGN P1: at least 44).
const TOUCH_H: f32 = 46.0;

#[derive(Default)]
pub struct SaveNote {
    /// The settings were damaged at the start.
    damaged: Option<String>,
    /// The failure that the user closed.
    closed: String,
}

/// Why the save failed, and what to do.
fn reason(f: &Failure) -> (String, String) {
    let folder = f.path.parent().unwrap_or(&f.path).display();
    match f.kind {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => ("the storage is full".to_owned(), "Free some space".to_owned()),
        // Windows has one error for a file in use, a file that is read-only and a folder without the right
        ErrorKind::PermissionDenied if cfg!(windows) => (
            "Windows refused it: another program may hold the file, or it is read-only".to_owned(),
            format!("Close that program, or allow writing in {folder}"),
        ),
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => ("the app may not write there".to_owned(), format!("Allow writing in {folder}")),
        _ => (f.error.clone(), format!("Check the folder {folder}")),
    }
}

/// What failed, why, and what to do next.
fn text(f: &[Failure], unread: &[Failure]) -> Option<String> {
    // the files with the same reason together
    let mut groups: Vec<((String, String), Vec<&str>)> = Vec::new();
    for x in f {
        let r = reason(x);
        match groups.iter_mut().find(|(g, _)| *g == r) {
            Some((_, what)) => what.push(x.what),
            None => groups.push((r, vec![x.what])),
        }
    }
    let mut t = String::new();
    if !unread.is_empty() {
        let name = |f: &Failure| f.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut what: Vec<String> = unread.iter().map(|f| format!("{} ({})", f.what, name(f))).collect();
        what.sort_unstable();
        what.dedup();
        let mut folders: Vec<String> = unread.iter().map(|f| f.path.parent().unwrap_or(&f.path).display().to_string()).collect();
        folders.sort_unstable();
        folders.dedup();
        let one = &unread[0];
        t += &format!(
            "Cannot be read: {} in {}: {}. Changes to them are not saved in this run, so that nothing is lost. Close the program that uses the file, then start the app again. ",
            what.join(", "),
            folders.join(" and "),
            one.error.trim_end_matches('.')
        );
    }
    let failed = !groups.is_empty();
    for ((why, todo), mut what) in groups {
        what.sort_unstable();
        what.dedup();
        t += &format!("Not saved: {} ({why}). {todo}. ", what.join(", "));
    }
    if failed {
        t += "The app tries again every half minute. Changes that are not saved are lost when it closes.";
    }
    Some(t.trim_end().to_owned()).filter(|t| !t.is_empty())
}

impl SaveNote {
    pub fn new(damaged: Option<String>) -> SaveNote {
        SaveNote { damaged, ..SaveNote::default() }
    }

    /// `touch`: the phone layout.
    pub fn ui(&mut self, ui: &mut Ui, touch: bool) {
        let failures = saves::failures();
        let failed = text(&failures, &saves::unread());
        match &failed {
            // eframe saves only when it draws: draw for the next try, also when the line is closed
            Some(_) => ui.ctx().request_repaint_after(Duration::from_secs(31)),
            // the next failure is a new one
            None => self.closed.clear(),
        }
        let failed = failed.filter(|t| *t != self.closed);
        if failed.is_none() && self.damaged.is_none() {
            return;
        }
        let size = if touch { vec2(88.0, TOUCH_H) } else { vec2(0.0, 0.0) };
        Panel::top("save-note").show(ui, |ui| {
            // beside the text when there is room (also a phone on its side), else under it
            if ui.available_width() >= 600.0 {
                // from the top: centred, the buttons and a long text push each other down
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    ui.set_max_height(size.y.max(20.0));
                    self.buttons(ui, &failed, !failures.is_empty(), size);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| self.lines(ui, &failed));
                });
            } else {
                self.lines(ui, &failed);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.set_max_height(size.y.max(20.0));
                    self.buttons(ui, &failed, !failures.is_empty(), size);
                });
            }
            ui.add_space(2.0);
        });
    }

    fn lines(&self, ui: &mut Ui, failed: &Option<String>) {
        let v = ui.visuals();
        let (attention, error) = (colors::attention(v), colors::error(v));
        for (t, color) in [(&self.damaged, attention), (failed, error)] {
            if let Some(t) = t {
                ui.add(egui::Label::new(RichText::new(t).color(color)).wrap());
            }
        }
    }

    /// From the right: Close, Try again.
    fn buttons(&mut self, ui: &mut Ui, failed: &Option<String>, retry: bool, size: Vec2) {
        let button = |ui: &mut Ui, text: &str, tip: &str| {
            let b = egui::Button::new(text);
            // add_sized keeps the word in the middle of a button that is higher than it
            let r = if size.y > 0.0 { ui.add_sized(size, b) } else { ui.add(b) };
            r.on_hover_text(tip).clicked()
        };
        if button(ui, "Close", "Hide this message") {
            self.damaged = None;
            self.closed = failed.clone().unwrap_or_default();
        }
        if retry && button(ui, "Try again", "Save now") {
            saves::retry();
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_says_what_why_and_what_next() {
        assert_eq!(text(&[], &[]), None);
        let f = |what, kind| Failure { path: "/data/x.json".into(), what, kind, error: "odd error".into() };
        let t = text(&[f("settings", ErrorKind::StorageFull), f("presets", ErrorKind::StorageFull), f("presets", ErrorKind::StorageFull)], &[]).unwrap();
        assert!(t.starts_with("Not saved: presets, settings (the storage is full). Free some space. "), "{t}");
        let t = text(&[f("settings", ErrorKind::StorageFull), f("presets", ErrorKind::PermissionDenied)], &[]).unwrap();
        assert!(t.contains("settings (the storage is full)") && t.contains("presets ("), "{t}");
        assert!(text(&[f("settings", ErrorKind::PermissionDenied)], &[]).unwrap().to_lowercase().contains("allow writing in /data"));
        assert!(text(&[f("settings", ErrorKind::Other)], &[]).unwrap().contains("odd error"));
        let t = text(&[], &[f("presets", ErrorKind::Other), f("memories", ErrorKind::Other)]).unwrap();
        assert!(t.starts_with("Cannot be read: memories (x.json), presets (x.json) in /data: odd error.") && !t.contains("tries again"), "{t}");
    }
}
