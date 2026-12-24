// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the Channels tab: drawn headless, fed by a snapshot.

use super::*;
use crate::panels::scan::harness::{Rig, harness};
use egui_kittest::kittest::{NodeT, Queryable};
use rusty_air_sdr_engine::ListenState;

fn listen_cmds(rig: &Rig) -> Vec<Vec<ListenSpec>> {
    rig.commands
        .iter()
        .filter_map(|c| match c {
            Command::SetListen(v) => Some(v.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn add_channels_open_by_level_and_mix_by_solo() {
    let sh = Sh::default();
    let mut rig = Rig::new(Box::new(ChannelsPanel::new(sh.clone())));
    rig.snap.listen.clear();
    let mut h = harness(rig);
    h.run();
    assert!(h.query_by_label_contains("No channels").is_some());
    h.get_by_label("+ Channel").click();
    h.run();
    // the channel is on the RX frequency (446.1 MHz), in nfm
    let cmds = listen_cmds(h.state());
    let last = cmds.last().unwrap();
    assert_eq!(last.len(), 1);
    assert_eq!(last[0].mode.0, "nfm");
    assert!((last[0].freq - 446.1e6).abs() < 1.0);
    assert!(!last[0].play, "closed: not in the mix");
    assert!(h.query_by_label("446.10000").is_some());
    // the hunt parks on 446.0 MHz: a second channel, open
    sh.get().hunt_open = Some((446.0e6, "nfm".into()));
    h.run();
    sh.get().hunt_open = None;
    let last = listen_cmds(h.state()).last().unwrap().clone();
    assert_eq!(last.len(), 2);
    let hunt = last.iter().find(|s| (s.freq - 446.0e6).abs() < 1.0).unwrap();
    assert!(hunt.play);
    // the engine reports a strong level on the first channel: it opens too
    let first = last.iter().find(|s| (s.freq - 446.1e6).abs() < 1.0).unwrap().id;
    h.state_mut().snap.listen = vec![ListenState { id: first, freq: 446.1e6, active: true, level_db: -20.0, decodes: 3, ..ListenState::default() }];
    h.run();
    let last = listen_cmds(h.state()).last().unwrap().clone();
    assert!(last.iter().all(|s| s.play));
    assert!(h.query_by_label_contains("3 decodes").is_some());
    assert!(h.query_by_label_contains("closes in").is_none(), "the signal is there");
    h.state_mut().snap.listen[0].level_db = -90.0;
    std::thread::sleep(Duration::from_millis(400));
    h.step();
    assert_eq!(h.query_all_by_label_contains("closes in").count(), 2, "both signals are gone");
    h.state_mut().snap.listen[0].level_db = -20.0;
    h.run();
    // solo on one channel: only that one plays
    h.get_all_by_label("S").next().unwrap().click();
    h.run();
    let last = listen_cmds(h.state()).last().unwrap().clone();
    assert_eq!(last.iter().filter(|s| s.play).count(), 1);
    // Remove drops it from the engine's list
    h.get_all_by_label("Remove").next().unwrap().click();
    h.run();
    assert_eq!(listen_cmds(h.state()).last().unwrap().len(), 1);
}

#[test]
fn a_channel_outside_the_band_is_not_sent_and_settings_round_trip() {
    let sh = Sh::default();
    let mut p = ChannelsPanel::new(sh);
    p.saved.set.set_span(446.1e6, 2.4e6);
    let id = p.saved.set.add(446.5e6, "nfm", 12_500.0, MAX_LISTEN).unwrap();
    p.saved.set.find_mut(id).unwrap().recording = true;
    let text = p.save().unwrap();
    let mut q = ChannelsPanel::new(Sh::default());
    q.load(&text);
    assert_eq!(q.saved.set.channels().len(), 1);
    assert!(!q.saved.set.channels()[0].recording, "a recording does not go on over a restart");
    // the band moves away: no receiver for the channel
    q.saved.set.set_span(100e6, 2.4e6);
    assert!(q.specs().is_empty());
    q.load("not json");
    assert_eq!(q.saved.set.channels().len(), 1);
}

fn wait(h: &mut egui_kittest::Harness<'_, Rig>, text: &str) {
    let t0 = Instant::now();
    while h.query_by_label_contains(text).is_none() {
        assert!(t0.elapsed() < Duration::from_secs(5), "no \"{text}\"");
        std::thread::sleep(Duration::from_millis(5));
        h.step();
    }
}

/// The engine keeps its sender until the next `SetListen`, and goes on sending: Rec off and Remove must not wait for it.
#[test]
fn rec_off_and_remove_do_not_freeze_the_window() {
    use rusty_air_sdr_core::AudioBlock;
    let mut h = harness(Rig::new(Box::new(ChannelsPanel::new(Sh::default()))));
    h.run();
    h.get_by_label("+ Channel").click();
    h.run();
    for stop in ["Rec", "Remove"] {
        h.get_by_label("Rec").click();
        h.run();
        let tx = listen_cmds(h.state()).last().unwrap()[0].audio_out.clone().expect("the queue of the recording");
        let engine = tx.clone();
        std::thread::spawn(move || {
            // until the writer is gone
            while engine.send(AudioBlock { rate: 8000, channels: 1, samples: vec![0.1; 80] }).is_ok() {
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        std::thread::sleep(Duration::from_millis(30));
        let t0 = Instant::now();
        h.get_by_label(stop).click();
        h.step();
        h.step();
        assert!(t0.elapsed() < Duration::from_secs(2), "{stop}: {:?}", t0.elapsed());
        wait(&mut h, "446.10000 MHz: Saved");
        assert!(!h.state().panel.recording());
        // the file is where the line says
        let line = h.get_by_label_contains("MHz: Saved").accesskit_node().value().unwrap();
        let path = line.split_once("Saved ").unwrap().1;
        assert!(std::fs::metadata(path).unwrap().len() > 44, "{path}");
        let _ = std::fs::remove_file(path);
        h.run();
        assert!(listen_cmds(h.state()).last().unwrap().iter().all(|s| s.audio_out.is_none()));
    }
}

#[test]
fn a_recording_without_sound_says_so() {
    let mut h = harness(Rig::new(Box::new(ChannelsPanel::new(Sh::default()))));
    h.run();
    h.get_by_label("+ Channel").click();
    h.run();
    h.get_by_label("Rec").click();
    h.run();
    h.get_by_label("Rec").click();
    h.step();
    wait(&mut h, "No file was saved");
}

#[test]
fn a_problem_stays_when_another_recording_is_saved() {
    let mut p = ChannelsPanel::new(Sh::default());
    p.tell(1e6, true, "no");
    for f in 2..9 {
        p.tell(f64::from(f) * 1e6, false, "Saved x");
    }
    assert_eq!(p.lines.len(), LINES);
    assert_eq!(p.lines[0].text, "1.00000 MHz: no");
    p.tell(1e6, false, "Saved y"); // the same channel again
    assert!(p.lines.iter().all(|l| !l.bad));
}

#[test]
fn a_filter_that_hides_every_channel_says_so() {
    let mut h = harness(Rig::new(Box::new(ChannelsPanel::new(Sh::default()))));
    h.run();
    h.get_by_label("+ Channel").click();
    h.run();
    h.get_by_role(egui::accesskit::Role::ComboBox).click();
    h.run();
    h.get_by_label("Recording").click();
    h.run();
    assert!(h.query_by_label("Remove").is_none());
    h.get_by_label("Show all").click();
    h.run();
    assert!(h.query_by_label("Remove").is_some());
}

/// A tap on Rec must not move the buttons: the next tap would hit another one.
#[test]
fn the_buttons_stay_when_messages_come_and_go() {
    let mut h = harness(Rig::new(Box::new(ChannelsPanel::new(Sh::default()))));
    h.run();
    h.get_by_label("+ Channel").click();
    h.run();
    let at = h.get_by_label("Remove").rect();
    h.get_by_label("Rec").click();
    h.run();
    assert!(h.query_by_label_contains("also while the squelch is closed").is_some());
    assert_eq!(h.get_by_label("Remove").rect(), at);
    h.get_by_label("Rec").click();
    h.step();
    wait(&mut h, "No file was saved");
    h.run();
    assert_eq!(h.get_by_label("Remove").rect(), at);
    h.get_by_label("Hide messages").click();
    h.run();
    assert_eq!(h.get_by_label("Remove").rect(), at);
}

#[test]
fn stop_ends_the_recording_and_the_card_says_so() {
    let mut h = harness(Rig::new(Box::new(ChannelsPanel::new(Sh::default()))));
    h.run();
    h.get_by_label("+ Channel").click();
    h.run();
    h.get_by_label("Rec").click();
    h.run();
    assert!(h.state().panel.recording());
    h.state_mut().snap.running = false;
    h.step();
    wait(&mut h, "No file was saved");
    assert!(!h.state().panel.recording());
    assert!(h.query_by_label("The receiver is stopped").is_some());
    // Rec while stopped waits for the start
    h.get_by_label("Rec").click();
    h.run();
    assert!(h.query_by_label("Records when the receiver starts").is_some());
    assert!(!h.state().panel.recording(), "nothing is recorded yet");
    h.state_mut().snap.running = true;
    h.run();
    assert!(h.state().panel.recording());
}

/// A full storage ends the recording: "rec" must not stay lit, and the next Rec makes a new file.
#[test]
fn a_recorder_that_failed_switches_rec_off() {
    let dir = std::env::temp_dir().join(format!("scan-rec-fail-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // the folder is a file: nothing can be written in it
    std::fs::write(&dir, b"x").unwrap();
    let mut p = ChannelsPanel::new(Sh::default());
    p.running = true;
    p.saved.set.set_span(446.1e6, 2.4e6);
    let id = p.saved.set.add(446.5e6, "nfm", 12_500.0, MAX_LISTEN).unwrap();
    p.saved.set.find_mut(id).unwrap().recording = true;
    let r = ChannelRecorder::start(&dir, 446.5e6, "nfm").unwrap();
    r.sender().send(rusty_air_sdr_core::AudioBlock { rate: 8000, channels: 1, samples: vec![0.1; 800] }).unwrap();
    p.recorders.insert(id, (446.5e6, r));
    p.sync_recorders();
    let end = Instant::now() + Duration::from_secs(20);
    while p.recording() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
        p.sync_recorders();
    }
    assert!(!p.recording() && !p.saved.set.channels()[0].recording);
    assert!(p.lines[0].bad && p.lines[0].text.contains("nothing was saved: cannot create "), "{}", p.lines[0].text);
    // there is room again: Rec makes a new recorder
    p.saved.set.find_mut(id).unwrap().recording = true;
    p.sync_recorders();
    assert!(p.recording() && p.specs()[0].audio_out.is_some());
    let _ = std::fs::remove_file(dir);
}

#[test]
fn what_plus_channel_did_goes_when_it_is_not_true_any_more() {
    let mut h = harness(Rig::new(Box::new(ChannelsPanel::new(Sh::default()))));
    h.run();
    for said in ["446.10000 MHz added", "446.10000 MHz is in the list already"] {
        h.get_by_label("+ Channel").click();
        h.run();
        assert!(h.query_by_label(said).is_some(), "{said}");
    }
    h.get_by_label("Remove").click();
    h.run();
    assert!(h.query_by_label_contains("in the list already").is_none());
    h.get_by_label("+ Channel").click();
    h.run();
    assert!(h.query_by_label("446.10000 MHz added").is_some());
    // the fine tuning of FM broadcast moves the frequency at once
    h.state_mut().snap.center += 25e3;
    h.run();
    assert!(h.query_by_label("446.10000 MHz added").is_some(), "there is time to read it");
    let mut p = ChannelsPanel::new(Sh::default());
    assert_eq!(p.added_line(0.0, 0.0), None);
    p.added = (98e6, "added", 5.0);
    assert!(p.added_line(98.025e6, 12.0).is_some());
    assert!(p.added_line(98.025e6, 13.5).is_none(), "another station is tuned");
    assert!(p.added_line(98.0005e6, 60.0).is_some());
}
