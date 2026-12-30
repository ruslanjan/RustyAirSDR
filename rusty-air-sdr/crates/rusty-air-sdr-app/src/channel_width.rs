// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Which settings of a mode are the width of its channel: for the marker on the spectrum, and for the control that
//! works while it is moved. No egui here.

use rusty_air_sdr_core::{Hz, ModeId, Param, ParamKind};
use std::borrow::Cow;

/// The settings that move the edges of the receiver's filter and nothing else. The receiver goes over to the new
/// filter without a click (`live.rs` in the dsp crate), so a control of one of them sends while it is held.
/// Any other setting can start a receiver again, and is sent when the control is let go.
pub fn is_live(mode: ModeId, key: &str) -> bool {
    match mode.0 {
        "am" | "nfm" | "fm" => key == "bandwidth_khz",
        "simplex_fm" => key == "width",
        "usb" | "lsb" => matches!(key, "low_cut_hz" | "high_cut_hz" | "cw_width_hz"),
        "shortwave" => key == "bandwidth",
        _ => false,
    }
}

/// The live settings that the receiver uses now: a sideband receiver has two cuts for voice and one width for CW.
pub fn in_use(mode: ModeId, params: &[Param]) -> Vec<Param> {
    let cw = text(params, "detector") == Some("CW");
    let used = |key: &str| match key {
        "low_cut_hz" | "high_cut_hz" => !cw,
        "cw_width_hz" => cw,
        _ => true,
    };
    shown(mode, params).iter().filter(|p| is_live(mode, &p.key) && used(&p.key)).cloned().collect()
}

/// The settings as their controls show them. Shortwave says 0 for "the default of the demodulator": here it is the
/// width that the receiver uses, and the control begins at its smallest one.
pub fn shown(mode: ModeId, params: &[Param]) -> Cow<'_, [Param]> {
    let mut all = Cow::Borrowed(params);
    if mode.0 == "shortwave"
        && let (Some(width), Some(i)) = (shortwave_width(params), params.iter().position(|p| p.key == "bandwidth"))
    {
        let p = &mut all.to_mut()[i];
        p.value = width.to_string();
        if let ParamKind::Float { min, .. } = &mut p.kind {
            *min = SHORTWAVE_MIN;
        }
    }
    all
}

/// The filters of shortwave are 100 Hz wide or more.
const SHORTWAVE_MIN: f64 = 100.0;

/// The filter that shortwave uses, Hz.
fn shortwave_width(params: &[Param]) -> Option<Hz> {
    let default = match text(params, "demod")? {
        "am" => 9_000.0,
        "usb" | "lsb" => 2_700.0,
        "cw" => 500.0,
        _ => return None,
    };
    Some(number(params, "bandwidth").filter(|v| *v > 0.0).unwrap_or(default).clamp(SHORTWAVE_MIN, 20_000.0))
}

/// Where the receiver listens, Hz from the tuned frequency: shortwave has a setting for it.
pub fn listens_at(mode: ModeId, params: &[Param]) -> Hz {
    if mode.0 == "shortwave" { number(params, "channel").unwrap_or(0.0) } else { 0.0 }
}

pub(crate) fn text<'a>(params: &'a [Param], key: &str) -> Option<&'a str> {
    params.iter().find(|p| p.key == key).map(|p| p.value.trim())
}

