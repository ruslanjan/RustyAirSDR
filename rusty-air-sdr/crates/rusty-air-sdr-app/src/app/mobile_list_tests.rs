// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The recordings, the recorder, the voice monitor, the pictures and the history on the phone: they fit the width of
//! the screen, and a recording opens with a finger.

use super::*;
use crate::tour::Anchor;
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
        for id in ["rec_library", "audio_recorder", "audio_voice", "audio_time_machine", "store_gallery", "store_history", "store_sessions", "audio_transcripts"] {
            let h = phone_with(id, &dir, size);
            assert!(h.state().0.mobile.sheets.contains(id), "{id}");
            if id == "audio_transcripts" {
                assert!(h.get_by_label("No, keep it off").rect().height() >= 44.0);
            }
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
        // Android can end the app now, with the keyboard still open
        assert!(rusty_air_sdr_store::saves::wait(std::time::Duration::from_secs(10)));
        assert!(std::fs::read_to_string(dir.join("notes.json")).expect("saved while typed").contains("hill #pmr north"));
        h.get_by_label("Search the file names and the notes").click();
        h.run();
        h.run();
        let saved = std::fs::read_to_string(dir.join("notes.json")).expect("the notes are saved");
        assert!(saved.contains("hill #pmr north"), "{size:?}: {saved}");
        assert!(h.query_by_label("#pmr").is_some(), "the tag can be picked");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The keyboard of a phone covers the lower half of the screen, and egui does not know it.
#[test]
fn the_last_recording_opens_on_the_screen_and_its_note_goes_above_the_keyboard() {
    let dir = recordings("last");
    for i in 0..30 {
        std::fs::write(dir.join(format!("a{i:02}_fm_98.000MHz_1Msps_20261016-1015{i:02}.cu8")), vec![127u8; 2000]).expect("file");
    }
    let mut h = phone_with("rec_library", &dir, PHONE);
    let rows = |h: &Harness<'static, State>| h.get_all_by_label_contains("1Msps_202610").map(|n| (n.rect(), n.accesskit_node().label().unwrap_or_default())).collect::<Vec<_>>();
    h.event(Event::PointerMoved(egui::pos2(190.0, 500.0)));
    for _ in 0..40 {
        h.event(Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -400.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Default::default() });
        h.run();
    }
    let (rect, name) = rows(&h).into_iter().max_by(|a, b| a.0.top().total_cmp(&b.0.top())).expect("rows");
    assert!(rect.bottom() < PHONE.y, "scrolled to the end: {rect:?}");
    let name = name.split(", ").next().unwrap_or_default().to_owned();
    h.get_by_label_contains(&name).click();
    h.run();
    h.run();
    let copy = h.get_by_label("Copy path").rect();
    assert!(copy.bottom() < PHONE.y - 40.0, "{copy:?}");
    let note = |h: &Harness<'static, State>| h.get_by_label(&format!("Note of {name}")).rect();
    assert!(note(&h).bottom() < PHONE.y, "{:?}", note(&h));
    h.get_by_label(&format!("Note of {name}")).click();
    h.run();
    h.run();
    assert!(note(&h).bottom() < 0.5 * PHONE.y, "{:?}", note(&h));
    let _ = std::fs::remove_dir_all(dir);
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

#[test]
fn transcripts_fit_a_phone_after_accepting() {
    let mut bad = Vec::new();
    for size in [vec2(320.0, 568.0), vec2(360.0, 780.0), PHONE] {
        let mut app = new_app();
        let on = |settings: bool| serde_json::json!({ "privacy_accepted": true, "show_settings": settings }).to_string();
        for settings in [false, true] {
            app.panels.iter_mut().find(|p| p.id() == "audio_transcripts").expect("the panel").load(&on(settings));
            let mut h = harness(app, size);
            h.run();
            h.state_mut().0.open_panel("audio_transcripts");
            h.run();
            h.run();
            let small = h.get_by_label(if settings { "Hide settings" } else { "Delete all ..." }).rect();
            assert!(small.height() >= 44.0, "{small:?}");
            for tab in if settings { &["", "Speech model", "Other program", "Subtitles and captions"][..] } else { &[""] } {
                if !tab.is_empty() {
                    h.get_by_label(tab).click();
                    h.run();
                    h.run();
                }
                bad.extend(too_wide(&h, size).into_iter().map(|t| format!("{} {settings} {tab}: {t}", size.x)));
            }
            app = new_app();
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn a_file_of_the_list_that_the_library_opened_is_not_under_the_library() {
    let dir = recordings("over");
    let mut h = phone_with("rec_library", &dir, PHONE);
    assert!(h.state().0.mobile.sheets.contains("rec_library"));
    h.state_mut().0.open_file_list(dir.clone());
    h.run();
    h.run();
    // the file is a row of the Library too, below the list
    let rows: Vec<_> = h.query_all_by_label(IQ).collect();
    rows.last().expect("the file").click();
    h.run();
    h.run();
    assert!(h.state().0.mobile.sheets.is_empty() && h.state().0.mobile.files.is_none());
    assert_eq!(h.state().0.mobile.tab, crate::widgets::phone_bar::PhoneTab::Spectrum);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_new_recording_comes_into_the_open_library() {
    let dir = recordings("new");
    let mut h = phone_with("rec_library", &dir, PHONE);
    let new = "rusty_air_sdr_audio_am_9.500MHz_20261018-101500.mp3";
    assert!(h.query_by_label_contains(new).is_none());
    std::fs::write(dir.join(new), [0u8; 9000]).expect("file");
    // the clock of the tests goes on with each frame
    for _ in 0..90 {
        h.step();
    }
    assert!(h.query_by_label_contains(new).is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn back_closes_what_is_open_then_goes_to_the_spectrum() {
    let mut h = harness(new_app(), PHONE);
    h.run();
    let back = |h: &mut Harness<'static, State>| {
        for pressed in [true, false] {
            h.event(Event::Key { key: egui::Key::BrowserBack, physical_key: None, pressed, repeat: false, modifiers: Default::default() });
        }
        h.run();
    };
    h.state_mut().0.show_phone_tab(PhoneTab::Radio);
    h.state_mut().0.open_panel("audio_transcripts");
    h.run();
    back(&mut h);
    assert!(h.state().0.mobile.sheets.is_empty() && h.state().0.mobile.tab == PhoneTab::Radio, "first the window");
    back(&mut h);
    assert_eq!(h.state().0.mobile.tab, PhoneTab::Spectrum);
    h.state_mut().0.s.workspace = crate::settings::Workspace::Scan;
    h.run();
    back(&mut h);
    assert!(h.state().0.s.workspace == crate::settings::Workspace::Rx && h.state().0.mobile.tab == PhoneTab::More, "a page goes back to the list it came from");
    back(&mut h);
    back(&mut h);
    assert_eq!(h.state().0.mobile.tab, PhoneTab::Spectrum);
    // what lies over the page closes first, one thing for each press
    let app = &mut h.state_mut().0;
    app.show_phone_tab(PhoneTab::Radio);
    app.extras.palette.toggle();
    app.aircraft.popped = true;
    app.tour_start(Some(0));
    h.run();
    let tab = h.state().0.mobile.tab;
    let open = |h: &Harness<'static, State>| (h.state().0.extras.palette.open, h.state().0.tour_state().is_some(), h.state().0.aircraft.popped);
    for left in [(false, true, true), (false, false, true), (false, false, false)] {
        back(&mut h);
        assert_eq!(open(&h), left);
        assert_eq!(h.state().0.mobile.tab, tab);
    }
}

#[test]
fn the_phone_says_that_rewind_starts_again_after_a_lost_radio() {
    let mut app = new_app();
    let at = app.panels.iter().position(|p| p.id() == "audio_time_machine").expect("Rewind");
    app.panels[at] = crate::panels::audio::rewind_came_back(1e4);
    app.snap = Arc::new(Snapshot { running: true, sample_rate: 1e4, ..Snapshot::default() });
    let mut h = harness(app, vec2(320.0, 568.0));
    h.run();
    h.get_by_label("Radio").click();
    h.run();
    let line = h.get_by_label("The radio came back: Rewind starts again.").rect();
    assert!(line.left() >= 0.0 && line.right() <= 320.0, "{line:?}");
}

/// The path of a saved file is longer than a phone is wide; the line of the tables is only on their tab.
#[test]
fn the_line_of_a_saved_file_fits_a_phone_and_its_tab() {
    let text = "Saved 12 calls to /storage/emulated/0/Download/RustyAirSDR/rusty-air-sdr-calls_2.csv";
    let mut h = harness(new_app(), PHONE);
    let app = &mut h.state_mut().0;
    app.s.mode = rusty_air_sdr_core::ModeId("dmr");
    app.mode_picked(false);
    app.calls.message = Some((text.into(), false));
    app.save_message = Some(("Saved 4 tables".into(), false));
    app.show_phone_tab(PhoneTab::Results);
    app.tab = crate::app::right::Tab::Tables;
    h.step();
    assert!(h.query_by_label("Saved 4 tables").is_some());
    h.state_mut().0.tab = crate::app::right::Tab::Calls;
    h.run();
    assert!(h.query_by_label("Saved 4 tables").is_none() && h.state().0.save_message.is_none());
    let line = h.get_by_label(text).rect();
    assert!(line.right() <= PHONE.x, "{line:?}");
}

/// Each step of a tour opens the tab of its part; before, "First steps" did nothing on a phone.
#[test]
fn a_guided_tour_goes_through_the_tabs_of_the_phone() {
    for (which, tabs) in [
        (Some(0), vec![PhoneTab::Radio, PhoneTab::Modes, PhoneTab::Radio, PhoneTab::Radio]),
        (Some(3), vec![PhoneTab::More, PhoneTab::More, PhoneTab::Spectrum]),
    ] {
        let mut h = harness(new_app(), PHONE);
        h.state_mut().0.show_phone_tab(PhoneTab::More);
        h.run();
        h.state_mut().0.tour_start(which);
        for (i, tab) in tabs.iter().enumerate() {
            h.run();
            let app = &h.state().0;
            assert_eq!((app.tour_state(), app.mobile.tab), (Some((which, Some(i))), *tab), "{which:?} step {i}");
            let next = h.get_by_label(if i + 1 == tabs.len() { "Finish" } else { "Next" });
            assert!(next.rect().height() >= 44.0 && next.rect().right() <= PHONE.x, "{:?}", next.rect());
            next.click();
        }
        h.run();
        assert_eq!(h.state().0.tour_state(), None);
    }
    // on small screens too, each step of every tour has its part on the page, above the tabs
    for size in [vec2(320.0, 640.0), vec2(800.0, 390.0), vec2(360.0, 700.0), PHONE] {
        for which in [None, Some(0), Some(1), Some(2), Some(3)] {
            let mut h = harness(new_app(), size);
            h.state_mut().0.tour_start(which);
            let n = crate::tour::steps_of(which).iter().filter(|s| s.anchor != Anchor::Receivers).count();
            for i in 1..=n {
                h.run();
                assert!(h.query_by_label(&format!("{i} / {n}")).is_some(), "{which:?} at {size}: step {i} of {n}");
                let part = crate::tour::anchors(&h.ctx).get(crate::tour::wanted(&h.ctx).unwrap()).unwrap();
                let tabs = h.get_by_label("Results").rect();
                assert!(part.is_positive() && part.top() >= 0.0 && part.bottom() <= tabs.top() + 1.0, "{which:?} at {size}, step {i}: {part:?}");
                if let Some(Anchor::View | Anchor::Help) = crate::tour::wanted(&h.ctx) {
                    let name = if crate::tour::wanted(&h.ctx) == Some(Anchor::View) { "View" } else { "Help" };
                    let whole = |m: egui::Rect| part.intersect(m).width() >= 0.9 * m.width() && part.intersect(m).height() >= 20.0;
                    assert!(h.query_all_by_label(name).any(|m| whole(m.rect())), "{which:?} at {size}: no {name} in {part:?}");
                }
                h.get_by_label(if i == n { "Finish" } else { "Next" }).click();
            }
            h.run();
            assert_eq!(h.state().0.tour_state(), None);
        }
    }
    // the user goes to another tab: the tour ends and does not pull them back
    let mut h = harness(new_app(), PHONE);
    h.state_mut().0.tour_start(Some(0));
    h.run();
    h.state_mut().0.show_phone_tab(PhoneTab::More);
    h.run();
    assert_eq!((h.state().0.tour_state(), h.state().0.mobile.tab), (None, PhoneTab::More));
}

#[test]
fn whole_span_tetra_call_has_touch_sized_replay() {
    use crate::widgets::calls::desk::{Clip, Tape};
    use rusty_air_sdr_core::Decode;
    let mut app = new_app();
    app.show_tab(Some("calls:tetra"));
    app.panels.retain(|p| p.id() != "audio_recorder");
    let wide = || Decode::new(ModeId("tetra"), "wide").field("call_id", 7)
        .field("timeslot", 3).field("wide_freq_hz", 393127000);
    app.calls.push(&[
        wide().field("voice", "on").field("wide_stream", "wide:tetra:4:3:2"),
        wide().field("duration_s", "3.0"),
    ]);
    let desk = app.calls.desk.clone().unwrap();
    desk.lock().attached = true;
    let clip = Clip { rate: 8000, pcm: Arc::new(vec![800; 24000]) };
    desk.lock().tapes.insert(1, Tape { clip: Some(clip), secs: 3.0, ..Default::default() });
    let mut h = harness(app, PHONE);
    h.run_steps(5);
    let play = h.get_by_label("Play");
    assert!(play.rect().height() >= 44.0 && play.rect().right() <= PHONE.x);
    let graph = h.get_by_label("Timeline");
    assert!(graph.rect().height() >= 44.0);
    graph.click();
    h.run_steps(4);
    let lane = h.get_by_label_contains("Timeline call");
    assert!(lane.rect().height() >= 44.0 && lane.rect().right() <= PHONE.x);
    lane.click();
    h.run_steps(4);
    h.get_by_label("Play");
    h.get_by_label("Back to the calls").click();
    h.run_steps(4);
    h.get_by_label_contains("Timeline call");
    h.get_by_label("Timeline").click();
    h.run_steps(4);
    h.get_by_label("Play");
}

#[test]
fn tetra_timeline_on_desktop_selects_replay_and_pages() {
    use crate::widgets::calls::desk::{Clip, Tape};
    use rusty_air_sdr_core::Decode;
    for size in [vec2(1024.,700.),vec2(1400.,860.)] {
        let mut app = new_app();
        app.show_tab(Some("calls:tetra"));
        app.panels.retain(|p| p.id() != "audio_recorder");
        if size.x == 1024. { app.s.theme = Theme::Light; }
        let desk = app.calls.desk.clone().unwrap();
        desk.lock().attached = true;
        for i in 1..=9 {
            let mut d = Decode::new(ModeId("tetra"), "end").field("call_id", i)
                .field("timeslot", 3).field("duration_s", "3.0");
            d.time -= std::time::Duration::from_secs(10-i);
            app.calls.push(&[d]);
        }
        let clip = Clip { rate: 8000, pcm: Arc::new(vec![800; 24000]) };
        desk.lock().tapes.insert(9, Tape { clip: Some(clip), secs: 3.0, ..Default::default() });
        let mut h = harness(app, size);
        h.run_steps(5);
        h.get_by_label("Timeline").click();
        h.run_steps(4);
        let lane = h.get_by_label_contains("TS 3  ·  Replay");
        assert!(lane.rect().right() <= size.x);
        lane.click();
        h.run_steps(4);
        assert_eq!(h.state().0.calls.selected, Some(9));
        h.get_by_label("Play");
        h.get_by_label("Next").click();
        h.run_steps(4);
        assert_eq!(h.state().0.calls.selected, Some(1));
    }
}
