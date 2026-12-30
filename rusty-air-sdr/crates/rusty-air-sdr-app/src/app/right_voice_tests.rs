// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The right panel of the digital voice modes with calls in the list: nothing is wider than the panel, a call on the
//! air counts, and the line of the mode does not contradict the badge of its codec.

use super::*;
use rusty_air_sdr_core::{Complex32, Decode, RxOutput};
use rusty_air_sdr_modes::registry;
use std::time::{Duration, SystemTime};

const VOICE: [&str; 13] = [
    "d_star", "yaesu_fusion", "m17", "dmr", "p25", "p25_phase_2", "nxdn", "dpmr_pmr446", "tetra", "tetra_dmo", "tetrapol", "edacs_trunking", "mpt1327_trunking",
];

/// The decodes of the first seconds of the mode's test signal.
fn decodes(mode: &str) -> Vec<Decode> {
    let d = registry::lookup(mode).expect(mode);
    let (mut generator, mut rx) = (d.generator.expect(mode)(), (d.receiver)());
    let mut buf = vec![Complex32::new(0.0, 0.0); (d.info.sample_rate / 10.0) as usize];
    let mut all = Vec::new();
    for _ in 0..90 {
        generator.generate(&mut buf);
        let mut out = RxOutput::default();
        rx.process(&buf, &mut out);
        all.append(&mut out.decodes);
    }
    all
}

/// D-STAR lost the left side of its panel in a window of 1400 points: a long field of the details made it wider.
#[test]
fn nothing_is_wider_than_the_right_panel() {
    let mut wide = Vec::new();
    for mode in VOICE {
        let got = decodes(mode);
        let mut h = harness(0);
        in_mode(&mut h, registry::lookup(mode).unwrap().info.id.0);
        for d in &got {
            h.state_mut().0.calls.push(std::slice::from_ref(d));
            h.state_mut().0.decodes.log.push(d.clone());
        }
        // the test signal of TETRA gives no call in this time
        assert!(h.state().0.calls.count() > 0 || mode.starts_with("tetra"), "{mode}: no call");
        for size in [egui::vec2(1400.0, 860.0), egui::vec2(1024.0, 700.0)] {
            h.set_size(size);
            for tab in [Tab::Calls, Tab::Decodes, Tab::Reception, Tab::Params] {
                h.state_mut().0.tab = tab;
                h.state_mut().0.calls.selected = None;
                h.run_steps(3);
                let ids: Vec<u64> = if tab == Tab::Calls { h.state().0.calls.visible().into_iter().take(12).collect() } else { vec![0] };
                for id in ids {
                    h.state_mut().0.calls.selected = Some(id);
                    h.run_steps(3);
                    let r = h.ctx.data(|d| d.get_temp::<(f32, f32)>(egui::Id::unique(("decode-panel", "width")))).expect("the panel").1;
                    let first = h.query_all_by_label_contains("Calls (").map(|n| n.rect().left()).fold(f32::NAN, f32::min);
                    let most = if size.x > 1200.0 { 401.0 } else { 303.0 };
                    let over = h.ctx.data(|d| d.get_temp::<f32>(egui::Id::unique("right-content"))).expect("its content");
                    // the length is in view without a scroll to the side
                    if tab == Tab::Calls {
                        let l = h.get_by_label("Length").rect();
                        if l.right() > size.x || l.left() < size.x - r {
                            wide.push(format!("{mode} at {size:?}: Length at {l:?}"));
                        }
                    }
                    if over > 0.5 || r > most || first < size.x - most {
                        wide.push(format!("{mode} {tab:?} at {size:?}: {r}, over by {over}, the tabs from {first}"));
                    }
                }
            }
        }
    }
    wide.dedup();
    assert!(wide.is_empty(), "{wide:#?}");
}

/// The length of a call on the air stayed 0:00 until its end.
#[test]
fn a_call_on_the_air_counts() {
    for size in [egui::vec2(1400.0, 860.0), egui::vec2(390.0, 800.0)] {
        let mut h = harness(0);
        h.set_size(size);
        in_mode(&mut h, "d_star");
        let app = &mut h.state_mut().0;
        app.tab = Tab::Calls;
        app.mobile.tab = crate::widgets::phone_bar::PhoneTab::Results;
        let mut d = Decode::new(ModeId("d_star"), "call").field("my", "LY1TST").field("ur", "CQCQCQ").field("voice", "on");
        d.time = SystemTime::now() - Duration::from_secs(65);
        app.calls.push(&[d.clone()]);
        h.run_steps(4);
        // Match the duration cell (or the duration after UTC on the phone).
        // The start timestamp and the status clock can also contain "1:0".
        let counts = |h: &Harness<'_, State>| {
            h.query_all_by_label_contains("UTC, 1:0").next().is_some()
                || (0..10).any(|s| h.query_all_by_label(&format!("1:0{s}")).next().is_some())
        };
        assert!(counts(&h), "{size:?}");
        // a stop: its end did not come and no sound of it is held, so its length is not known
        h.state_mut().0.calls.scope(false, None, 0.0);
        h.run_steps(4);
        assert!(!counts(&h), "{size:?} after the stop");
        let c = h.state().0.calls.calls().next().unwrap().clone();
        assert!(!c.active && c.length_s().is_none(), "{c:?}");
    }
}

/// The details of a call on a phone: a long field is on more lines, and nothing leaves the screen.
#[test]
fn long_details_of_a_call_wrap_on_the_phone() {
    let size = egui::vec2(390.0, 800.0);
    let mut h = harness(0);
    h.set_size(size);
    in_mode(&mut h, "d_star");
    let text = "$GPGGA,120000,5441.2000,N,02516.8000,E,1,08,1.0,100.0,M,,M,,*47 LY1TST>APDPRS,DSTAR*:!5441.20N/02516.80E>";
    let app = &mut h.state_mut().0;
    app.tab = Tab::Calls;
    app.mobile.tab = crate::widgets::phone_bar::PhoneTab::Results;
    app.calls.push(&[Decode::new(ModeId("d_star"), "call").field("my", "LY1TST").field("ur", "CQCQCQ").field("voice", "on").field("gps", text)]);
    h.run_steps(4);
    h.query_all_by_label_contains(" UTC, ").next().expect("the row of the call").click();
    h.run_steps(4);
    let r = h.get_by_label(text).rect();
    let line = h.get_by_label("gps").rect().height();
    assert!(r.left() >= 0.0 && r.right() <= size.x && r.height() > 1.5 * line, "{r:?}");
    let r = h.get_by_label("Back to the calls").rect();
    assert!(r.left() >= 0.0 && r.height() >= 44.0, "{r:?}");
}

/// "voice frames counted, not decoded" stood beside "AMBE ready".
#[test]
fn a_mode_with_a_codec_does_not_say_that_its_voice_is_not_decoded() {
    for d in registry::all().iter().filter(|d| crate::widgets::receiver::voice_codec(d.info.id).is_some()) {
        let b = d.info.blurb.to_lowercase();
        assert!(!b.contains("not decoded") && !b.contains("counted"), "{}: {b}", d.info.id.0);
    }
}
