// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The recordings, the recorder, the voice monitor, the pictures and the history on the phone: they fit the width of
//! the screen, and a recording opens with a finger.

use super::*;
use egui_kittest::kittest::NodeT;

/// The folder of the test with an IQ recording of a long name and an audio recording.
fn recordings(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("rasdr_phone_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("folder");
    std::fs::write(dir.join(IQ), vec![127u8; 200_000]).expect("file");
    std::fs::write(dir.join("rusty_air_sdr_audio_am_7.100MHz_20261017-101500.mp3"), [0u8; 9000]).expect("file");
    dir
}

const IQ: &str = "rusty_air_sdr_fm_98.000MHz_1Msps_20261017-101500.cu8";

/// The app on the phone with the window `id` open and `dir` as the recordings folder.
fn phone_with(id: &'static str, dir: &std::path::Path, size: egui::Vec2) -> Harness<'static, State> {
    let mut app = new_app();
    let saved = serde_json::json!([{ "dir": dir }, {}]).to_string();
    app.panels.iter_mut().find(|p| p.id() == "audio_recorder").expect("the recorder").load(&saved);
    let mut h = harness(app, size);
    h.run();
    h.state_mut().0.open_panel(id);
    h.run();
    h.run();
    h
}

/// What of the window runs off the side of the screen.
fn too_wide(h: &Harness<'static, State>, size: egui::Vec2) -> Vec<String> {
    let all = h.root().children_recursive();
    all.filter(|n| n.accesskit_node().label().is_some_and(|l| !l.is_empty()))
        .map(|n| (n.accesskit_node().label().unwrap_or_default(), n.rect()))
        .filter(|(_, r)| r.is_finite() && r.right() > size.x + 1.0)
        .map(|(l, r)| format!("{l}: {r:?}"))
        .collect()
}

#[test]
fn the_recording_and_data_windows_fit_the_width_of_a_phone() {
    let dir = recordings("width");
    let mut bad = Vec::new();
    for size in [vec2(320.0, 568.0), vec2(360.0, 780.0), PHONE] {
        for id in ["rec_library", "audio_recorder", "audio_voice", "audio_time_machine", "store_gallery", "store_history", "store_sessions"] {
            let h = phone_with(id, &dir, size);
            assert!(h.state().0.mobile.sheets.contains(id), "{id}");
            bad.extend(too_wide(&h, size).into_iter().map(|t| format!("{id} at {}: {t}", size.x)));
        }
    }
    let _ = std::fs::remove_dir_all(dir);
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn a_tap_on_a_recording_shows_its_buttons_and_open_plays_it() {
    let dir = recordings("tap");
    let mut h = phone_with("rec_library", &dir, PHONE);
    assert!(h.query_by_label("Copy path").is_none(), "the buttons come with the tap");
    let row = h.get_by_label_contains(IQ);
    assert!(row.rect().height() >= 44.0 && row.rect().right() <= PHONE.x);
    row.click();
    h.run();
    let open = h.get_by_label("Open").rect();
    assert!(open.height() >= 44.0 && open.right() <= PHONE.x, "{open:?}");
    h.get_by_label("Open").click();
    h.run();
    let app = &h.state().0;
    assert!(app.s.source.file_path.ends_with(IQ), "{}", app.s.source.file_path);
    assert_eq!(app.mobile.tab, PhoneTab::Spectrum);
    assert!(app.mobile.sheets.is_empty(), "the list is not over what the file gives");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_search_without_a_match_says_so_and_clears() {
    let dir = recordings("search");
    let mut h = phone_with("rec_library", &dir, PHONE);
    h.get_by_label("Search the file names and the notes").click();
    h.run();
    h.get_by_label("Search the file names and the notes").type_text("tetra");
    h.run();
    assert!(h.query_by_label("No recording matches the search. 2 are hidden.").is_some());
    h.get_by_label("Clear search").click();
    h.run();
    assert!(h.query_by_label_contains(IQ).is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_frequency_outside_a_file_is_said() {
    let mut h = harness(new_app(), PHONE);
    h.run();
    let app = &mut h.state_mut().0;
    app.s.source.kind = crate::settings::SourceType::File;
    let band = app.band();
    app.toolbar_actions(crate::widgets::toolbar::ToolbarOut { tune: Some(band.center + 0.25 * band.rate), ..Default::default() });
    assert!(crate::notice::current(&app.egui_ctx).is_none(), "inside: no note");
    app.toolbar_actions(crate::widgets::toolbar::ToolbarOut { tune: Some(band.center + 20.0 * band.rate), ..Default::default() });
    let note = crate::notice::current(&app.egui_ctx).expect("a note");
    assert!(note.contains("is not in this file"), "{note}");
}

#[test]
fn a_note_with_a_tag_is_saved_as_it_was_typed() {
    for size in [PHONE, vec2(1400.0, 860.0)] {
        let dir = recordings(if size == PHONE { "note" } else { "note_wide" });
        let mut h = phone_with("rec_library", &dir, size);
        if size == PHONE {
            h.get_by_label_contains(IQ).click();
            h.run();
        }
        let field = format!("Note of {IQ}");
        h.get_by_label(&field).click();
        h.run();
        for c in "hill #pmr north".chars() {
            h.event(Event::Text(c.to_string()));
            h.run();
        }
        h.get_by_label("Search the file names and the notes").click();
        h.run();
        h.run();
        let saved = std::fs::read_to_string(dir.join("notes.json")).expect("the notes are saved");
        assert!(saved.contains("hill #pmr north"), "{size:?}: {saved}");
        assert!(h.query_by_label("#pmr").is_some(), "the tag can be picked");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn the_lessons_of_a_first_start_fit_a_phone() {
    for size in [vec2(320.0, 568.0), vec2(360.0, 780.0), PHONE] {
        let mut h = harness(new_app(), size);
        h.state_mut().0.extras.lessons.open = true;
        h.run();
        h.run();
        assert!(h.query_by_label("Get me listening").is_some());
        let bad = too_wide(&h, size);
        assert!(bad.is_empty(), "{size:?}: {bad:#?}");
    }
}
