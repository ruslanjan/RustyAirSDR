// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! IQ formats for network reception and recording on a phone.

use super::{PHONE, harness, new_app};
use crate::settings::{SourceType, Theme};
use crate::widgets::phone_bar::PhoneTab;
use egui::vec2;
use egui_kittest::kittest::Queryable;
use rusty_air_sdr_core::SourceControls;
use rusty_air_sdr_engine::Snapshot;

#[test]
fn spyserver_wire_format_on_phone_and_desktop() {
    for (size, theme) in [PHONE, vec2(1024.0, 700.0), vec2(1400.0, 860.0)]
        .into_iter().flat_map(|size| [Theme::Dark, Theme::Light].map(|theme| (size, theme)))
    {
        let mut app = new_app();
        app.s.theme = theme;
        app.mobile.tab = PhoneTab::Radio;
        app.s.source.kind = SourceType::Device;
        app.s.source.device_driver = "spyserver".into();
        app.s.source.device_args = "pi:5555,gain=12".into();
        let mut h = harness(app, size);
        h.run();
        h.get_by_label("Wire format");
        for label in ["8-bit", "16-bit"] {
            let rect = h.get_by_label(label).rect();
            assert!(rect.left() >= 0.0 && rect.right() <= size.x, "{rect:?}");
            assert!(size != PHONE || rect.height() >= 44.0, "{rect:?}");
        }
        h.get_by_label("16-bit").click();
        h.run();
        assert_eq!(h.state().0.s.source.device_args, "pi:5555,gain=12,format=16");
        h.get_by_label("8-bit").click();
        h.run();
        assert_eq!(h.state().0.s.source.device_args, "pi:5555,gain=12");
    }
}

#[test]
fn the_phone_warns_before_recording_weak_hf_signals_during_a_pan() {
    let mut app = new_app();
    app.mobile.tab = PhoneTab::Radio;
    app.sent.source = Some(rusty_air_sdr_core::SourceKind::Device { driver: "airspyhf".into(), args: String::new() });
    app.snap = std::sync::Arc::new(Snapshot {
        running: true,
        sample_rate: 912e3,
        controls: Some(SourceControls::default()),
        ..Snapshot::default()
    });
    let recorder = app.panels.iter_mut().find(|p| p.id() == "audio_recorder").expect("the recorder");
    let mut saved: serde_json::Value = serde_json::from_str(&recorder.save().unwrap()).unwrap();
    saved[0]["iq_file_format"] = "cu8".into();
    saved[0]["sigmf"] = false.into();
    recorder.load(&saved.to_string());
    let mut h = harness(app, PHONE);
    h.run();
    h.get_by_value("cu8");
    for line in ["cu8 can lose weak signals. Choose Auto (cf32) to keep them.", "Turn on SigMF to save frequency changes while you pan."] {
        let r = h.get_by_label(line).rect();
        assert!(r.left() >= 0.0 && r.right() <= PHONE.x, "{r:?}");
    }
}

#[test]
fn the_phone_shows_what_auto_takes_and_why_a_recording_is_empty() {
    for size in [vec2(320.0, 568.0), PHONE] {
        let mut app = new_app();
        app.mobile.tab = PhoneTab::Radio;
        let at = app.panels.iter().position(|p| p.id() == "audio_recorder").expect("the recorder");
        app.panels[at] = crate::panels::audio::recorded_nothing();
        let controls = Some(SourceControls::default());
        app.snap = std::sync::Arc::new(Snapshot { running: true, sample_rate: 384e3, controls, ..Snapshot::default() });
        let mut h = harness(app, size);
        h.run();
        let inside = |r: egui::Rect| r.left() >= 0.0 && r.right() <= size.x;
        let line = h.get_by_label("The source gave only zeros.").rect();
        assert!(inside(line), "{line:?}");
        let sigmf = h.get_by_label("SigMF").rect();
        // the scroll bar of the page takes 24 points: "SigMF" was cut there
        assert!(sigmf.right() <= size.x - 24.0, "beside or under the list: {sigmf:?}");
        let list = h.get_by_value("Auto (cf32)");
        assert!(inside(list.rect()) && list.rect().height() >= 44.0, "{:?}", list.rect());
        list.scroll_to_me();
        h.run();
        h.get_by_value("Auto (cf32)").click();
        h.run();
        for label in ["Auto (cf32), 184 MB/min", "cs8, 46 MB/min", "cs16, 92 MB/min"] {
            let r = h.get_by_label(label).rect();
            assert!(inside(r), "{label}: {r:?}");
        }
    }
}

#[test]
fn the_phone_says_that_the_storage_is_too_slow_and_that_the_limit_came() {
    for size in [vec2(320.0, 568.0), PHONE] {
        let mut app = new_app();
        app.mobile.tab = PhoneTab::Radio;
        let at = app.panels.iter().position(|p| p.id() == "audio_recorder").expect("the recorder");
        app.panels[at] = crate::panels::audio::recorded_with_loss();
        let mut h = harness(app, size);
        h.run();
        for line in ["Lost 21.8 s of IQ: the storage is too slow. Use a smaller format or a lower sample rate.", "The IQ recording ended at its size limit of 4 GB."] {
            // the limit is in the notice too
            let all: Vec<_> = h.query_all_by_label(line).map(|n| n.rect()).collect();
            assert!(!all.is_empty() && all.iter().all(|r| r.left() >= 0.0 && r.right() <= size.x), "{line}: {all:?}");
        }
    }
}
