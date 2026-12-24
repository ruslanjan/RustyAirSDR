// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The tables of a plugin over a reset and a failure, and the log lines about them.

mod common;

use common::{TempDir, mode_manifest, wat_module};
use rusty_air_sdr_core::{Complex32, Receiver, RxOutput};
use rusty_air_sdr_plugin::{LOG_TARGET, Plugin, WasmReceiver};
use std::sync::Mutex;

/// The log lines of this test program: target and text.
static LINES: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

struct Lines;

impl log::Log for Lines {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }
    fn log(&self, r: &log::Record<'_>) {
        LINES.lock().unwrap().push((r.target().to_owned(), r.args().to_string()));
    }
    fn flush(&self) {}
}

/// A plugin that defines the table "t" in `open`. Each `process` writes a log line and gives a row
/// to "t" and to "u", which is not defined; with one sample it traps after that.
fn receiver(id: &str) -> (TempDir, WasmReceiver) {
    let wasm = wat_module(
        r#"
  (import "rusty_air_sdr" "log" (func $log (param i32 i32 i32)))
  (import "rusty_air_sdr" "table_define" (func $define (param i32 i32 i32 i32 i32 i32)))
  (import "rusty_air_sdr" "table_row" (func $row (param i32 i32 i32 i32)))
  (memory (export "memory") 2)
  (data (i32.const 16) "t") (data (i32.const 17) "u") (data (i32.const 18) "hello")
  (func (export "rusty_air_sdr_abi") (result i32) (i32.const 1))
  (func (export "rusty_air_sdr_alloc") (param i32) (result i32) (i32.const 65536))
  (func (export "rusty_air_sdr_mode_open") (param i32 f64) (result i32)
    (call $define (i32.const 16) (i32.const 1) (i32.const 16) (i32.const 1) (i32.const 18) (i32.const 5))
    (i32.const 0))
  (func (export "rusty_air_sdr_mode_process") (param $iq i32) (param $n i32)
    (call $log (i32.const 2) (i32.const 18) (i32.const 5))
    (call $row (i32.const 16) (i32.const 1) (i32.const 18) (i32.const 5))
    (call $row (i32.const 17) (i32.const 1) (i32.const 18) (i32.const 5))
    (if (i32.eq (local.get $n) (i32.const 1)) (then unreachable)))"#,
    );
    let t = TempDir::new("tables");
    let dir = t.plugin(id, &mode_manifest(id), Some(&wasm));
    let rx = Plugin::load(&dir).unwrap().receiver(0).unwrap();
    (t, rx)
}

fn rows(rx: &mut WasmReceiver, samples: usize) -> Vec<(String, usize)> {
    let mut out = RxOutput::default();
    rx.process(&vec![Complex32::default(); samples], &mut out);
    out.tables.iter().map(|t| (t.key.clone(), t.rows.len())).collect()
}

fn tables_and_log_lines(id: &str) {
    let _ = log::set_logger(&Lines);
    log::set_max_level(log::LevelFilter::Debug);
    let (_t, mut rx) = receiver(id);
    let t = |n: usize| [("t".to_owned(), n)];
    assert_eq!(rows(&mut rx, 8), t(1));
    assert_eq!(rows(&mut rx, 8), t(2));
    rx.reset();
    // with no new call of the plugin, the table is there and empty
    assert_eq!(rx.flush().tables.iter().map(|t| (t.columns.len(), t.rows.len())).collect::<Vec<_>>(), [(1, 0)]);
    assert_eq!(rows(&mut rx, 8), t(1), "the rows of before the reset are gone");
    // the plugin fails; the reset starts a new instance, which begins with an empty table
    rows(&mut rx, 1);
    assert!(rx.error().contains("trap"), "{}", rx.error());
    rx.reset();
    assert_eq!(rx.error(), "");
    assert_eq!(rows(&mut rx, 8), t(1));

    let name = format!("plugin {id}: ");
    let lines: Vec<String> = LINES.lock().unwrap().iter().filter(|l| l.0 == LOG_TARGET).filter_map(|l| l.1.strip_prefix(&name).map(str::to_owned)).collect();
    assert_eq!(lines.iter().filter(|l| *l == "hello").count(), 5);
    // one warning for the key in each of the two instances, not one for each row
    let warnings: Vec<_> = lines.iter().filter(|l| l.contains("table \"u\"") && l.contains("table_define")).collect();
    assert_eq!(warnings.len(), 2, "{lines:?}");
}

fn tables_stay_and_a_missing_table_is_in_the_log() {
    // each runtime has its own plugin id: the two tests share the log
    tables_and_log_lines(&format!("t_{}", rusty_air_sdr_plugin::Runtime::selected().name()));
}

on_each_runtime!(tables_stay_and_a_missing_table_is_in_the_log);
