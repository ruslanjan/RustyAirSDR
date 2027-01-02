// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The Plugins window and the messages about plugins in the phone layout.

use super::*;
use crate::widgets::phone_bar::TOUCH_H;

/// The phone with the Plugins sheet on a folder with a good and a broken plugin.
fn sheet(name: &str, size: egui::Vec2) -> (std::path::PathBuf, Harness<'static, State>) {
    let user = std::env::temp_dir().join(format!("rusty-air-sdr-phone-plugins-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&user);
    for (id, abi) in [("good", "abi = 1\n"), ("broken", "")] {
        std::fs::create_dir_all(user.join(id)).unwrap();
        let text = format!("{abi}id = \"{id}\"\nname = \"The {id} one\"\n[[signature]]\nname = \"S\"\nmodulation = \"fsk2\"\n");
        std::fs::write(user.join(id).join("plugin.toml"), text).unwrap();
    }
    let mut app = new_app();
    let at = app.panels.iter().position(|p| p.id() == "toolbox_plugins").unwrap();
    app.panels[at] = crate::panels::toolbox::plugins_panel(user.clone());
    app.mobile.sheets.insert("toolbox_plugins".into());
    let mut h = harness(app, size);
    h.run();
    assert!(h.state().0.mobile.on);
    (user, h)
}

#[test]
fn the_plugins_sheet_fits_a_finger_and_a_narrow_screen() {
    let (user, mut h) = sheet("fit", vec2(390.0, 800.0));
    for label in ["Install from a folder…", "Open plugins folder", "Refresh", "Safe mode: load no plugins", "How to make a plugin", "Load good at the start", "Delete…"] {
        for n in h.query_all_by_label(label) {
            let r = n.rect();
            assert!(r.height() >= TOUCH_H - 2.0, "{label}: {r:?}");
            assert!(r.left() >= 0.0 && r.right() <= 390.0, "{label}: {r:?}");
        }
        assert!(h.query_all_by_label(label).count() > 0, "{label}");
    }
    // the broken one is first
    let y = |h: &Harness<'static, State>, text: &str| h.get_by_label_contains(text).rect().top();
    assert!(y(&h, "not used: abi is missing") < y(&h, "new: it loads at the next start"));
    // disable: the state and the file follow
    // A long Windows plugin path can wrap and push the checkbox below the sheet.
    h.get_by_label("Load good at the start").scroll_to_me();
    h.run();
    h.get_by_label("Load good at the start").click();
    h.run();
    assert!(h.query_by_label("not loaded (disabled)").is_some());
    assert!(rusty_air_sdr_plugin::State::load(&user).is_disabled("good"));
    let _ = std::fs::remove_dir_all(user);
}

#[test]
fn delete_names_the_plugin_and_asks_first() {
    let (user, mut h) = sheet("delete", vec2(390.0, 1200.0));
    let last = |h: &Harness<'static, State>| h.query_all_by_label("Delete…").count();
    assert_eq!(last(&h), 2);
    h.query_all_by_label("Delete…").last().unwrap().click();
    h.run();
    assert!(h.query_by_label("Delete The good one?").is_some());
    h.get_by_label("Cancel").click();
    h.run();
    assert!(user.join("good").is_dir() && last(&h) == 2);
    h.query_all_by_label("Delete…").last().unwrap().click();
    h.run();
    h.get_by_label("Delete").click();
    h.run();
    assert!(!user.join("good").exists() && user.join("broken").is_dir());
    assert!(h.query_by_label("Deleted The good one.").is_some());
    let _ = std::fs::remove_dir_all(user);
}

#[test]
fn the_plugins_sheet_scrolls_on_a_low_screen() {
    let (user, mut h) = sheet("low", vec2(844.0, 390.0));
    assert!(h.get_by_label("Install from a folder…").rect().bottom() < 200.0);
    let row = h.get_by_label_contains("new: it loads").rect().top();
    h.hover_at(pos2(400.0, 220.0));
    h.event(Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -150.0), phase: TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Default::default() });
    h.run();
    let moved = h.get_by_label_contains("new: it loads").rect().top();
    assert!(moved < row - 100.0, "the whole content scrolls: {row} -> {moved}");
    let _ = std::fs::remove_dir_all(user);
}

