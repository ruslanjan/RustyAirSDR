// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The fields of `plugin.toml` that this program knows. A field that it does not know is
//! ignored, so that a plugin for a later version still loads. Most of the time it is a
//! spelling mistake (`samplerate`, `[[modes]]`), so each one gives a warning.

use toml::{Table, Value};

const PLUGIN: &[&str] = &[
    "abi", "id", "name", "version", "author", "license", "description", "wasm", "memory_mb", "mode", "codec",
    "signature",
];
const MODE: &[&str] = &[
    "id", "name", "group", "blurb", "default_frequency", "sample_rate", "source_rate", "bandwidth", "band_center",
    "audio", "keys", "param",
];
const PARAM: &[&str] = &["key", "label", "kind", "default", "min", "max", "options"];
const CODEC: &[&str] = &["id", "name", "sample_rate"];
const SIGNATURE: &[&str] = &[
    "name", "mode", "family", "modulation", "also", "rates", "bandwidth", "deviation", "duty", "burst_ms",
    "period_ms", "bands", "note",
];
/// The most warnings for one manifest.
const MAX_WARNINGS: usize = 32;

/// One warning for each field of the manifest text that the program does not know.
pub fn unknown_fields(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(t) = text.parse::<Table>() else { return out };
    check(&t, PLUGIN, "", &mut out);
    for (key, fields) in [("mode", MODE), ("codec", CODEC), ("signature", SIGNATURE)] {
        for (n, e) in entries(&t, key) {
            check(e, fields, &format!("{key} {n}: "), &mut out);
            if key == "mode" {
                for (k, p) in entries(e, "param") {
                    check(p, PARAM, &format!("{key} {n}: setting {k}: "), &mut out);
                }
            }
        }
    }
    out.truncate(MAX_WARNINGS);
    out
}

/// The tables of the list `key`, with their numbers from 1.
fn entries<'a>(t: &'a Table, key: &str) -> impl Iterator<Item = (usize, &'a Table)> {
    let list = t.get(key).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    list.iter().enumerate().filter_map(|(i, v)| Some((i + 1, v.as_table()?)))
}

fn check(t: &Table, known: &[&str], place: &str, out: &mut Vec<String>) {
    for key in t.keys().filter(|k| !known.contains(&k.as_str())) {
        // the same letters without `_`, capitals and a last `s` are the same word
        let plain = |s: &str| {
            let s: String = s.chars().filter(char::is_ascii_alphanumeric).collect();
            s.to_ascii_lowercase().trim_end_matches('s').to_owned()
        };
        let hint = known
            .iter()
            .find(|k| plain(k) == plain(key))
            .map_or(String::new(), |k| format!(" Did you mean \"{k}\"?"));
        let key = crate::output::clean(key, 64);
        out.push(format!("{place}the field \"{key}\" is not known and is ignored.{hint}"));
    }
}
