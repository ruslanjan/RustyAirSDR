// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The line about damaged settings on the phone (`crate::save_note`).

use super::*;
use crate::receivers::Receivers;
use crate::settings_file::SettingsFile;

#[test]
fn the_phone_says_that_the_settings_were_damaged() {
    let mut store = SettingsFile::default();
    store.note = Some("The saved settings were damaged. The settings from the last good start are used.".into());
    let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
    let mut rx = Receivers::new(&cc, Options { no_engine: true, store: Some(store), ..Options::default() });
    let mut frame = eframe::Frame::_new_kittest();
    let mut h = Harness::builder().with_size(PHONE).with_max_steps(60).with_accessibility_check(false).build_ui(move |ui| rx.ui(ui, &mut frame));
    h.run();
    let line = h.get_by_label_contains("settings were damaged").rect();
    assert!(line.right() <= PHONE.x && line.top() < 60.0, "{line:?}");
    // the lessons of a first start can have a Close button too
    let close = h.get_all_by_label("Close").min_by(|a, b| a.rect().top().total_cmp(&b.rect().top())).unwrap();
    assert!(close.rect().height() >= 44.0, "{:?}", close.rect());
    close.click();
    h.run();
    assert!(h.query_by_label_contains("settings were damaged").is_none());
}
