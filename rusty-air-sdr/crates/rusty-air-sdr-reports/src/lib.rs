// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Render a snapshot of displayed fields as CSV. Only the caller knows the
//! destination. Standalone and embedded renderers share the same formatting.
use rusty_air_sdr_core::TableOut;
use rusty_air_sdr_ipc::{Protocol, configured_port};
use serde::{Serialize, Serializer};
use std::io::{self, Write};
use std::sync::Arc;
use std::time::Duration;

const PORT: &str = "RUSTYAIRSDR_REPORTS_PORT";
const API: Protocol = Protocol {
    magic: *b"CSV1",
    max_request: 4 << 20,
    max_reply: 8 << 20,
    timeout: Duration::from_secs(10),
};
const HEADER: &str =
    "start_utc,mode,name,from,to,length_s,events,state,errors_pct,keep,note,tags\n";

/// Display-ready cells in the order of the Calls CSV header.
pub type CallRow = [String; 12];
type Table = (String, Vec<String>, Vec<Vec<String>>);

fn cell(out: &mut String, text: &str) {
    if !text.contains([',', '"', '\n', '\r']) {
        out.push_str(text);
        return;
    }
    out.push('"');
    for ch in text.chars() {
        if ch == '"' {
            out.push('"');
        }
        out.push(ch);
    }
    out.push('"');
}

fn row(out: &mut String, cells: &[String]) {
    for (i, text) in cells.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        cell(out, text);
    }
    out.push('\n');
}

/// Header, then the supplied calls in their original order.
pub fn calls_csv(rows: &[CallRow]) -> String {
    let mut out = HEADER.to_owned();
    for cells in rows {
        row(&mut out, cells);
    }
    out
}

fn table(out: &mut String, title: &str, columns: &[String], rows: &[Vec<String>]) {
    if !out.is_empty() {
        out.push('\n');
    }
    cell(out, title);
    out.push('\n');
    row(out, columns);
    for cells in rows {
        row(out, cells);
    }
}

/// Title, column names and rows for each table. Empty tables retain their headers.
pub fn tables_csv(tables: &[Arc<TableOut>]) -> String {
    let mut out = String::new();
    for t in tables {
        table(&mut out, &t.title, &t.columns, &t.rows);
    }
    out
}

// Stop serialization at the limit, even for a single very large text field.
// The generic IPC layer enforces its own bounds on incoming and outgoing frames.
struct Request(Vec<u8>);

impl Write for Request {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > API.max_request - self.0.len() {
            return Err(io::Error::other(
                "CSV request exceeds 4 MiB. Export fewer rows or use embedded reports.",
            ));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn encode<T: Serialize>(kind: u8, items: impl Iterator<Item = T>) -> Result<Vec<u8>, String> {
    let mut body = Request(vec![kind]);
    serde_json::Serializer::new(&mut body)
        .collect_seq(items)
        .map_err(|e| e.to_string())?;
    Ok(body.0)
}

fn encode_tables(tables: &[Arc<TableOut>]) -> Result<Vec<u8>, String> {
    // Only displayed values cross the socket. Omit the internal replacement key.
    encode(b'T', tables.iter().map(|t| (&t.title, &t.columns, &t.rows)))
}

/// Blocking. Invoke on an export worker.
pub fn export_calls(rows: &[CallRow]) -> Result<String, String> {
    let Some(port) = configured_port(PORT)? else {
        return Ok(calls_csv(rows));
    };
    let csv: String = API.request(port, &encode(b'C', rows.iter())?)?;
    if !csv.starts_with(HEADER) || !csv.ends_with('\n') {
        return Err("Invalid Calls CSV reply".into());
    }
    Ok(csv)
}

/// Blocking. Invoke on an export worker.
pub fn export_tables(tables: &[Arc<TableOut>]) -> Result<String, String> {
    let Some(port) = configured_port(PORT)? else {
        return Ok(tables_csv(tables));
    };
    let csv: String = API.request(port, &encode_tables(tables)?)?;
    if csv.is_empty() != tables.is_empty() || (!csv.is_empty() && !csv.ends_with('\n')) {
        return Err("Invalid table CSV reply".into());
    }
    Ok(csv)
}

fn render(bytes: &[u8]) -> Result<String, String> {
    match bytes.split_first() {
        Some((b'C', data)) => {
            let rows: Vec<CallRow> =
                serde_json::from_slice(data).map_err(|_| "Invalid call rows")?;
            Ok(calls_csv(&rows))
        }
        Some((b'T', data)) => {
            let tables: Vec<Table> =
                serde_json::from_slice(data).map_err(|_| "Invalid table rows")?;
            let mut out = String::new();
            for (title, columns, rows) in tables {
                table(&mut out, &title, &columns, &rows);
            }
            Ok(out)
        }
        _ => Err("Unknown CSV request".into()),
    }
}

pub fn serve(port: u16) -> io::Result<()> {
    API.serve(port, render)
}

#[cfg(test)]
mod tests;
