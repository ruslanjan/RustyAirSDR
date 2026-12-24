// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What the receiver gives, on stdout and in files: decodes, text, tables and pictures.

use rusty_air_sdr_core::{Decode, ImageOut, TableOut, TextOut};
use rusty_air_sdr_modes::registry;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

/// Print decodes; false when stdout is closed (a pipe to `head`): stop quietly then.
pub fn emit(ds: Vec<Decode>, json: bool, count: &mut u64, out: &mut dyn Write) -> bool {
    for d in ds {
        *count += 1;
        let line = if json { json_line(&d) } else { text_line(&d) };
        if writeln!(out, "{line}").is_err() {
            return false;
        }
    }
    true
}

fn json_line(d: &Decode) -> String {
    let time = d
        .time
        .duration_since(UNIX_EPOCH)
        .map(|t| t.as_secs_f64())
        .unwrap_or(0.0);
    let fields: serde_json::Map<String, serde_json::Value> = d
        .fields
        .iter()
        .map(|(k, v)| (k.clone(), serde_json::Value::String(v.clone())))
        .collect();
    let mut v = serde_json::json!({
        "type": "decode",
        "mode": registry::name(d.mode),
        "id": d.mode.0,
        "time": time,
        "summary": d.summary,
        "fields": fields,
    });
    if let Some((lat, lon)) = d.position {
        v["lat"] = lat.into();
        v["lon"] = lon.into();
    }
    v.to_string()
}

fn text_line(d: &Decode) -> String {
    let mut s = format!("[{}] {}", registry::name(d.mode), d.summary);
    for (k, v) in &d.fields {
        s += &format!("  {k}={v}");
    }
    if let Some((lat, lon)) = d.position {
        s += &format!("  pos={lat:.5},{lon:.5}");
    }
    s
}

/// Print running text; false when stdout is closed.
pub fn emit_text(ts: Vec<TextOut>, json: bool, out: &mut dyn Write) -> bool {
    for t in ts {
        let line = if json {
            serde_json::json!({"type": "text", "channel": t.channel, "text": t.text}).to_string()
        } else {
            format!("[{}] {}", t.channel, t.text.trim_end_matches(['\r', '\n']))
        };
        if writeln!(out, "{line}").is_err() {
            return false;
        }
    }
    true
}

/// Print the latest version of each table.
pub fn emit_tables(tables: &[Arc<TableOut>], json: bool, out: &mut dyn Write) -> bool {
    for t in tables {
        let ok = if json {
            let v = serde_json::json!({
                "type": "table",
                "key": t.key,
                "title": t.title,
                "columns": t.columns,
                "rows": t.rows,
            });
            writeln!(out, "{v}").is_ok()
        } else {
            writeln!(out, "== {} ({} rows)", t.title, t.rows.len()).is_ok()
                && writeln!(out, "{}", t.columns.join(" | ")).is_ok()
                && t.rows
                    .iter()
                    .all(|r| writeln!(out, "{}", r.join(" | ")).is_ok())
        };
        if !ok {
            return false;
        }
    }
    true
}

/// Writes each new image of the snapshot as `<dir>/<key>.png`.
pub struct ImageSaver {
    dir: Option<PathBuf>,
    /// The image last written for each key.
    last: HashMap<String, Arc<ImageOut>>,
    pub written: u64,
    pub error: Option<String>,
}

impl ImageSaver {
    pub fn new(dir: Option<PathBuf>) -> ImageSaver {
        ImageSaver {
            dir,
            last: HashMap::new(),
            written: 0,
            error: None,
        }
    }

    pub fn save(&mut self, images: &[Arc<ImageOut>]) {
        let Some(dir) = &self.dir else { return };
        for img in images {
            if self.last.get(&img.key).is_some_and(|o| Arc::ptr_eq(o, img)) {
                continue;
            }
            self.last.insert(img.key.clone(), img.clone());
            let path = dir.join(format!("{}.png", file_stem(&img.key)));
            match write_png(&path, img) {
                Ok(()) => self.written += 1,
                Err(e) => self.error = Some(format!("{}: {e}", path.display())),
            }
        }
    }
}

/// A file name from an image key: letters, digits, '-' and '_' only.
pub fn file_stem(key: &str) -> String {
    let s: String = key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(100)
        .collect();
    if s.is_empty() { "image".into() } else { s }
}

fn write_png(path: &Path, img: &ImageOut) -> Result<(), String> {
    if !img.is_valid() {
        return Err("bad image size".into());
    }
    let f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), img.width, img.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(&img.rgba).map_err(|e| e.to_string())?;
    w.finish().map_err(|e| e.to_string())
}
