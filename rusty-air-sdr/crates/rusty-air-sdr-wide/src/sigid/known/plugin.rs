// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Rows of the table that come from plugins (`docs/PLUGINS.md`, "Signatures").

use super::super::Mod;
use super::{Known, Sync, mb};
use rusty_air_sdr_core::extend::SignatureDef;

/// The class with this name of `rusty_air_sdr_core::extend::MODULATIONS`.
pub fn class(name: &str) -> Mod {
    match name {
        "carrier" => Mod::Carrier,
        "am" => Mod::Am,
        "fm" => Mod::Fm,
        "fsk2" => Mod::Fsk2,
        "fsk4" => Mod::Fsk4,
        "gmsk" => Mod::Gmsk,
        "bpsk" => Mod::Bpsk,
        "qpsk" => Mod::Qpsk,
        "pi4dqpsk" => Mod::Pi4Dqpsk,
        "psk8" => Mod::Psk8,
        "qam" => Mod::Qam,
        "ofdm" => Mod::Ofdm,
        "chirp" => Mod::Chirp,
        "pulse" => Mod::Pulse,
        _ => Mod::Unknown,
    }
}

fn text(s: &str) -> &'static str {
    Box::leak(s.to_owned().into_boxed_str())
}

fn numbers(v: Vec<f64>) -> &'static [f64] {
    Box::leak(v.into_boxed_slice())
}

/// The row of a plugin signature. The table is built one time, so the texts
/// of the row are kept for the life of the program.
pub fn known(d: &SignatureDef) -> Known {
    let module = class(&d.modulation);
    let mut bw = d.bandwidth.clone();
    if matches!(module, Mod::Am | Mod::Fm | Mod::Carrier) {
        // `score` takes the first width as the upper limit of these classes: that is the largest one
        bw.sort_by(|a, b| b.total_cmp(a));
    }
    Known {
        name: text(&d.name),
        mode_id: text(&d.mode),
        sub_id: "",
        family: text(&d.family),
        mods: d.also.iter().fold(mb(module), |m, c| m | mb(class(c))),
        module,
        rates: numbers(d.rates.clone()),
        bw: numbers(bw),
        dev_outer: d.deviation,
        duty: d.duty.min(2),
        burst_ms: d.burst_ms,
        period_ms: d.period_ms,
        sync: Sync::None,
        bands: numbers(d.bands.iter().flat_map(|b| [b.0, b.1]).collect()),
        note: text(&d.note),
        // a carrier that can be bursty is one tone keyed on and off (`hf_rules`)
        tones: u32::from(module == Mod::Carrier && d.duty != 1),
        tone_hz: 0.0,
        source: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_modulation_name_has_a_class() {
        for name in rusty_air_sdr_core::extend::MODULATIONS {
            assert_ne!(class(name), Mod::Unknown, "{name}");
        }
        assert_eq!(class("magic"), Mod::Unknown);
    }

    #[test]
    fn a_plugin_signature_becomes_a_row() {
        let d = SignatureDef {
            name: "My beacon".into(),
            mode: "my_mode".into(),
            family: "Plugins".into(),
            modulation: "fsk2".into(),
            also: vec!["gmsk".into()],
            rates: vec![1200.0, 2400.0],
            bandwidth: vec![12_500.0],
            deviation: 2400.0,
            duty: 2,
            burst_ms: 60.0,
            period_ms: 200.0,
            bands: vec![(433.0, 435.0), (868.0, 870.0)],
            note: "a note".into(),
        };
        let k = known(&d);
        assert_eq!(
            (k.name, k.mode_id, k.family, k.note),
            ("My beacon", "my_mode", "Plugins", "a note")
        );
        assert_eq!(k.module, Mod::Fsk2);
        assert_eq!(k.mods, mb(Mod::Fsk2) | mb(Mod::Gmsk));
        assert_eq!(k.rates, [1200.0, 2400.0]);
        assert_eq!(k.bands, [433.0, 435.0, 868.0, 870.0]);
        assert_eq!((k.duty, k.source, k.dev_outer), (2, 0, 2400.0));
    }
    /// Bursts of a carrier read as "one tone keyed on and off". That was counted against the row of a plugin, because
    /// the rule knew the built-in rows of keyed carriers by their names.
    #[test]
    fn a_keyed_carrier_fits_the_row_of_a_plugin() {
        let row = |modulation: &str, duty| {
            known(&SignatureDef {
                name: "My bursts".into(),
                modulation: modulation.into(),
                bandwidth: vec![50.0, 400.0],
                duty,
                ..SignatureDef::default()
            })
        };
        let f = super::super::super::Features { keyed: true, ..Default::default() };
        let got = |k: &Known| super::super::super::hf_rules(&f, k)[0].0;
        assert_eq!((got(&row("carrier", 2)), got(&row("carrier", 0))), (25.0, 25.0));
        assert_eq!((got(&row("carrier", 1)), got(&row("fsk2", 2))), (-10.0, -10.0));
        // the upper limit is the largest width; the widths of a data signal keep their order
        assert_eq!(row("carrier", 2).bw, [400.0, 50.0]);
        assert_eq!(row("fsk2", 2).bw, [50.0, 400.0]);
    }
}
