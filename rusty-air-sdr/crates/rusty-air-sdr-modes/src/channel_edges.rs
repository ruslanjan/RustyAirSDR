// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Map a passband edge in Hz to a live receiver setting. Fixed widths, signal descriptions
//! and settings that restart the receiver have no draggable edges.

use crate::channel_width::{is_live, listens_at, text};
use rusty_air_sdr_core::{Hz, ModeId, Param, ParamKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Low,
    High,
}

impl Side {
    /// -1 or 1.
    pub fn sign(self) -> f64 {
        if self == Side::Low { -1.0 } else { 1.0 }
    }
}

/// How an edge makes a value: from its distance to the channel line.
#[derive(Debug, Clone, Copy, PartialEq)]
enum How {
    /// The width of a filter on both sides of the line: both edges move.
    Both,
    /// This edge alone, from a base (Hz).
    Alone(Hz),
}

struct Rule {
    key: &'static str,
    /// Hz of one unit of the setting.
    unit: f64,
    how: How,
    /// Limits of the receiver that its setting does not tell, Hz.
    limits: (Hz, Hz),
}

/// The table of the edges.
fn rule(mode: ModeId, params: &[Param], side: Side) -> Option<Rule> {
    let rule = |key, unit, how, limits| Some(Rule { key, unit, how, limits });
    let any = (0.0, f64::INFINITY);
    // the edge of a sideband that is away from the line
    let outer = |lower: bool| (side == Side::Low) == lower;
    match mode.0 {
        "am" | "nfm" | "fm" => rule("bandwidth_khz", 1e3, How::Both, any),
        "simplex_fm" => rule("width", 1e3, How::Both, any),
        "usb" | "lsb" if text(params, "detector") == Some("CW") => rule("cw_width_hz", 1.0, How::Both, any),
        "usb" | "lsb" => rule(if outer(mode.0 == "lsb") { "high_cut_hz" } else { "low_cut_hz" }, 1.0, How::Alone(0.0), any),
        // 0 is "the default" there, and the filters are 100 Hz wide or more (`channel_width::of_mode`)
        "shortwave" => match text(params, "demod")? {
            "am" => rule("bandwidth", 1.0, How::Both, (100.0, 20e3)),
            // the low side of CW ends at 650 Hz
            "cw" => rule("bandwidth", 1.0, How::Both, (100.0, if side == Side::Low { 1_300.0 } else { 20e3 })),
            d @ ("usb" | "lsb") if outer(d == "lsb") => rule("bandwidth", 1.0, How::Alone(200.0), (100.0, 20e3)),
            _ => None,
        },
        _ => None,
    }
}

/// The setting of an edge, None when it cannot be dragged.
pub fn setting(mode: ModeId, params: &[Param], side: Side) -> Option<&Param> {
    let r = rule(mode, params, side)?;
    debug_assert!(is_live(mode, r.key));
    params.iter().find(|p| p.key == r.key)
}

/// The value of the setting (its key first) that brings the edge to `at`, Hz from the channel line: inside the limits
/// of the setting, and a round number (10 Hz, or 100 Hz from a width of 5 kHz on).
pub fn value_at(mode: ModeId, params: &[Param], side: Side, at: Hz) -> Option<(String, String)> {
    let (r, width) = resolve(mode, params, side, at)?;
    let value = match width {
        Width::Number(value) => value.to_string(),
        Width::Choice(label) => label.to_owned(),
    };
    Some((r.key.to_owned(), value))
}

// Reach needs a number, but a receiver command needs the original choice label.
enum Width<'a> {
    Number(f64),
    Choice(&'a str),
}

fn resolve(mode: ModeId, params: &[Param], side: Side, at: Hz) -> Option<(Rule, Width<'_>)> {
    let r = rule(mode, params, side)?;
    let p = params.iter().find(|p| p.key == r.key)?;
    let at = at - listens_at(mode, params);
    // the distance from the line on the side of the filter; past the line it is 0
    let away = match r.how {
        How::Both => (at * side.sign()).max(0.0) * 2.0,
        How::Alone(base) => {
            let lower = mode.0 == "lsb" || text(params, "demod") == Some("lsb");
            (at * if lower { -1.0 } else { 1.0 }).max(0.0) - base
        }
    };
    let hz = away.clamp(r.limits.0, r.limits.1);
    let step = if hz < 5e3 { 10.0 } else { 100.0 };
    let hz = (hz / step).round() * step;
    let value = match &p.kind {
        ParamKind::Float { min, max } => Width::Number(tidy((hz / r.unit).clamp(*min, *max))),
        // a list of widths: the nearest one
        ParamKind::Choice(all) => {
            let ranked = all.iter().map(|label| {
                let distance = width_value(label).map_or(f64::INFINITY, |c| (c * r.unit - away).abs());
                (label, distance)
            });
            Width::Choice(ranked.min_by(|a, b| a.1.total_cmp(&b.1))?.0)
        }
        _ => return None,
    };
    Some((r, value))
}