#[test]
fn a_stopped_plugin_mode_is_an_error_with_retry() {
    for size in [PHONE, vec2(1400.0, 840.0)] {
        let mut app = new_app();
        let mut snap = Snapshot { running: true, mode: Some(ModeId("fm")), ..Default::default() };
        snap.receiver_status.text = "plugin stopped: it panicked at src/lib.rs:7: no table".to_owned() + &" of the beacon".repeat(20);
        // another channel of the span is locked
        snap.status.locked = true;
        app.snap = Arc::new(snap);
        app.mobile.tab = PhoneTab::Results;
        let mut h = harness(app, size);
        h.run();
        assert!(h.query_all_by_label("Error").count() > 0, "{size:?}");
        assert!(h.query_all_by_label_contains("no table").count() > 0, "{size:?}");
        assert_eq!(h.query_all_by_label("Retry").count(), 1, "{size:?}");
        if size != PHONE {
            // the status bar has one line of it, the right panel all of it
            let mut heights: Vec<f32> = h.query_all_by_label_contains("no table").map(|n| n.rect()).filter(|r| r.width() > 100.0).map(|r| r.height()).collect();
            heights.sort_by(f32::total_cmp);
            assert!(heights[0] < 24.0 && heights.last().is_some_and(|h| *h > 60.0), "{heights:?}");
        }
        for text in ["searching", "Looking for a signal", "Receiving", "locked", "Locked"] {
            assert_eq!(h.query_all_by_label_contains(text).count(), 0, "{text} {size:?}");
        }
        assert_eq!(h.query_all_by_label_contains("More > Tools > Plugins").count() > 0, size == PHONE);
        // after Stop there is no error
        let app = &mut h.state_mut().0;
        let mut snap = (*app.snap).clone();
        (snap.running, snap.error) = (false, None);
        app.snap = Arc::new(snap);
        h.run();
        assert_eq!(h.query_all_by_label_contains("Error").count(), 0, "{size:?}");
    }
}

#[test]
fn a_mode_that_is_gone_is_said_once() {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let saved = crate::settings::Settings { mode: ModeId("acme_gone"), ..Default::default() };
    let mut st = Kept::default();
    eframe::set_value(&mut st, crate::settings::STORAGE_KEY, &saved);
    for size in [PHONE, vec2(1400.0, 840.0)] {
        let _ = &cc;
        let mut app = RustyAirSdrApp::with_id(&ctx, Some(&st), Options { no_engine: true, ..Options::default() }, 2);
        app.s.prefs.first_run_done = true;
        assert_eq!(app.s.mode, crate::settings::DEFAULT_MODE);
        assert_eq!(app.extras.lost_mode, None, "receiver 2 has its own settings");
        app = RustyAirSdrApp::with_id(&ctx, Some(&st), Options { no_engine: true, ..Options::default() }, 1);
        app.extras.lessons.open = false;
        let mut h = harness(app, size);
        h.run();
        let r = h.get_by_label_contains("The mode \"acme_gone\" of the last run").rect();
        assert!(r.left() >= 0.0 && r.right() <= size.x, "{r:?}");
        h.get_by_label("Plugins…").click();
        h.run();
        assert!(h.state().0.open_set().contains("toolbox_plugins"));
        assert!(h.query_by_label_contains("acme_gone").is_none());
    }
}

/// The settings storage of a test.
#[derive(Default)]
struct Kept(std::collections::BTreeMap<String, String>);

impl eframe::Storage for Kept {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.into(), value);
    }
    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }
    fn flush(&mut self) {}
}

#[test]
fn voice_codecs_stays_on_the_screen_and_leads_to_the_plugins() {
    for size in [PHONE, vec2(1400.0, 840.0)] {
        let mut app = new_app();
        app.codecs_window.open = true;
        // a path that is longer than the screen does not widen the window
        app.codecs.set_extra_dir(Some(std::env::temp_dir().join("long-folder-name-".repeat(14))));
        let mut h = harness(app, size);
        h.run();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        let r = h.ctx.memory(|m| m.area_rect(egui::Id::unique("voice-codecs-window"))).unwrap();
        assert!(screen.contains_rect(r), "{r:?}");
        let top = if size == PHONE { 0.0 } else { h.state().0.extras.panel_top };
        assert!(size == PHONE || top > 40.0);
        assert!(r.top() >= top, "not over the menu bar: {r:?}, {top}");
        // the part is at the end of the content: scroll to it
        h.get_by_label("Plugins…").scroll_to_me();
        h.run();
        assert!(screen.contains_rect(h.get_by_label("Plugins…").rect()));
        h.get_by_label("Plugins…").click();
        h.run();
        assert!(h.state().0.open_set().contains("toolbox_plugins"));
    }
}
