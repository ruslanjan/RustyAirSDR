// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The automatic levels of the plot while the radio goes to other frequencies.

use super::*;

const RATE: f64 = 2.4e6;

struct Shown {
    ctx: egui::Context,
    view: SpectrumView,
    seq: u64,
    peak_hold: bool,
}

impl Shown {
    fn new() -> Shown {
        Shown { ctx: egui::Context::default(), view: SpectrumView::default(), seq: 0, peak_hold: false }
    }

    /// A frame of noise at `floor` with the radio at `center`, and at a zoom of 8 the detail with its own noise. The
    /// bottom of the waterfall's range.
    fn frame(&mut self, center: Hz, floor: f32, zoom: f64, detail: Option<f32>) -> f32 {
        self.seq += 1;
        let spectrum = vec![floor; 2048];
        let at = rusty_air_sdr_engine::SpectrumAt { center, dc_shift: 0.0 };
        let d = detail.map(|db| SpectrumDetail { spectrum: vec![db; 4096], span: (0.4, 0.6), fft_size: 20480, seq: self.seq, at, ..Default::default() });
        let p = SpectrumParams {
            spectrum: &spectrum,
            seq: self.seq,
            valid: (0.0, 1.0),
            usable: None,
            detail: d.as_ref(),
            band: Band { center, rate: RATE },
            tuned: center,
            view: Band { center, rate: RATE / zoom },
            mode: ModeId("nfm"),
            channel_band: (-6e3, 6e3),
            offset: 0.0,
            peak_hold: self.peak_hold,
            auto_range: true,
            spec_range: (-120.0, 0.0),
            wf_range: (-120.0, 0.0),
            wf_look: WfLook { per_row: false, ..WfLook::default() },
            avg_s: 0.0,
            fps: 30.0,
            height: 200.0,
            labels: false,
            grid: false,
            floor_line: false,
        };
        let mut lo = 0.0;
        let view = &mut self.view;
        let mut out = self.ctx.run_ui(egui::RawInput::default(), |ui| {
            if let WfLevels::Fixed(a, _) = view.ui(ui, &p).wf_levels {
                lo = a;
            }
        });
        out.textures_delta.clear();
        lo
    }
}

#[test]
fn short_drag_previews_keep_the_scale_and_leave_no_peak_or_average() {
    let mut p = Shown::new();
    p.peak_hold = true;
    let full = p.frame(100e6, -100.0, 1.0, None);
    p.view.set_measured_bins(256);
    for i in 1..=5 {
        // An eightfold increase in bin width raises the noise by 9 dB.
        let lo = p.frame(100e6 + i as f64 * 4e3, -91.0, 1.0, None);
        assert!((lo - full).abs() < 0.1);
    }
    p.view.set_measured_bins(2048);
    assert_eq!(p.frame(100.02e6, -100.0, 1.0, None), full);
    assert!(p.view.peak.db.iter().all(|v| *v == -100.0));
    let db = p.view.avg.trace(&[-100.0; 2048], (0.0, 1.0), 100.02e6, 0, 0.0, 30.0);
    assert_eq!(db[100], -100.0);
}

#[test]
fn preview_compensation_keeps_carriers_and_missing_bins() {
    let noise = PreviewNoise { floor: -90.0, gain: -9.0 };
    assert_eq!(noise.level(-90.0), -99.0);
    assert_eq!(noise.level(-50.0), -50.0);
    assert_eq!(noise.level(f32::NEG_INFINITY), f32::NEG_INFINITY);
    assert!(noise.level(f32::NAN).is_nan());
}

#[test]
fn a_drag_of_the_radio_keeps_the_brightness() {
    let mut p = Shown::new();
    let was = (0..300).map(|_| p.frame(100e6, -90.0, 1.0, None)).last().unwrap();
    // the first frames of each centre are averages of less: their floor is lower
    for k in 1..=60 {
        assert_eq!(p.frame(100e6 + 4e3 * f64::from(k), -92.4, 1.0, None), was, "retune {k}");
    }
    // a jump to another band is followed at once
    let now = p.frame(145e6, -94.0, 1.0, None);
    assert!((now - was + 4.0).abs() < 0.1, "{was} {now}");
}

#[test]
fn a_repaint_before_the_first_new_source_frame_cannot_restore_old_peaks() {
    let mut p = Shown::new();
    p.peak_hold = true;
    p.frame(100e6, -45.0, 1.0, None);
    p.view.reset_peak();
    p.view.new_source();
    p.seq = 0; // repaint the same frame while waiting
    p.frame(100e6, -45.0, 1.0, None);
    p.frame(100e6, -96.0, 1.0, None);
    assert_eq!(p.view.peak.db, vec![-96.0; 2048]);
}

#[test]
fn a_fast_pan_keeps_the_scale_until_the_captures_no_longer_overlap() {
    let mut p = Shown::new();
    let was = p.frame(100e6, -90.0, 1.0, None);
    for center in [98.5e6, 97e6, 98.5e6, 100e6] {
        assert_eq!(p.frame(center, -92.4, 1.0, None), was);
    }
    let now = p.frame(100e6 - RATE, -94.0, 1.0, None);
    assert!((now - was + 4.0).abs() < 0.1, "{was} {now}");
}

#[test]
fn the_levels_wait_for_the_finer_spectrum() {
    let mut p = Shown::new();
    let was = (0..300).map(|_| p.frame(100e6, -90.0, 8.0, Some(-100.0))).last().unwrap();
    assert!((was + 103.0).abs() < 0.1, "{was}");
    // a drag over some seconds with little of it
    for k in 1..=200 {
        let d = (k % 40 == 0).then_some(-100.0);
        assert_eq!(p.frame(100e6 + 1e3 * f64::from(k), -90.0, 8.0, d), was, "frame {k}");
    }
    // it does not come at all: the levels of what is drawn, after three seconds
    let n = (1..200).find(|_| p.frame(100.2e6, -90.0, 8.0, None) != was).unwrap();
    assert!((50..=95).contains(&n), "{n}");
}
