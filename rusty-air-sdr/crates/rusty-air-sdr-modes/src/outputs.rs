// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What each mode gives besides sound: decodes, voice calls, running text, pictures, tables. The app shows a tab
//! for each kind that the mode gives, so this is known before any signal comes.
//!
//! `data/mode_outputs.tsv` is measured: the test `tab_survey` of `rusty-air-sdr-app` plays each mode's test signal to
//! its receiver and writes what came out. A new mode gets its line from there. A mode without a line (a plugin, a
//! mode with no test signal) counts as one that gives decodes; the app adds a tab for anything else once it comes.

use crate::registry;
use rusty_air_sdr_core::ModeId;
use std::collections::HashMap;
use std::sync::LazyLock;

/// The kinds of output of a mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Outputs {
    pub decodes: bool,
    /// Voice calls with who talks to whom.
    pub calls: bool,
    pub text: bool,
    pub images: bool,
    pub tables: bool,
}

const TABLE: &str = include_str!("../data/mode_outputs.tsv");

static ALL: LazyLock<HashMap<&'static str, Outputs>> = LazyLock::new(|| TABLE.lines().filter_map(parse_line).collect());

/// One line of the table: the id and the outputs as words ("decodes text"), or "-" for a mode that gives only sound.
fn parse_line(line: &'static str) -> Option<(&'static str, Outputs)> {
    if line.starts_with('#') {
        return None;
    }
    let (id, words) = line.split_once('\t')?;
    let mut o = Outputs::default();
    for w in words.split_whitespace() {
        match w {
            "decodes" => o.decodes = true,
            "calls" => o.calls = true,
            "text" => o.text = true,
            "images" => o.images = true,
            "tables" => o.tables = true,
            "-" => {}
            _ => return None,
        }
    }
    Some((id, o))
}

/// What `mode` gives, if it was measured.
pub fn measured(mode: ModeId) -> Option<Outputs> {
    ALL.get(mode.0).copied()
}

/// What `mode` gives. A mode that was not measured gives decodes, and pictures when it is a television or a weather
/// satellite mode.
pub fn of(mode: ModeId) -> Outputs {
    measured(mode).unwrap_or_else(|| {
        let group = registry::info(mode).map_or("", |i| i.group);
        Outputs { decodes: true, images: group == "TV" || group.starts_with("Weather Sats"), ..Outputs::default() }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_reads() {
        let rows = TABLE.lines().filter(|l| !l.starts_with('#')).count();
        assert_eq!(rows, ALL.len(), "each line is a comment or one mode, once");
        assert!(parse_line("x\tdecodes nonsense").is_none());
        assert_eq!(parse_line("am\t-"), Some(("am", Outputs::default())));
        assert!(of(ModeId("no such mode")).decodes);
    }

    /// The sensitivity table was measured on decodes: a mode in it by that rule gives decodes, however long it takes.
    #[test]
    fn modes_measured_by_their_decodes_give_decodes() {
        let rows = include_str!("../data/decode_thresholds.tsv").lines().filter(|l| !l.starts_with('#'));
        let wrong: Vec<_> = rows
            .map(|l| l.split('\t').collect::<Vec<_>>())
            .filter(|c| c.get(3) == Some(&"decodes") && ALL.get(c[0]).is_some_and(|o| !o.decodes))
            .map(|c| c[0])
            .collect();
        assert!(wrong.is_empty(), "no decodes in mode_outputs.tsv: {wrong:?}");
    }

    /// A new mode needs its line, and a line needs its mode.
    #[cfg(feature = "all")]
    #[test]
    fn every_mode_with_a_test_signal_is_in_the_table() {
        let missing: Vec<_> = registry::all().iter().filter(|d| d.generator.is_some() && measured(d.info.id).is_none()).map(|d| d.info.id.0).collect();
        assert!(missing.is_empty(), "run the tab_survey test of rusty-air-sdr-app for {missing:?}");
        let gone: Vec<_> = ALL.keys().filter(|id| registry::lookup(id).is_none()).collect();
        assert!(gone.is_empty(), "no such mode: {gone:?}");
    }
}
