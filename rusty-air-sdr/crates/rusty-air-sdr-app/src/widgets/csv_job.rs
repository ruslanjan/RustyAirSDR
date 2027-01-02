// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Each panel can have one export in flight. Only the local file writer knows
//! the chosen path. Wait for a complete CSV before opening the destination.
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};

type Notice = (String, bool);

#[derive(Default)]
pub(crate) struct CsvJob(Option<Receiver<Notice>>);

impl CsvJob {
    pub(crate) fn busy(&self) -> bool {
        self.0.is_some()
    }

    pub(crate) fn hint(&self) -> &'static str {
        if self.busy() {
            "Wait for the current export to finish."
        } else {
            "No rows to export."
        }
    }

    pub(crate) fn start(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        description: String,
        render: impl FnOnce() -> Result<String, String> + Send + 'static,
    ) -> Option<Notice> {
        if self.busy() {
            return Some((self.hint().into(), false));
        }
        let (tx, rx) = sync_channel(1);
        let ctx = ctx.clone();
        let out = path.clone();
        let task = std::thread::Builder::new()
            .name("csv-export".into())
            .spawn(move || {
                let result =
                    render().and_then(|csv| rusty_air_sdr_core::files::write_atomic(&out, csv.as_bytes()).map_err(|e| e.to_string()));
                let notice = match crate::filedlg::written(&out, result) {
                    Ok(()) => (format!("{description} to {}", out.display()), false),
                    Err(e) => (format!("Export failed. {e}"), true),
                };
                let _ = tx.send(notice);
                ctx.request_repaint();
            });
        match task {
            Ok(_) => {
                self.0 = Some(rx);
                Some(("Exporting…".into(), false))
            }
            Err(e) => {
                let _ = crate::filedlg::written(&path, Err::<(), _>(&e));
                Some((format!("Could not start export. {e}"), true))
            }
        }
    }

    pub(crate) fn poll(&mut self) -> Option<Notice> {
        let notice = match self.0.as_ref()?.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => ("Export worker stopped.".into(), true),
            Ok(result) => result,
        };
        self.0 = None;
        Some(notice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait(job: &mut CsvJob) -> Notice {
        let end = Instant::now() + Duration::from_secs(4);
        loop {
            if let Some(notice) = job.poll() {
                return notice;
            }
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn service_failure_preserves_previous_file_and_allows_retry() {
        let mut job = CsvJob::default();
        let ctx = egui::Context::default();
        let path = std::env::temp_dir().join(format!("rusty-csv-{}.csv", std::process::id()));
        std::fs::write(&path, "old").unwrap();
        job.start(&ctx, path.clone(), "Saved".into(), || {
            Err("service unavailable".into())
        });
        assert!(wait(&mut job).1);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "old");
        job.start(&ctx, path.clone(), "Saved".into(), || Ok("new".into()));
        assert!(job.busy());
        assert!(!wait(&mut job).1);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
        std::fs::remove_file(path).unwrap();
    }
}
