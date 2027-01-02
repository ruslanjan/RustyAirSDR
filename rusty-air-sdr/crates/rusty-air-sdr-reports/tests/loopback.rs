// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Use a second test process to set its environment before startup. This
//! exercises the actual process and client without mutating test-runner state.
use rusty_air_sdr_core::TableOut;
use rusty_air_sdr_reports::{CallRow, calls_csv, export_calls, export_tables, tables_csv};
use std::io::{BufRead, BufReader};
use std::net::SocketAddrV4;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

struct Service(Child);
impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn standalone_matches_embedded() {
    if std::env::var_os("RUSTYAIRSDR_REPORTS_TEST_CHILD").is_some() {
        let mut row = CallRow::default();
        row[1] = "dmr".into();
        row[10] = "a \"quote\", then a line\n".into();
        let calls = [row];
        let tables = [Arc::new(TableOut {
            title: "Traffic".into(),
            columns: vec!["Name".into()],
            rows: vec![vec!["a,b".into()]],
            ..TableOut::default()
        })];
        assert_eq!(export_calls(&calls).unwrap(), calls_csv(&calls));
        assert_eq!(export_tables(&tables).unwrap(), tables_csv(&tables));
        return;
    }
    let mut server = Service(
        Command::new(env!("CARGO_BIN_EXE_rustyairsdr-reports"))
            .arg("0")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    BufReader::new(server.0.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let addr: SocketAddrV4 = line.trim().parse().unwrap();
    assert!(addr.ip().is_loopback());
    let result = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "standalone_matches_embedded"])
        .env("RUSTYAIRSDR_REPORTS_TEST_CHILD", "1")
        .env("RUSTYAIRSDR_REPORTS_PORT", addr.port().to_string())
        .status()
        .unwrap();
    assert!(result.success());
}
