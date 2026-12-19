// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the Sweep tab.

use super::plot::{columns, nice_step};
use rusty_air_sdr_scan::fastscan::{NO_DB, Traces};

#[test]
fn nice_steps() {
    assert_eq!(nice_step(300.0, 15.0), 20.0);
    assert_eq!(nice_step(10.0, 5.0), 2.0);
    assert_eq!(nice_step(0.0, 5.0), 1.0);
}

#[test]
fn columns_take_the_highest_bin() {
    let t = Traces { start_hz: 100e6, bin_hz: 1e6, max: vec![-50.0, -20.0, -60.0, NO_DB], mask: vec![false; 4], ..Traces::default() };
    let mut t = t;
    t.cur = t.max.clone();
    let c = columns(&t, &t.max, 100.0, 104.0, 2);
    assert_eq!(c, vec![-20.0, -60.0]);
    // zoomed in: each column has at least one bin
    let c = columns(&t, &t.max, 101.0, 101.5, 4);
    assert!(c.iter().all(|v| *v == -20.0));
}

#[test]
fn tune_selects_a_mode_that_fits_the_channel() {
    use super::hitmode::guess as tune_mode;
    let id = |hz, hint| rusty_air_sdr_modes::registry::lookup(tune_mode(hz, hint)).map(|d| d.info.name);
    assert_eq!(id(98.0e6, "WFM broadcast"), Some("FM broadcast"));
    // a digital channel outside the broadcast band is not FM broadcast
    assert_eq!(id(428.85e6, "digital"), Some("Digital voice (auto)"));
    assert_eq!(tune_mode(446.0e6, "NFM voice (keyed)"), "nfm");
    assert_eq!(tune_mode(121.5e6, "AM"), "am");
    assert_eq!(tune_mode(121.5e6, ""), "am");
    assert_eq!(tune_mode(600e6, "wide digital (DAB/TV/LTE)"), "nfm");
    for m in ["fm", "am", "nfm", "digital_voice_auto"] {
        assert!(rusty_air_sdr_modes::registry::lookup(m).is_some(), "{m}");
    }
}

/// The review's case: a 446 MHz NFM row was tuned as NFM but saved (and hunted, logged) as fm. Every action now
/// asks the same decision: a memory first, then a confirmed identification, then the guess.
#[test]
fn every_action_gets_one_mode_memory_first() {
    use super::extras::Label;
    use super::hitmode::{Source, decide};
    use rusty_air_sdr_core::ModeId;
    let hz = 446.00625e6;
    let g = decide(hz, "NFM voice (keyed)", None, &[]);
    assert_eq!((g.id, g.source), ("nfm", Source::Guess));
    // the identifier named it dPMR and its decoder read frames
    let l = Label { freq_hz: hz + 1000.0, name: "dPMR".into(), headline: String::new(), mode: Some(ModeId("dpmr")), confirmed: true, likely: false, confidence: 0.7 };
    let have = rusty_air_sdr_modes::registry::get(ModeId("dpmr")).is_some();
    let m = decide(hz, "NFM voice (keyed)", Some(&l), &[]);
    if have {
        assert_eq!((m.id, m.source), ("dpmr", Source::Identified), "{}", m.why);
    }
    // an unsure name without frames does not change the mode
    let unsure = Label { confirmed: false, likely: false, ..l.clone() };
    assert_eq!(decide(hz, "NFM voice (keyed)", Some(&unsure), &[]).id, "nfm");
    // the user's memory within 6.5 kHz wins over both; one further away does not count
    let mems = vec![(hz + 20_000.0, "am".to_owned()), (hz + 5000.0, "fm".to_owned())];
    let m = decide(hz, "NFM voice (keyed)", Some(&l), &mems);
    assert_eq!((m.id, m.source), ("fm", Source::Memory), "{}", m.why);
    let mems = vec![(hz + 20_000.0, "am".to_owned())];
    assert_ne!(decide(hz, "NFM voice (keyed)", None, &mems).source, Source::Memory);
}