/// The farthest place from the middle of the receiver's channel that the settings can give an edge, Hz. It is the same
/// for each value of them. None when no edge can be dragged.
pub fn reach(mode: ModeId, params: &[Param]) -> Option<Hz> {
    let far = |side: Side| {
        let (r, width) = resolve(mode, params, side, side.sign() * 1e9)?;
        let hz = match width {
            Width::Number(value) => value,
            Width::Choice(label) => width_value(label)?,
        } * r.unit;
        Some(match r.how {
            How::Both => hz / 2.0,
            How::Alone(base) => hz + base,
        })
    };
    [Side::Low, Side::High].into_iter().filter_map(far).reduce(f64::max)
}

/// The choices of Simplex FM carry their unit.
fn width_value(s: &str) -> Option<f64> {
    s.split_whitespace().next()?.parse().ok()
}

/// The limits of some settings come from 32 bits: 0.04 is 0.03999999910593033 there.
fn tidy(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel_width::channel_band;
    use Side::{High, Low};

    fn params(mode: &'static str, sets: &[(&str, &str)]) -> Vec<Param> {
        let mut rx = crate::registry::receiver(ModeId(mode)).unwrap();
        for (k, v) in sets {
            rx.set_param(k, v).unwrap();
        }
        rx.params()
    }

    #[test]
    fn a_place_of_an_edge_is_a_value_of_its_setting() {
        const SW: &str = "shortwave";
        for (mode, sets, side, at, key, value) in [
            ("am", &[][..], High, 3_000.0, "bandwidth_khz", "6"),
            ("am", &[], Low, -3_000.0, "bandwidth_khz", "6"),
            // rounding: 100 Hz of width, 10 Hz for a narrow one
            ("am", &[], High, 4_621.0, "bandwidth_khz", "9.2"),
            ("am", &[], High, 1_113.0, "bandwidth_khz", "2.23"),
            // the limits, and past the line
            ("am", &[], High, 90e3, "bandwidth_khz", "20"),
            ("am", &[], High, -4e3, "bandwidth_khz", "0.04"),
            ("nfm", &[], Low, -8_000.0, "bandwidth_khz", "16"),
            ("nfm", &[], Low, 100.0, "bandwidth_khz", "1"),
            ("nfm", &[], High, 21e3, "bandwidth_khz", "40"),
            ("fm", &[], High, 60e3, "bandwidth_khz", "120"),
            ("fm", &[], Low, -5e3, "bandwidth_khz", "60"),
            ("simplex_fm", &[], High, 11e3, "width", "25 kHz"),
            ("simplex_fm", &[], Low, -7e3, "width", "12.5 kHz"),
            // a sideband: each edge is a cut of its own, and LSB is the mirror
            ("usb", &[], High, 2_404.0, "high_cut_hz", "2400"),
            ("usb", &[], Low, 316.0, "low_cut_hz", "320"),
            ("lsb", &[], Low, -2_404.0, "high_cut_hz", "2400"),
            ("lsb", &[], High, -316.0, "low_cut_hz", "320"),
            // they cannot cross: 1000 Hz is the last low cut and 1500 Hz the first high one
            ("usb", &[], Low, 2_900.0, "low_cut_hz", "1000"),
            ("usb", &[], High, 100.0, "high_cut_hz", "1500"),
            ("lsb", &[], High, 500.0, "low_cut_hz", "0"),
            ("lsb", &[], Low, -9e3, "high_cut_hz", "6000"),
            ("usb", &[("detector", "CW")], High, 170.0, "cw_width_hz", "250"),
            ("lsb", &[("detector", "CW")], Low, -400.0, "cw_width_hz", "1000"),
            (SW, &[("demod", "am")], High, 2_500.0, "bandwidth", "5000"),
            (SW, &[("demod", "am")], High, 0.0, "bandwidth", "100"),
            (SW, &[("demod", "usb")], High, 2_600.0, "bandwidth", "2400"),
            (SW, &[("demod", "lsb")], Low, -2_600.0, "bandwidth", "2400"),
            (SW, &[("demod", "cw")], High, 200.0, "bandwidth", "400"),
            (SW, &[("demod", "cw")], Low, -900.0, "bandwidth", "1300"),
            // the channel of the receiver beside the line
            (SW, &[("demod", "am"), ("channel", "2000")], High, 4_500.0, "bandwidth", "5000"),
            (SW, &[("demod", "am"), ("channel", "2000")], Low, -500.0, "bandwidth", "5000"),
            (SW, &[("demod", "lsb"), ("channel", "-3000")], Low, -5_600.0, "bandwidth", "2400"),
        ] {
            if !cfg!(feature = "all") && crate::registry::info(ModeId(mode)).is_none() {
                continue;
            }
            let p = params(mode, sets);
            assert_eq!(value_at(ModeId(mode), &p, side, at), Some((key.into(), value.into())), "{mode} {sets:?} {side:?} {at}");
        }
    }

    /// The receiver takes the value, and the marker then has its edge at the place.
    #[test]
    fn the_marker_goes_where_the_edge_was_put() {
        for (mode, sets, side, at) in [
            ("am", &[][..], Low, -2_000.0),
            ("fm", &[], High, 60e3),
            ("simplex_fm", &[], Low, -12_500.0),
            ("nfm", &[("width", "25 kHz")], High, 5_000.0),
            ("usb", &[], High, 2_000.0),
            ("usb", &[], Low, 500.0),
            ("lsb", &[], High, -500.0),
            ("lsb", &[], Low, -2_000.0),
            ("shortwave", &[("demod", "am")], High, 3_000.0),
            ("shortwave", &[("demod", "usb")], High, 3_000.0),
            ("shortwave", &[("demod", "lsb")], Low, -3_000.0),
            ("shortwave", &[("demod", "cw")], Low, -400.0),
            ("shortwave", &[("demod", "usb"), ("channel", "2000")], High, 5_000.0),
            ("shortwave", &[("demod", "am"), ("channel", "-9000")], High, -6_000.0),
        ] {
            if !cfg!(feature = "all") && crate::registry::info(ModeId(mode)).is_none() {
                continue;
            }
            let mut rx = crate::registry::receiver(ModeId(mode)).unwrap();
            for (k, v) in sets {
                rx.set_param(k, v).unwrap();
            }
            let before = channel_band(ModeId(mode), &rx.params());
            let (k, v) = value_at(ModeId(mode), &rx.params(), side, at).unwrap();
            rx.set_param(&k, &v).unwrap();
            let (lo, hi) = channel_band(ModeId(mode), &rx.params());
            let (moved, other) = if side == Low { (lo, (hi, before.1)) } else { (hi, (lo, before.0)) };
            assert!((moved - at).abs() < 0.5, "{mode} {side:?}: {lo} {hi}");
            let alone = matches!(rule(ModeId(mode), &rx.params(), side).unwrap().how, How::Alone(_));
            assert_eq!(other.0 == other.1, alone, "{mode} {side:?}: the other edge {other:?}");
        }
    }

    #[test]
    fn the_reach_does_not_depend_on_the_width() {
        for (mode, narrow, want) in [
            ("am", &[("bandwidth_khz", "0.1")][..], 10e3),
            ("nfm", &[("bandwidth_khz", "1")], 20e3),
            ("usb", &[("low_cut_hz", "1000"), ("high_cut_hz", "1500")], 6e3),
            ("lsb", &[("high_cut_hz", "1500")], 6e3),
            ("usb", &[("detector", "CW"), ("cw_width_hz", "100")], 500.0),
            #[cfg(feature = "hf")]
            ("shortwave", &[("bandwidth", "100"), ("channel", "9000")], 10e3),
        ] {
            assert_eq!(reach(ModeId(mode), &params(mode, narrow)), Some(want), "{mode}");
        }
        assert_eq!(reach(ModeId("fm"), &params("fm", &[])), Some(100e3));
        #[cfg(feature = "ham")]
        assert_eq!(reach(ModeId("simplex_fm"), &params("simplex_fm", &[])), Some(12_500.0));
    }

    #[test]
    fn equally_near_widths_keep_the_receivers_order_and_units() {
        let mode = ModeId("simplex_fm");
        let mut p = Param {
            key: "width".into(),
            label: "Width".into(),
            value: "25 kHz".into(),
            kind: ParamKind::Choice(vec!["12.5 kHz".into(), "25 kHz".into()]),
        };
        let params = std::slice::from_ref(&p);
        assert_eq!(value_at(mode, params, High, 9_375.0), Some(("width".into(), "12.5 kHz".into())));
        assert_eq!(value_at(mode, params, Low, -9_376.0), Some(("width".into(), "25 kHz".into())));
        assert_eq!(reach(mode, params), Some(12_500.0));
        p.kind = ParamKind::Choice(vec![]);
        assert_eq!(reach(mode, &[p]), None);
    }

    #[test]
    fn only_a_live_width_can_be_dragged() {
        let both = |mode, sets: &[(&str, &str)]| [Low, High].map(|s| setting(ModeId(mode), &params(mode, sets), s).is_some());
        #[cfg(feature = "hf")]
        {
            assert_eq!(both("shortwave", &[("demod", "usb")]), [false, true]);
            assert_eq!(both("shortwave", &[("demod", "lsb")]), [true, false]);
        }
        for d in crate::registry::all() {
            let m = d.info.id.0;
            let can = matches!(m, "am" | "nfm" | "fm" | "simplex_fm" | "usb" | "lsb" | "shortwave");
            assert_eq!(both(m, &[]), [can; 2], "{m}");
        }
        #[cfg(feature = "tools")]
        assert_eq!(both("stl", &[("auto_width", "false")]), [false; 2]);
        // before the receiver is there
        assert_eq!(value_at(ModeId("am"), &[], High, 1e3), None);
    }
}
