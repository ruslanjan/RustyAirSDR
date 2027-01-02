// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::recenter_for_rate;

#[test]
fn full_width_pan_batches_tiny_moves_and_delivers_the_last_target() {
    use super::{Duration, pan_wait};
    let ms = Duration::from_millis;
    let mut sent = 0;
    let mut last = 0;
    for t in 1..=1000 {
        if pan_wait((t - last) as f64 * 100.0, 725040.0, ms(t - last)).is_none() {
            sent += 1;
            last = t;
        }
    }
    assert_eq!((sent, last), (12, 960));
    assert_eq!(pan_wait(4000.0, 725040.0, ms(40)), Some(ms(40)));
    assert_eq!(pan_wait(4000.0, 725040.0, ms(80)), None);
    assert_eq!(pan_wait(-40000.0, 725040.0, ms(45)), None);
}

#[test]
fn enabling_middle_80_keeps_a_station_in_the_hidden_edge() {
    use super::*;
    let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
    let mut app = RustyAirSdrApp::new(&cc, crate::app::Options { no_engine: true, ..Default::default() });
    app.s.source.kind = crate::settings::SourceType::Device;
    (app.s.center, app.s.offset) = (11.861e6, -380e3);
    let snap = std::sync::Arc::make_mut(&mut app.snap);
    (snap.running, snap.sample_rate) = (true, 912e3);
    app.keep_channel_in_band();
    app.s.prefs.middle_80 = true;
    app.keep_channel_in_band();
    assert_eq!((app.s.center, app.s.offset), (11.481e6, 0.0));
    assert_eq!(app.display_band().rate, 729_600.0);
}

#[test]
fn a_narrower_band_keeps_the_channel() {
    // 2.4 MS/s at 427.75 MHz, channel at 428.85; MPT1327 asks 240 kS/s
    assert_eq!(recenter_for_rate(427.75e6, 1.1e6, 240e3), Some((428.85e6, 0.0)));
    // a channel that still fits stays where it is
    assert_eq!(recenter_for_rate(428.829e6, 21e3, 240e3), None);
    assert_eq!(recenter_for_rate(427.75e6, -100e3, 2.4e6), None);
    assert_eq!(recenter_for_rate(427.75e6, -110e3, 240e3), Some((427.64e6, 0.0)));
}
