// SPDX-License-Identifier: GPL-3.0-or-later

//! One snapshot at a time. The original RF centre stays with its result.
pub mod transponders;

use rusty_air_sdr_ipc::{Protocol, configured_port};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;
use transponders::{Transponder, TransponderParams, detect_transponders};

const MAX_BINS: usize = 262_144;
const API: Protocol = Protocol {
    magic: *b"PSD1",
    max_request: 16 + 4 * MAX_BINS,
    max_reply: 4 << 20,
    timeout: Duration::from_secs(15),
};

type Detections = Result<Vec<Transponder>, String>;

fn validate(rate: f64, min_rs: f64, bins: usize) -> Result<(), String> {
    if !Search::supports(rate, bins) || !(10e3..=50e6).contains(&min_rs) {
        return Err("Invalid sample rate, symbol rate or spectrum size".into());
    }
    Ok(())
}

fn analyze(db: &[f32], rate: f64, min_rs: f64) -> Detections {
    validate(rate, min_rs, db.len())?;
    if db.iter().any(|v| v.is_finite() && v.abs() > 2000.0) {
        return Err("Spectrum outside supported dB range".into());
    }
    let params = TransponderParams {
        min_rs_hz: min_rs,
        ..Default::default()
    };
    Ok(detect_transponders(db, rate, &params))
}

fn handle(bytes: &[u8]) -> Detections {
    if bytes.len() < 16 || !bytes.len().is_multiple_of(4) {
        return Err("Expected rate, minimum symbol rate and spectrum bins".into());
    }
    let rate = f64::from_le_bytes(bytes[..8].try_into().unwrap());
    let min_rs = f64::from_le_bytes(bytes[8..16].try_into().unwrap());
    let db: Vec<_> = bytes[16..]
        .chunks_exact(4)
        .map(|v| f32::from_le_bytes(v.try_into().unwrap()))
        .collect();
    analyze(&db, rate, min_rs)
}

pub fn serve(port: u16) -> std::io::Result<()> {
    API.serve(port, handle)
}

/// Blocking client. The transport preserves non-finite bins for the detector's floor rule.
pub fn detect(db: &[f32], rate: f64, min_rs: f64) -> Detections {
    validate(rate, min_rs, db.len())?;
    let Some(port) = configured_port("RUSTYAIRSDR_ANALYSIS_PORT")? else {
        return analyze(db, rate, min_rs);
    };
    let mut body = Vec::with_capacity(16 + 4 * db.len());
    body.extend(rate.to_le_bytes());
    body.extend(min_rs.to_le_bytes());
    for bin in db {
        body.extend(bin.to_le_bytes());
    }
    let hits: Vec<Transponder> = API.request(port, &body)?;
    if hits.len() > db.len() / 4 {
        return Err("Too many transponders in service reply".into());
    }
    Ok(hits)
}

#[derive(Default)]
pub struct Search {
    pending: Option<(f64, Receiver<Detections>)>,
    result: Option<(f64, Vec<Transponder>)>,
}

impl Search {
    pub fn supports(rate: f64, bins: usize) -> bool {
        (1.0..=1e12).contains(&rate) && (256..=MAX_BINS).contains(&bins)
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn result(&self) -> Option<(f64, &[Transponder])> {
        self.result
            .as_ref()
            .map(|(center, hits)| (*center, hits.as_slice()))
    }

    pub fn start(
        &mut self,
        center: f64,
        db: &[f32],
        rate: f64,
        min_rs: f64,
        done: impl FnOnce() + Send + 'static,
    ) -> Result<(), String> {
        if self.busy() {
            return Err("Search already running".into());
        }
        validate(rate, min_rs, db.len())?;
        let db = db.to_vec();
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("transponders".into())
            .spawn(move || {
                let _ = tx.send(detect(&db, rate, min_rs));
                done();
            })
            .map_err(|e| e.to_string())?;
        self.pending = Some((center, rx));
        self.result = None;
        Ok(())
    }

    pub fn poll(&mut self) -> Result<(), String> {
        let Some((center, rx)) = self.pending.as_ref() else {
            return Ok(());
        };
        let center = *center;
        let outcome = match rx.try_recv() {
            Ok(found) => found,
            Err(TryRecvError::Empty) => return Ok(()),
            Err(TryRecvError::Disconnected) => Err("Search stopped unexpectedly".into()),
        };
        self.pending = None;
        self.result = Some((center, outcome?));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_lengths_and_parameters() {
        for n in [0, 15, 16, 17] {
            assert!(handle(&vec![0; n]).is_err());
        }
        for rate in [0.0, 1e-200, f64::NAN, f64::INFINITY] {
            assert!(analyze(&[0.0; 512], rate, 10e3).is_err());
        }
        assert!(validate(1e6, 10e3, MAX_BINS + 1).is_err());
    }

    #[test]
    fn single_flight_retains_original_center() {
        let mut search = Search::default();
        let (tx, rx) = mpsc::channel();
        search
            .start(123.0, &[-80.0; 512], 2e6, 10e3, move || {
                tx.send(()).unwrap()
            })
            .unwrap();
        assert!(search.start(456.0, &[], 2e6, 10e3, || {}).is_err());
        rx.recv_timeout(Duration::from_secs(20)).unwrap();
        search.poll().unwrap();
        assert_eq!(search.result(), Some((123.0, &[][..])));
        assert!(!search.busy());
    }
}
