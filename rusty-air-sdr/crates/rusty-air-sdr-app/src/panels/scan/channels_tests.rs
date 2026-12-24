// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the Channels tab: drawn headless, fed by a snapshot.

use super::*;
use crate::panels::scan::harness::{Rig, harness};
use egui_kittest::kittest::Queryable;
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
    assert!(h.query_by_label_contains("446.10000").is_some());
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
    h.state_mut().snap.listen =
        vec![ListenState { id: first, freq: 446.1e6, active: true, level_db: -20.0, decodes: 3, ..ListenState::default() }];
    h.run();
    let last = listen_cmds(h.state()).last().unwrap().clone();
    assert!(last.iter().all(|s| s.play));
    assert!(h.query_by_label_contains("3 decodes").is_some());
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
    r.sender().unwrap().send(rusty_air_sdr_core::AudioBlock { rate: 8000, channels: 1, samples: vec![0.1; 800] }).unwrap();
    p.recorders.insert(id, r);
    p.sync_recorders();
    let end = Instant::now() + std::time::Duration::from_secs(20);
    while p.recording() && Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(10));
        p.sync_recorders();
    }
    assert!(!p.recording() && !p.saved.set.channels()[0].recording);
    assert!(p.msg.starts_with("hit_") && p.msg.contains(" is not saved completely: "), "{}", p.msg);
    // there is room again: Rec makes a new recorder
    p.saved.set.find_mut(id).unwrap().recording = true;
    p.sync_recorders();
    assert!(p.recording() && p.specs()[0].audio_out.is_some());
    let _ = std::fs::remove_file(dir);
}
