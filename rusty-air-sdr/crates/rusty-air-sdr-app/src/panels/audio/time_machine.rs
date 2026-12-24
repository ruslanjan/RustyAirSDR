// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The time machine: the IQ ring and its clips.

use super::*;

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(super) struct TmSaved {
    on: bool,
    seconds: f64,
    decimate: u32,
    budget_mb: u32,
    pre: f64,
    post: f64,
    dir: String,
}

impl Default for TmSaved {
    fn default() -> Self {
        TmSaved {
            on: false,
            seconds: 30.0,
            decimate: 1,
            budget_mb: 1024,
            pre: 30.0,
            post: 5.0,
            dir: default_dir("Recordings"),
        }
    }
}

#[derive(Default)]
pub(super) struct TimeMachinePanel {
    tm: TimeMachine,
    s: TmSaved,
    rate: f64,
    error: String,
}

impl TimeMachinePanel {
    pub(super) fn apply(&mut self, rate: f64) {
        self.rate = rate;
        if self.s.on && rate > 0.0 {
            self.tm.configure(
                self.s.seconds,
                rate,
                self.s.decimate.max(1),
                self.s.budget_mb,
            );
        } else {
            self.tm.off();
        }
    }
}

impl TimeMachinePanel {
    /// What became of the last clip, beside the button that saves it.
    fn clip_lines(&self, ui: &mut Ui, st: &rusty_air_sdr_audio::TimeMachineStats) {
        if st.saving {
            ui.add(egui::ProgressBar::new((st.save_pct / 100.0) as f32).desired_width(200.0_f32.min(ui.available_width())));
        } else if st.saves > 0 && self.error.is_empty() && st.error.is_empty() {
            let name = st.last_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let line = format!("Saved: clip, {:.1} s, {name}", st.last_seconds);
            ui.add(egui::Label::new(egui::RichText::new(line).weak()).wrap()).on_hover_text(st.last_path.to_string_lossy());
        }
        for e in [&st.error, &self.error] {
            if !e.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        }
    }

    pub(super) fn save_clip(&mut self, cx: &PanelCtx<'_>, stored_rate: f64) {
        let moved = match ready_dir(&mut self.s.dir, "Recordings") {
            Ok(m) => m,
            Err(e) => {
                self.error = e;
                return;
            }
        };
        let name = iq_file_name(
            cx.mode.0,
            cx.center,
            stored_rate,
            IqFormat::Cs8,
            "",
            Utc::now(),
        );
        let p = Path::new(&self.s.dir).join(format!("rewind_{name}"));
        self.error = self
            .tm
            .trigger(&p, self.s.pre, self.s.post, cx.center, true)
            .err()
            .or(moved)
            .unwrap_or_default();
    }
}

impl Panel for TimeMachinePanel {
    fn id(&self) -> &'static str {
        "audio_time_machine"
    }
    fn title(&self) -> &str {
        "Time machine (IQ rewind)"
    }
    fn group(&self) -> PanelGroup {
        PanelGroup::Radio
    }
    fn attach(&mut self, engine: &mut EngineHost<'_>) {
        engine.add_tap(self.tm.tap());
    }
    fn tick(&mut self, cx: &mut PanelCtx<'_>) {
        crate::filedlg::end_access_text(&mut self.error);
        let r = cx.snapshot.sample_rate;
        if r != self.rate {
            self.apply(r);
        }
    }
    fn slot_ui(&mut self, slot: Slot, ui: &mut Ui, cx: &mut PanelCtx<'_>) -> bool {
        if slot != Slot::Record {
            return false;
        }
        let st = self.tm.stats();
        ui.horizontal(|ui| {
            if ui
                .toggle_value(&mut self.s.on, "Rewind")
                .on_hover_text("Keep the last seconds of IQ in memory (time machine)")
                .changed()
            {
                self.apply(cx.snapshot.sample_rate);
            }
            if ui
                .add_enabled(st.enabled && !st.saving, egui::Button::new("Clip"))
                .on_hover_text("Save the IQ that is in memory (and a few seconds more) to a file")
                .on_disabled_hover_text("Turn Rewind on first")
                .clicked()
            {
                self.save_clip(cx, st.stored_rate);
            }
            if st.enabled {
                ui.weak(format!("{:.0} s", st.filled_seconds));
            }
            if crate::widgets::phone_bar::small_button(ui, "…")
                .on_hover_text("Time machine settings")
                .clicked()
            {
                cx.open_panel("audio_time_machine");
            }
        });
        self.clip_lines(ui, &st);
        true
    }
    fn recording(&self) -> bool {
        self.tm.stats().saving
    }
    fn stop_all(&mut self) {
        self.tm.finish();
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        crate::widgets::sheet::phone(ui);
        ui.label("Keeps the last seconds of the radio's IQ in memory, so you can save what already went past.");
        let mut ch = ui.checkbox(&mut self.s.on, "On").changed();
        ui.horizontal_wrapped(|ui| {
            ch |= ui
                .add(
                    egui::DragValue::new(&mut self.s.seconds)
                        .range(1.0..=3600.0)
                        .prefix("keep ")
                        .suffix(" s"),
                )
                .on_hover_text("How many seconds stay in memory")
                .changed();
            ch |= ui
                .add(
                    egui::DragValue::new(&mut self.s.decimate)
                        .range(1..=64)
                        .prefix("rate 1/"),
                )
                .on_hover_text("Keep only this part of the sample rate: a narrower band around the centre, for less memory")
                .changed();
            ch |= ui
                .add(
                    egui::DragValue::new(&mut self.s.budget_mb)
                        .range(16..=16384)
                        .suffix(" MB max"),
                )
                .changed();
        });
        if ch {
            self.apply(cx.snapshot.sample_rate);
        }
        let st = self.tm.stats();
        if st.enabled {
            ui.label(format!(
                "{:.0} of {:.0} s in memory ({}), {:.0} samples/s",
                st.filled_seconds,
                st.window_seconds,
                mb(st.bytes),
                st.stored_rate
            ));
        }
        folder_row(ui, "Folder:", &mut self.s.dir, &default_dir("Recordings"));
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::DragValue::new(&mut self.s.pre)
                    .range(0.0..=3600.0)
                    .prefix("before ")
                    .suffix(" s"),
            );
            ui.add(
                egui::DragValue::new(&mut self.s.post)
                    .range(0.0..=600.0)
                    .prefix("after ")
                    .suffix(" s"),
            );
            if ui
                .add_enabled(st.enabled && !st.saving, egui::Button::new("Save"))
                .clicked()
            {
                self.save_clip(cx, st.stored_rate);
            }
            if crate::widgets::act_button(ui, "Discard", st.filled_seconds > 0.0, "Nothing kept yet").clicked() {
                self.tm.discard();
            }
        });
        self.clip_lines(ui, &st);
    }
    fn save(&self) -> Option<String> {
        serde_json::to_string(&self.s).ok()
    }
    fn load(&mut self, saved: &str) {
        if let Ok(s) = serde_json::from_str(saved) {
            self.s = s;
            self.rate = -1.0;
        }
    }
}
