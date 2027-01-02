// SPDX-License-Identifier: GPL-3.0-or-later

//! Start an independent service and compare its answers with the embedded detector.
use rusty_air_sdr_analysis::transponders::{TransponderParams, detect_transponders};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};

struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn separate_process_matches_embedded() {
    let mut child = Running(
        Command::new(env!("CARGO_BIN_EXE_rustyairsdr-analysis"))
            .arg("0")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut address = String::new();
    BufReader::new(child.0.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    let addr: std::net::SocketAddr = address.trim().parse().unwrap();
    assert!(addr.ip().is_loopback());
    // A mismatched client cannot dispatch a request or stop the server.
    TcpStream::connect(addr)
        .unwrap()
        .write_all(b"UPD1\0\0\0\0")
        .unwrap();
    let client = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "client_fixture", "--nocapture"])
        .env("RUSTYAIRSDR_ANALYSIS_PORT", addr.port().to_string())
        .env("RUSTYAIRSDR_TEST_CHILD", "1")
        .status()
        .unwrap();
    assert!(client.success());
}

#[test]
fn client_fixture() {
    if std::env::var_os("RUSTYAIRSDR_TEST_CHILD").is_none() {
        return;
    }
    let params = TransponderParams {
        min_rs_hz: 100e3,
        ..Default::default()
    };
    for n in [4096, 8192, 65536] {
        let mut db = vec![-90.0; n];
        db[n * 3 / 5..n * 4 / 5].fill(-40.0);
        db[0] = f32::NAN;
        let start = std::time::Instant::now();
        let local = detect_transponders(&db, 2e6, &params);
        let embedded = start.elapsed();
        let start = std::time::Instant::now();
        let remote = rusty_air_sdr_analysis::detect(&db, 2e6, params.min_rs_hz).unwrap();
        eprintln!(
            "{n} bins: embedded {embedded:?}, process {:?}",
            start.elapsed()
        );
        assert_eq!(local.len(), 1);
        assert_eq!(local.len(), remote.len());
        let (a, b) = (local[0], remote[0]);
        assert_eq!(a.clipped, b.clipped);
        for diff in [
            a.center_hz - b.center_hz,
            a.bw_hz - b.bw_hz,
            a.rs_hz - b.rs_hz,
            a.roll_off - b.roll_off,
            a.level_db - b.level_db,
            a.snr_db - b.snr_db,
        ] {
            assert!(diff.abs() < 1e-7);
        }
    }
}
