// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The effective passband of a receiver and the settings that change its width while running.

use rusty_air_sdr_core::{Hz, ModeId, Param, ParamKind};
use std::borrow::Cow;

/// Tuning step of a mode when clicking on the spectrum (from its bandwidth).
pub fn tuning_step(mode: ModeId) -> Hz {
    crate::registry::info(mode).map_or(1_000.0, |i| i.tuning_step())
}

/// The channel the mode listens to, as (low, high) edges relative to the
/// channel offset, in Hz. Used for the marker on the spectrum.
pub fn mode_band(mode: ModeId) -> (Hz, Hz) {
    crate::registry::info(mode).map_or((-5_000.0, 5_000.0), |i| i.band())
}

/// The effective edges in Hz relative to the dial. Mode-specific filters take precedence over
/// a generic width or sideband cuts. With no usable settings the receiver uses [`mode_band`].
pub fn channel_band(mode: ModeId, params: &[Param]) -> (Hz, Hz) {
    let (lo, hi) = mode_band(mode);
    if let Some(band) = of_mode(mode, params, (lo, hi)) {
        return band;
    }
    let num = |key: &str| params.iter().find(|p| p.key == key).and_then(|p| p.value.trim().parse::<f64>().ok()).filter(|v| v.is_finite());
    if let Some(khz) = num("bandwidth_khz").filter(|v| *v > 0.0) {
        let c = (lo + hi) / 2.0;
        return (c - khz * 500.0, c + khz * 500.0);
    }
    if let Some(high) = num("high_cut_hz").filter(|v| *v >= 1.0) {
        let low = num("low_cut_hz").unwrap_or(0.0).clamp(0.0, high - 1.0);
        return if hi <= 0.0 { (-high, -low) } else { (low, high) };
    }
    (lo, hi)
}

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

/// The trimmed value of the first setting with this key.
pub fn text<'a>(params: &'a [Param], key: &str) -> Option<&'a str> {
    params.iter().find(|p| p.key == key).map(|p| p.value.trim())
}

/// The number of a setting, also of a choice with a unit ("12.5 kHz", "8 MHz").
fn number(params: &[Param], key: &str) -> Option<f64> {
    text(params, key)?.split(' ').next()?.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// The edges of the channel (Hz from the tuned frequency) by the settings that are special to a mode. `band` is the
/// mode's own. `None`: the mode has none, or it is automatic.
fn of_mode(mode: ModeId, params: &[Param], band: (Hz, Hz)) -> Option<(Hz, Hz)> {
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

    #[test]
    fn bands_are_ordered() {
        for d in crate::registry::all() {
            let m = d.info.id;
            let (lo, hi) = mode_band(m);
            assert!(lo < hi, "{m:?}");
            assert!(tuning_step(m) > 0.0);
        }
        assert_eq!(tuning_step(ModeId("fm")), 10_000.0);
        assert_eq!(tuning_step(ModeId("usb")), 100.0);
        assert_eq!(tuning_step(ModeId("adsb")), 100_000.0);
        assert_eq!(mode_band(ModeId("lsb")), (-2_800.0, 0.0));
        assert_eq!(mode_band(ModeId("no-such-mode")), (-5_000.0, 5_000.0));
    }

    #[test]
    fn the_marker_follows_the_settings() {
        let p = |k: &str, v: &str| Param { key: k.into(), label: k.into(), value: v.into(), kind: ParamKind::Text };
        assert_eq!(channel_band(ModeId("nfm"), &[]), (-6_250.0, 6_250.0));
        assert_eq!(channel_band(ModeId("nfm"), &[p("bandwidth_khz", "25")]), (-12_500.0, 12_500.0));
        assert_eq!(channel_band(ModeId("nfm"), &[p("bandwidth_khz", "x")]), (-6_250.0, 6_250.0));
        let cuts = [p("low_cut_hz", "100"), p("high_cut_hz", "2400")];
        assert_eq!(channel_band(ModeId("usb"), &cuts), (100.0, 2_400.0));
        assert_eq!(channel_band(ModeId("lsb"), &cuts), (-2_400.0, -100.0));
        // The two cuts must be at least 1 Hz apart even while a value is being edited.
        for invalid in ["NaN", "inf", "-1", "0.5"] {
            assert_eq!(channel_band(ModeId("lsb"), &[p("high_cut_hz", invalid)]), mode_band(ModeId("lsb")));
        }
    }

    /// The settings of the real receiver of a mode, some of them changed.
    fn params(mode: &'static str, sets: &[(&str, &str)]) -> Vec<Param> {
        let mut rx = crate::registry::receiver(ModeId(mode)).unwrap();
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
            if !cfg!(feature = "all") && crate::registry::info(ModeId(mode)).is_none() {
                continue;
            }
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
            if !cfg!(feature = "all") && crate::registry::info(ModeId(mode)).is_none() {
                continue;
            }
            assert_eq!(channel_band(ModeId(mode), &params(mode, sets)), mode_band(ModeId(mode)), "{mode}");
        }
        // with its first settings a mode has its own band (the sideband modes begin at 200 Hz)
        for d in crate::registry::all().iter().filter(|d| !matches!(d.info.id.0, "usb" | "lsb")) {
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
        assert_eq!(keys("fm", &[]), ["bandwidth_khz"]);
        #[cfg(feature = "ham")]
        assert_eq!(keys("simplex_fm", &[]), ["width"]);
        #[cfg(feature = "tv")]
        assert!(keys("dvb", &[]).is_empty());
    }

    #[cfg(feature = "hf")]
    #[test]
    fn shortwave_controls_follow_the_demodulator() {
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
    }
}
