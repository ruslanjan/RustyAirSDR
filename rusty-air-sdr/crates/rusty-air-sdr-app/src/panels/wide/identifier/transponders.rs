// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;

impl Identifier {
    /// Draw the result against the spectrum that was searched, even after retuning.
    pub(super) fn transponders_ui(&mut self, ui: &mut Ui, cx: &PanelCtx<'_>) {
        let snap = cx.snapshot;
        if let Err(e) = self.tps.poll() {
            self.tp_error = Some(e);
        }
        let compact =
            crate::widgets::sheet::area(ui.ctx()).is_some() || ui.available_width() < 400.0;
        ui.horizontal_wrapped(|ui| {
            let busy = self.tps.busy();
            let (label, why) = if busy {
                (
                    "Finding transponders…",
                    "Wait for the current search to finish",
                )
            } else {
                (
                    "Find transponders",
                    "Start the radio or a recording and wait for a spectrum",
                )
            };
            let ready = TransponderSearch::supports(snap.sample_rate, snap.spectrum.len());
            if crate::widgets::act_button(ui, label, ready && !busy, why).clicked() {
                self.tp_page = 0;
                let ctx = ui.ctx().clone();
                self.tp_error = self
                    .tps
                    .start(
                        snap.picture().center,
                        &snap.spectrum,
                        snap.sample_rate,
                        self.tp_min_rs,
                        move || ctx.request_repaint(),
                    )
                    .err();
            }
            if compact && !busy && !ready {
                ui.label(why);
            }
            ui.label("narrowest");
            ui.add(
                egui::DragValue::new(&mut self.tp_min_rs)
                    .range(10e3..=50e6)
                    .speed(1e4)
                    .suffix(" Bd"),
            );
        });
        if let Some(error) = &self.tp_error {
            ui.colored_label(ui.visuals().error_fg_color,
                format!("Search failed. {error}. Check the spectrum and analysis service, then try again."));
        }
        if let Some((center, t)) = self.tps.result() {
            if t.is_empty() {
                ui.label("No transponder in the spectrum.");
                return;
            }
            let pages = t.len().div_ceil(PAGE_SIZE);
            if pages > 1 {
                ui.horizontal_wrapped(|ui| {
                    use crate::widgets::act_button;
                    if act_button(
                        ui,
                        "Previous",
                        self.tp_page > 0,
                        "Already on the first page",
                    )
                    .clicked()
                    {
                        self.tp_page -= 1;
                    }
                    if act_button(
                        ui,
                        "Next",
                        self.tp_page + 1 < pages,
                        "Already on the last page",
                    )
                    .clicked()
                    {
                        self.tp_page += 1;
                    }
                    ui.label(format!("{} of {pages}", self.tp_page + 1));
                });
            }
            if compact {
                for x in page(t, self.tp_page) {
                    ui.separator();
                    let edge = if x.clipped { " (edge)" } else { "" };
                    ui.monospace(format!(
                        "{} MHz · SNR {:.1} dB{edge}",
                        mhz(center + x.center_hz),
                        x.snr_db
                    ));
                    let roll = if x.roll_off > 0.0 {
                        format!("{:.2}", x.roll_off)
                    } else {
                        "-".into()
                    };
                    ui.label(format!(
                        "{} · {} · Roll-off {roll}",
                        sigid::rate_text(x.rs_hz),
                        sigid::hz_text(x.bw_hz)
                    ));
                }
                return;
            }
            egui::Grid::new("wide-tp-grid")
                .striped(true)
                .show(ui, |ui| {
                    for h in ["MHz", "Symbol rate", "Width", "Roll-off", "SNR"] {
                        ui.strong(h);
                    }
                    ui.end_row();
                    for x in page(t, self.tp_page) {
                        ui.monospace(mhz(center + x.center_hz));
                        ui.monospace(sigid::rate_text(x.rs_hz));
                        ui.monospace(sigid::hz_text(x.bw_hz));
                        ui.monospace(if x.roll_off > 0.0 {
                            format!("{:.2}", x.roll_off)
                        } else {
                            "-".into()
                        });
                        ui.monospace(format!(
                            "{:.1} dB{}",
                            x.snr_db,
                            if x.clipped { " (edge)" } else { "" }
                        ));
                        ui.end_row();
                    }
                });
        }
    }
}

const PAGE_SIZE: usize = 12;

fn page<T>(rows: &[T], number: usize) -> &[T] {
    let start = number.saturating_mul(PAGE_SIZE).min(rows.len());
    &rows[start..(start + PAGE_SIZE).min(rows.len())]
}

#[test]
fn dense_spectrum_keeps_render_work_bounded_and_every_row_reachable() {
    let data: Vec<_> = (0..16384).collect();
    let mut seen = Vec::new();
    for i in 0..data.len().div_ceil(PAGE_SIZE) {
        let shown = page(&data, i);
        assert!(shown.len() <= PAGE_SIZE);
        seen.extend_from_slice(shown);
    }
    assert_eq!(seen, data);
    assert!(page(&data, usize::MAX).is_empty());
}