/// Save, the hunt list and the Log tab carry the mode that Tune uses.
#[test]
fn save_hunt_and_log_use_the_tune_mode() {
    use super::hitmode::Memories;
    use super::{FastPanel, log_row};
    use crate::panels::{PanelCtx, Requests};
    use rusty_air_sdr_scan::fastscan::{ChannelInfo, Hit};
    let mut p = FastPanel::new(Default::default());
    p.memories = Memories::with(vec![(433.92e6, "ook".into())]);
    let hit = |hz: f64, id: u64| Hit { id, freq_hz: hz, bw_hz: 12_500.0, ..Hit::default() };
    let chan = |h: Hit, hint: &str| ChannelInfo { hit: h, hint: hint.into(), confirmed: true, sweeps: 3, ..ChannelInfo::default() };
    p.snap.channels = vec![chan(hit(446.00625e6, 1), "NFM voice (keyed)"), chan(hit(433.92e6, 2), "digital")].into();
    p.saved.reliable_only = false;
    let tune_mode = |p: &FastPanel, hz: f64, hint: &str| p.mode_at(None, hz, hint).id;
    // the hunt list
    p.send_to_hunt(false);
    let csv = p.sh.get().list_csv.clone();
    let want_ook = rusty_air_sdr_modes::registry::lookup("ook").map(|d| d.info.id.0);
    assert!(csv.contains(&format!("446.00625,{},", tune_mode(&p, 446.00625e6, "NFM voice (keyed)"))), "{csv}");
    assert!(csv.contains("446.00625,nfm,"), "{csv}");
    if let Some(ook) = want_ook {
        assert!(csv.contains(&format!("433.92000,{ook},")), "{csv}");
    }
    // Save
    let snap = rusty_air_sdr_engine::Snapshot::default();
    let st = rusty_air_sdr_core::Station::default();
    let mut req = Requests::default();
    let mut cx = PanelCtx {
        snapshot: &snap,
        new_decodes: &[],
        new_text: &[],
        mode: rusty_air_sdr_core::ModeId("fm"),
        center: 446e6,
        offset: 0.0,
        station: &st,
        identify: None,
        identify_all: None,
        whole_span: false,
        follow_calls: false,
        muted: false,
        source: None,
        new_memories: &[],
        requests: &mut req,
    };
    let h = p.snap.channels[0].hit;
    p.save_hit(&mut cx, &h, "NFM voice (keyed)");
    assert_eq!(req.memories[0].mode, "nfm");
    // the Log tab
    assert_eq!(log_row(&h, "radio", p.mode_at(Some(h.id), h.freq_hz, &p.hint_at(h.freq_hz)).id).mode, "nfm");
}

/// The review's case: a 100.3 MHz hit in a recording centred at 100 MHz. The file cannot be retuned, so Tune moves the
/// channel +300 kHz; it used to set the centre to the hit and the offset to 0, which the file ignores.
#[test]
fn tune_reaches_a_hit_in_a_recording_with_the_offset() {
    use super::FastPanel;
    use crate::panels::{PanelCtx, Requests};
    use rusty_air_sdr_core::SourceKind;
    let mut p = FastPanel::new(Default::default());
    let snap = rusty_air_sdr_engine::Snapshot { center: 100e6, sample_rate: 2.4e6, running: true, ..Default::default() };
    let st = rusty_air_sdr_core::Station::default();
    let file = SourceKind::File { path: "x.wav".into(), rate: None, center: Some(100e6), looped: false };
    for (top_bar, want_centre) in [(100e6, None), (100.3e6, Some(100e6))] {
        let mut req = Requests::default();
        let mut cx = PanelCtx {
            snapshot: &snap,
            new_decodes: &[],
            new_text: &[],
            mode: rusty_air_sdr_core::ModeId("nfm"),
            center: top_bar,
            offset: 0.0,
            station: &st,
            identify: None,
            identify_all: None,
            whole_span: false,
            follow_calls: false,
            muted: false,
            source: Some(&file),
            new_memories: &[],
            requests: &mut req,
        };
        p.tune(&mut cx, 100.3e6, "NFM", None);
        assert_eq!(req.center, want_centre);
        assert!(req.offset.is_some_and(|o| (o - 0.3e6).abs() < 1.0), "{:?}", req.offset);
        assert!(p.msg.is_empty(), "{}", p.msg);
    }
    // outside the recording: said so
    let mut req = Requests::default();
    let mut cx = PanelCtx {
        snapshot: &snap,
        new_decodes: &[],
        new_text: &[],
        mode: rusty_air_sdr_core::ModeId("nfm"),
        center: 100e6,
        offset: 0.0,
        station: &st,
        identify: None,
        identify_all: None,
        whole_span: false,
        follow_calls: false,
        muted: false,
        source: Some(&file),
        new_memories: &[],
        requests: &mut req,
    };
    p.tune(&mut cx, 105e6, "NFM", None);
    assert!(p.msg.contains("outside the recording"), "{}", p.msg);
}
