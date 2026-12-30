// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The format of "Record IQ": the list with "Auto" and what it takes now, the setting of older versions, and the
//! line about a recording that is empty.

use super::*;
use rusty_air_sdr_audio::iqrec::{FLOAT_RATE, IqRecStats, MAX_BYTES, auto_format, extension};
use rusty_air_sdr_core::{ModeId, SourceKind};
use rusty_air_sdr_engine::Snapshot;

/// The saved name of "Auto".
pub(super) const AUTO: &str = "auto";

pub(super) const IQ_FORMATS: &[(&str, IqFormat)] = &[
    ("cu8", IqFormat::Cu8),
    ("cs8", IqFormat::Cs8),
    ("cs16", IqFormat::CI16),
    ("cf32", IqFormat::CF32),
];

fn tip() -> String {
    let rate = if FLOAT_RATE >= 1e6 { format!("{} Msps", FLOAT_RATE / 1e6) } else { format!("{} ksps", FLOAT_RATE / 1e3) };
    format!("Auto keeps weak signals: cs8 only for a radio that gives 8 bits, else cf32 up to {rate} and cs16 above. A channel is never saved as cs8 by Auto.")
}

/// A recording that runs says that it is empty after so many seconds: a radio can begin with zeros.
const EMPTY_AFTER_S: f64 = 3.0;

/// The format of a saved name; None: Auto.
pub(super) fn named(s: &str) -> Option<IqFormat> {
    IQ_FORMATS.iter().find(|f| f.0 == s).map(|f| f.1)
}

/// The size of a recording: "46 MB/min".
fn size_text(f: IqFormat, rate: f64) -> String {
    let mb = f.bytes_per_sample() as f64 * rate * 60.0 / 1e6;
    if mb >= 1000.0 { format!("{:.1} GB/min", mb / 1000.0) } else { format!("{mb:.0} MB/min") }
}

/// What a recording lost because the storage could not keep up.
fn lost_text(q: &IqRecStats) -> Option<String> {
    let seconds = q.dropped as f64 / q.rate;
    (q.dropped > 0 && q.rate > 0.0)
        .then(|| format!("Lost {:.1} s of IQ: the storage is too slow. Use a smaller format or a lower sample rate.", seconds.max(0.1)))
}

/// Why a recording ended that nobody stopped.
fn limit_text(q: &IqRecStats) -> Option<String> {
    q.cap_reached.then(|| format!("The IQ recording ended at its size limit of {} GB.", MAX_BYTES >> 30))
}

/// A line that wants attention, as wide as the panel.
pub(super) fn warn(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).color(ui.visuals().warn_fg_color)).wrap());
}

impl RecSaved {
    /// Older versions had no Auto, and cs8 was what they began with: it becomes Auto. Another format was a choice.
    pub(super) fn take_old(mut self) -> Self {
        if let Some(old) = self.old_iq_format.take() {
            self.iq_format = if old == "cs8" { AUTO.into() } else { old };
        }
        self
    }
}

impl RecorderPanel {
    /// The rate of the samples that would be recorded now (0: not known).
    pub(super) fn iq_rate(&self, snap: &Snapshot, mode: ModeId) -> f64 {
        if self.s.iq_channel {
            rusty_air_sdr_modes::registry::info(mode).map_or(0.0, |i| i.sample_rate)
        } else {
            snap.sample_rate
        }
    }

    /// What Auto takes for the open radio (None: no radio is open).
    pub(super) fn auto_now(&self, snap: &Snapshot, mode: ModeId) -> Option<IqFormat> {
        let point = if self.s.iq_channel { IqTapPoint::Channel } else { IqTapPoint::Radio };
        let rate = self.iq_rate(snap, mode);
        snap.controls.filter(|_| rate > 0.0).map(|c| auto_format(c.bits, rate, point))
    }

    /// A weak signal can round to just 127 and 128 in cu8. Let the same
    /// source and channel rules as the recorder decide when to suggest Auto.
    fn iq_precision_warning(&self, snap: &Snapshot, mode: ModeId) -> Option<String> {
        let format = named(&self.s.iq_format)?;
        let auto = self.auto_now(snap, mode)?;
        (matches!(format, IqFormat::Cu8 | IqFormat::Cs8) && auto.bytes_per_sample() > format.bytes_per_sample())
            .then(|| format!("{} can lose weak signals. Choose Auto ({}) to keep them.", extension(format), extension(auto)))
    }

    /// Both layouts show this beside the recording settings before starting.
    pub(super) fn iq_format_advice(&self, ui: &mut Ui, cx: &PanelCtx<'_>) {
        if self.iq.active() || !cx.snapshot.running {
            return;
        }
        if let Some(text) = self.iq_precision_warning(cx.snapshot, cx.mode) {
            warn(ui, &text);
        }
        if !self.s.sigmf && matches!(cx.source, Some(SourceKind::Device { .. } | SourceKind::RtlUsb { .. } | SourceKind::RtlTcp { .. })) {
            ui.add(egui::Label::new("Turn on SigMF to save frequency changes while you pan.").wrap());
        }
    }

    /// The list of the formats, each with the size of its files.
    pub(super) fn format_list(&mut self, ui: &mut Ui, id: &str, cx: &PanelCtx<'_>) {
        let rate = self.iq_rate(cx.snapshot, cx.mode);
        let now = self.auto_now(cx.snapshot, cx.mode);
        let auto = now.map_or_else(|| "Auto".to_owned(), |f| format!("Auto ({})", extension(f)));
        let sized = |name: &str, f: Option<IqFormat>| match f {
            Some(f) if rate > 0.0 => format!("{name}, {}", size_text(f, rate)),
            _ => name.to_owned(),
        };
        let chosen = named(&self.s.iq_format).map_or_else(|| auto.clone(), |f| extension(f).to_owned());
        egui::ComboBox::from_id_salt(id)
            .selected_text(chosen)
            .width(88.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.s.iq_format, AUTO.to_owned(), sized(&auto, now));
                for (n, f) in IQ_FORMATS {
                    ui.selectable_value(&mut self.s.iq_format, (*n).to_owned(), sized(n, Some(*f)));
                }
            })
            .response
            .on_hover_text(tip());
    }

    /// What is wrong with the IQ recording that runs, or with the last one: a loss, its size limit, an empty file.
    pub(super) fn iq_warnings(&self, ui: &mut Ui) {
        let q = self.iq.stats();
        let ended = !q.active && (self.error.is_empty() || !self.error_iq);
        for line in [lost_text(&q), limit_text(&q)].into_iter().flatten().filter(|_| q.active || ended) {
            warn(ui, &line);
        }
        if let Some(e) = q.empty.filter(|_| ended || (q.active && q.seconds >= EMPTY_AFTER_S)) {
            warn(ui, &e.to_string());
        }
    }

    /// An empty recording and one that came to its size limit are told once, when they end: the Record section can be
    /// out of sight.
    pub(super) fn tell_end(&mut self) {
        let q = self.iq.stats();
        let limit = limit_text(&q).filter(|_| !q.active);
        if std::mem::replace(&mut self.limit_told, limit.is_some()) != limit.is_some()
            && let Some(text) = limit
        {
            crate::panels::late::failed(&text);
        }
        let now = q.empty.filter(|_| !q.active);
        if std::mem::replace(&mut self.empty_told, now) != now
            && let Some(e) = now
        {
            crate::panels::late::failed(&format!("The IQ recording: {e}"));
        }
    }
}

#[cfg(test)]
#[path = "iq_format_tests.rs"]
mod tests;
#[cfg(test)]
pub(super) use tests::{recorded_nothing, recorded_with_loss};