/// The number of a setting, also of a choice with a unit ("12.5 kHz", "8 MHz").
fn number(params: &[Param], key: &str) -> Option<f64> {
    text(params, key)?.split(' ').next()?.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// The edges of the channel (Hz from the tuned frequency) by the settings that are special to a mode. `band` is the
/// mode's own. `None`: the mode has none, or it is automatic.
pub fn of_mode(mode: ModeId, params: &[Param], band: (Hz, Hz)) -> Option<(Hz, Hz)> {
    let num = |key: &str| number(params, key).filter(|v| *v > 0.0);
    let around = |width: f64| (-width / 2.0, width / 2.0);
    let part = |k: f64| (band.0 * k, band.1 * k);
    match mode.0 {
        // CW: the filter is on the dial, on both sides
        "usb" | "lsb" if text(params, "detector") == Some("CW") => num("cw_width_hz").map(around),
        "simplex_fm" => num("width").map(|khz| around(khz * 1e3)),
        "shortwave" => {
            let width = shortwave_width(params)?;
            let at = listens_at(mode, params);
            // the voice band of a sideband begins at 200 Hz, and the CW filter ends 650 Hz below its note
            let (lo, hi) = match text(params, "demod")? {
                "usb" => (200.0, 200.0 + width),
                "lsb" => (-200.0 - width, -200.0),
                "cw" => ((-width / 2.0).max(-650.0), width / 2.0),
                _ => around(width),
            };
            Some((at + lo, at + hi))
        }
        // the width is of use only when it does not follow the signal
        "stl" if text(params, "auto_width") == Some("false") => num("channel_khz").map(|khz| around(khz * 1e3)),
        // the receiver divides its 48 kHz by a whole number
        "meteor_scatter" => num("bandwidth_hz").map(|hz| around(48e3 / (48e3 / hz).round().max(1.0))),
        // the carriers fill the same part of each channel; the mode's own band is for 8 MHz, and for 5 MHz in DVB-SH
        "dvb" | "tv_auto" | "dtmb" => num("bandwidth").map(|mhz| part(mhz / 8.0)),
        "dvb_sh" => num("bandwidth").map(|mhz| part(mhz / 5.0)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{channel_band, mode_band};

    /// The settings of the real receiver of a mode, some of them changed.
    fn params(mode: &'static str, sets: &[(&str, &str)]) -> Vec<Param> {
        let mut rx = rusty_air_sdr_modes::registry::receiver(ModeId(mode)).unwrap();
        for (k, v) in sets {
            rx.set_param(k, v).unwrap_or_else(|e| panic!("{mode} {k}={v}: {e}"));
        }
        rx.params()
    }

    #[test]
    fn the_marker_has_the_width_of_the_receiver() {
        for (mode, sets, want) in [
            ("am", &[("bandwidth_khz", "6")][..], (-3_000.0, 3_000.0)),
            ("nfm", &[("width", "25 kHz")], (-12_500.0, 12_500.0)),
            ("nfm", &[("bandwidth_khz", "8")], (-4_000.0, 4_000.0)),
            ("usb", &[("high_cut_hz", "2400")], (200.0, 2_400.0)),
            ("lsb", &[("low_cut_hz", "0")], (-3_000.0, 0.0)),
            ("usb", &[("detector", "CW")], (-250.0, 250.0)),
            ("lsb", &[("detector", "CW"), ("cw_width_hz", "100")], (-50.0, 50.0)),
            ("simplex_fm", &[("width", "25 kHz")], (-12_500.0, 12_500.0)),
            ("shortwave", &[("demod", "am")], (-4_500.0, 4_500.0)),
            ("shortwave", &[("demod", "am"), ("bandwidth", "6000")], (-3_000.0, 3_000.0)),
            ("shortwave", &[("demod", "usb")], (200.0, 2_900.0)),
            ("shortwave", &[("demod", "lsb"), ("bandwidth", "2000")], (-2_200.0, -200.0)),
            ("shortwave", &[("demod", "cw"), ("bandwidth", "2000")], (-650.0, 1_000.0)),
            // the receiver listens beside the tuned frequency
            ("shortwave", &[("demod", "am"), ("channel", "3000")], (-1_500.0, 7_500.0)),
            ("shortwave", &[("demod", "lsb"), ("channel", "-1000")], (-3_900.0, -1_200.0)),
            ("stl", &[("auto_width", "false"), ("channel_khz", "200")], (-100e3, 100e3)),
            ("meteor_scatter", &[("bandwidth_hz", "24000")], (-12e3, 12e3)),
            ("dvb", &[("bandwidth", "6 MHz")], (-2_853_750.0, 2_853_750.0)),
            ("tv_auto", &[("bandwidth", "8 MHz")], (-3.805e6, 3.805e6)),
            ("dtmb", &[("bandwidth", "6 MHz")], (-2_977_500.0, 2_977_500.0)),
            ("dvb_sh", &[("bandwidth", "1.7 MHz")], (-0.85e6, 0.85e6)),
        ] {
            let got = channel_band(ModeId(mode), &params(mode, sets));
            assert!((got.0 - want.0).abs() < 0.1 && (got.1 - want.1).abs() < 0.1, "{mode} {sets:?}: {got:?}, not {want:?}");
        }
    }

    #[test]
    fn a_width_that_is_automatic_or_only_of_the_sound_does_not_move_the_marker() {
        for (mode, sets) in [
            ("stl", &[("channel_khz", "200")][..]),
            ("dvb_sh", &[]),
            ("dtmb", &[("bandwidth", "auto")]),
            ("cquam", &[("width", "3000")]),
        ] {
            assert_eq!(channel_band(ModeId(mode), &params(mode, sets)), mode_band(ModeId(mode)), "{mode}");
        }
        // with its first settings a mode has its own band (the sideband modes begin at 200 Hz)
        for d in rusty_air_sdr_modes::registry::all().iter().filter(|d| !matches!(d.info.id.0, "usb" | "lsb")) {
            let m = d.info.id.0;
            assert_eq!(channel_band(d.info.id, &params(m, &[])), mode_band(d.info.id), "{m}");
        }
    }

    #[test]
    fn the_widths_in_use() {
        let keys = |mode, sets: &[(&str, &str)]| in_use(ModeId(mode), &params(mode, sets)).into_iter().map(|p| p.key).collect::<Vec<_>>();
        assert_eq!(keys("am", &[]), ["bandwidth_khz"]);
        assert_eq!(keys("nfm", &[]), ["bandwidth_khz"]);
        assert_eq!(keys("usb", &[]), ["low_cut_hz", "high_cut_hz"]);
        assert_eq!(keys("lsb", &[("detector", "CW")]), ["cw_width_hz"]);
        let sw = in_use(ModeId("shortwave"), &params("shortwave", &[("demod", "usb")]));
        assert_eq!((sw[0].key.as_str(), sw[0].value.as_str()), ("bandwidth", "2700"));
        // the same name and number in the Settings tab, and a width that is too small is the one in use
        for (sets, want) in [(&[("demod", "cw")][..], "500"), (&[("bandwidth", "50")], "100"), (&[("channel", "5000")], "9000")] {
            let p = params("shortwave", sets);
            let all = shown(ModeId("shortwave"), &p);
            let row = all.iter().find(|p| p.key == "bandwidth").unwrap();
            assert_eq!((row.label.as_str(), row.value.as_str()), ("Filter (Hz)", want));
            assert_eq!((&in_use(ModeId("shortwave"), &p)[0].label, &in_use(ModeId("shortwave"), &p)[0].value), (&row.label, &row.value));
        }
        assert_eq!(keys("fm", &[]), ["bandwidth_khz"]);
        assert_eq!(keys("simplex_fm", &[]), ["width"]);
        assert!(keys("dvb", &[]).is_empty());
    }
}
