// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The JSON-lines export of the Decodes table.

use super::DecodePanel;
use crate::format::{iso_utc, unix_seconds};
use rusty_air_sdr_core::{Decode, rawhex};
use serde_json::{Map, Value, json};
use std::io::Write;

/// One decode as a JSON object (one line of the export).
/// With `raw`, also the raw bytes as hex (`raw_hex`), when the decode has them.
pub fn to_json(d: &Decode, raw: bool) -> Value {
    let fields: Map<String, Value> = d
        .fields
        .iter()
        .map(|(k, v)| (k.clone(), Value::String(v.clone())))
        .collect();
    let mut o = json!({
        "time": iso_utc(d.time),
        "unix": unix_seconds(d.time),
        "mode": rusty_air_sdr_modes::registry::name(d.mode),
        "summary": d.summary,
        "fields": fields,
    });
    if let Some((lat, lon)) = d.position {
        o["position"] = json!({ "lat": lat, "lon": lon });
    }
    if raw && let Some(b) = d.raw_bytes() {
        o["raw_hex"] = Value::String(rawhex::to_hex(&b));
    }
    o
}

/// Write rows as JSON lines. Returns the count written.
pub fn write_json_lines<'a>(
    out: &mut impl Write,
    rows: impl IntoIterator<Item = &'a Decode>,
    raw: bool,
) -> std::io::Result<usize> {
    let mut n = 0;
    for d in rows {
        serde_json::to_writer(&mut *out, &to_json(d, raw))?;
        out.write_all(b"\n")?;
        n += 1;
    }
    Ok(n)
}

impl DecodePanel {
    /// Save the shown rows; `raw`: with the raw bytes of each decode as hex (`raw_hex`).
    pub fn export(&mut self, raw: bool) {
        let Some(path) = crate::filedlg::FileDialog::new()
            .set_title("Export decodes")
            .set_file_name("rusty-air-sdr-decodes.jsonl")
            .add_filter("JSON lines", &["jsonl", "json"])
            .save_file()
        else {
            return;
        };
        self.visible();
        let (log, ids) = (&self.log, &self.cache.ids);
        let result = std::fs::File::create(&path).and_then(|f| {
            let mut w = std::io::BufWriter::new(f);
            let n = write_json_lines(
                &mut w,
                ids.iter().filter_map(|&id| log.find(id)).map(|r| &r.decode),
                raw,
            )?;
            w.flush()?;
            Ok(n)
        });
        self.message = Some(match crate::filedlg::written(&path, result) {
            Ok(n) => (format!("Exported {n} rows to {}", path.display()), false),
            Err(e) => (format!("Export failed: {e}"), true),
        });
    }
}
