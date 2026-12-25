// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! `Snapshot::usable`: the part between the filter edges that a radio tells.

use super::*;
use rusty_air_sdr_core::{Converter, ConverterMode, RadioSettings, SourceControls};

/// A radio with a filter that starts 30 % under its centre and ends 40 % over
/// it, and a tone at the low edge, wherever it is tuned.
struct Filtered {
    inner: FakeSource,
    tells: bool,
}

impl Source for Filtered {
    fn sample_rate(&self) -> f64 {
        self.inner.sample_rate()
    }
    fn center_frequency(&self) -> Hz {
        self.inner.center_frequency()
    }
    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        self.inner.set_center_frequency(f)
    }
    fn set_gain(&mut self, _db: Option<f32>) -> Result<()> {
        Ok(())
    }
    fn read(&mut self, out: &mut [Complex32]) -> Result<usize> {
        self.inner.read(out)
    }
    fn is_realtime(&self) -> bool {
        false
    }
    fn describe(&self) -> String {
        "filtered".into()
    }
    fn controls(&self) -> SourceControls {
        let r = self.sample_rate();
        SourceControls { usable_hz: self.tells.then_some(((-0.3 * r) as i32, (0.4 * r) as i32)), ..Default::default() }
    }
}

fn device(driver: &str) -> SourceKind {
    SourceKind::Device { driver: driver.into(), args: String::new() }
}

/// An engine whose radio "tells" says where its edges are, and any other does not.
fn engine() -> Engine {
    let (mut f, _) = factories(tone_src(0.0), 0, None);
    f.rate_follows_mode = |_| true;
    f.open_source = Box::new(|k: &SourceKind, r: &crate::deps::OpenRequest| {
        let c = FakeCfg { rate: r.rate, tone: -0.3 * r.rate, ..tone_src(0.0) };
        let tells = matches!(k, SourceKind::Device { driver, .. } if driver == "tells");
        Ok(Box::new(Filtered { inner: FakeSource { c, n: 0, center: 100e6 }, tells }) as Box<dyn Source>)
    });
    let mut c = cfg(ModeId("nfm"), 0.0, false);
    c.source = device("tells");
    let e = Engine::spawn_with(c, true, f);
    assert!(e.send(Command::SetSampleRate(Some(240e3))));
    assert!(e.send(Command::SetCenter(ON_AIR)));
    e
}

const ON_AIR: Hz = 145.5e6;

/// The tone in the spectrum, Hz from the centre.
fn peak(s: &crate::Snapshot) -> Hz {
    let n = s.spectrum.len();
    let i = (0..n).max_by(|&a, &b| s.spectrum[a].total_cmp(&s.spectrum[b])).unwrap();
    (i as f64 / n as f64 - 0.5) * s.sample_rate
}

/// Waits for a picture at `rate` in which the tone is on the edge `at`.
fn wait_edge(e: &Engine, rate: f64, at: fn((Hz, Hz)) -> Hz) -> crate::Snapshot {
    let s = wait_for(e, 10.0, |s| {
        s.sample_rate == rate && !s.spectrum.is_empty() && s.usable.is_some_and(|u| (peak(s) - at(u)).abs() < rate / 500.0)
    });
    (*s).clone()
}

#[test]
fn the_edges_go_with_the_shift_the_converter_the_rate_and_the_source() {
    let e = engine();
    // beside the DC spike: the filter stays with the radio
    let s = wait_edge(&e, 240e3, |u| u.0);
    let s = if s.dc_shift == 0.0 { wait_for(&e, 10.0, |s| s.dc_shift != 0.0 && s.usable.is_some_and(|u| (peak(s) - u.0).abs() < 500.0)) } else { s.into() };
    assert_eq!(s.usable, Some((-72e3 - s.dc_shift, (96e3 - s.dc_shift).min(120e3 - s.dc_shift.max(0.0)))));
    // at the centre
    assert!(e.send(Command::SetDcMode(crate::DcMode::Off)));
    let s = wait_for(&e, 10.0, |s| s.dc_shift == 0.0 && s.usable == Some((-72e3, 96e3)) && (peak(s) + 72e3).abs() < 500.0);
    // another rate: never the old edges with the new band
    assert!(e.send(Command::SetSampleRate(Some(480e3))));
    let from = s.spectrum_seq;
    let s = wait_for(&e, 10.0, |s| {
        if s.sample_rate == 480e3 && !s.spectrum.is_empty() {
            assert_eq!(s.usable, Some((-144e3, 192e3)));
        }
        s.sample_rate == 480e3 && s.spectrum_seq > from && !s.spectrum.is_empty()
    });
    assert!((peak(&s) + 144e3).abs() < 1e3);
    // a converter that mirrors the band mirrors the edges
    let converter = Converter { preset: "custom".into(), mode: ConverterMode::HighLo, lo_hz: 1e9, ..Converter::default() };
    assert!(e.send(Command::SetRadioSettings(RadioSettings { converter, ..RadioSettings::default() })));
    let s = wait_edge(&e, 480e3, |u| u.1);
    assert_eq!(s.usable, Some((-192e3, 144e3)));
    // a radio that tells nothing
    assert!(e.send(Command::SetSource(device("silent"))));
    let s = wait_for(&e, 10.0, |s| s.usable.is_none() && !s.spectrum.is_empty());
    assert!(s.controls.is_some());
}

#[test]
fn auto_rate_warning_uses_the_asymmetric_passband() {
    let (mut f, _) = factories(tone_src(0.0), 0, None);
    f.rate_follows_mode = |_| true;
    f.open_source = Box::new(|_, _| {
        let c = FakeCfg { rate: 768_000.0, ..tone_src(0.0) };
        Ok(Box::new(Filtered { inner: FakeSource { c, n: 0, center: 100e6 }, tells: true }) as Box<dyn Source>)
    });
    let mut c = cfg(ModeId("fm"), 180_000.0, false);
    c.source = device("airspyhf");
    let e = Engine::spawn_with(c, true, f);
    let s = wait_for(&e, 5.0, |s| s.usable.is_some() && s.offset == 180_000.0);
    assert!(s.rate_note.is_none());
    assert!(e.send(Command::SetOffset(-180_000.0)));
    let s = wait_for(&e, 5.0, |s| s.offset == -180_000.0);
    assert!(s.rate_note.as_deref().is_some_and(|n| n.contains("537.6 kHz")));
}
