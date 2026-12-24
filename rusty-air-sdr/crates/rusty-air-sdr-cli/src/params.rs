// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! `--param key=value`: a setting that the mode refuses stops the run before it starts. Else the decodes would be those
//! of other settings than the user asked for.

use rusty_air_sdr_core::{ModeId, Param};
use rusty_air_sdr_modes::registry;

/// This mode starts a program of the user for its setting `command`: it is not started one more time for a check. A
/// setting that it refuses is still an error at the end of the run.
const STARTS_A_PROGRAM: ModeId = ModeId("plugins");

/// The settings in the order of the command line, each one accepted by a new receiver of `mode`.
pub fn checked(mode: ModeId, given: &[String]) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for p in given {
        let (k, v) = p.split_once('=').ok_or_else(|| format!("--param must be key=value, not \"{p}\""))?;
        out.push((k.trim().to_owned(), v.trim().to_owned()));
    }
    if out.is_empty() || mode == STARTS_A_PROGRAM {
        return Ok(out);
    }
    let Some(mut rx) = registry::receiver(mode) else { return Ok(out) };
    for (k, v) in &out {
        rx.set_param(k, v).map_err(|e| format!("--param {k}={v} is refused: {e}. {}", known(&rx.params())))?;
    }
    Ok(out)
}

fn known(params: &[Param]) -> String {
    if params.is_empty() {
        return "The mode has no settings".into();
    }
    let keys: Vec<&str> = params.iter().map(|p| p.key.as_str()).collect();
    format!("The settings of the mode: {}", keys.join(", "))
}
