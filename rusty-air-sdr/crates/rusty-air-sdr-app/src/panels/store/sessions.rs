// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! `store_sessions`: the sessions of the receiver, one per start or change of mode.

use super::*;

pub(super) struct SessionsPanel {
    sh: Sh,
    selected: Option<u64>,
    note: String,
    with_decodes: bool,
}

impl SessionsPanel {
    pub(super) fn new(sh: Sh) -> Self {
        SessionsPanel {
            sh,
            selected: None,
            note: String::new(),
            with_decodes: true,
        }
    }
}

impl Panel for SessionsPanel {
    fn id(&self) -> &'static str {
        "store_sessions"
    }
    fn title(&self) -> &str {
        "Sessions"
    }
    fn group(&self) -> PanelGroup {
        PanelGroup::Data
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        let store = self.sh.borrow_mut().store();
        let Some(store) = store else {
            ui.label(self.sh.borrow().open_error.clone());
            return;
        };
        let phone = crate::widgets::sheet::phone(ui);
        let list = store.sessions();
        let now = util::now_ms();
        ui.label(format!(
            "{} sessions (one per start or change of mode)",
            list.len()
        ));
        egui::ScrollArea::vertical()
            .id_salt("store-sess-rows")
            .max_height(300.0)
            .show(ui, |ui| {
                for s in list.iter() {
                    if phone {
                        let main = format!("{}{} {}", if s.starred { "* " } else { "" }, s.mode, freq_text(s.hz));
                        let mut second = format!("{}, {} s, {} decodes", time_text(s.start), s.duration_ms(now) / 1000, s.decodes);
                        if s.active() {
                            second += ", running";
                        }
                        if !s.note.is_empty() {
                            second += &format!(", {}", s.note);
                        }
                        if crate::widgets::sheet::two_lines(ui, self.selected == Some(s.id), &main, &second).clicked() {
                            self.selected = Some(s.id);
                            self.note = s.note.clone();
                        }
                        continue;
                    }
                    let text = format!(
                        "{} {}  {:<8} {:>14}  {:>6} s  {} decodes{}{}",
                        if s.starred { "*" } else { " " },
                        time_text(s.start),
                        s.mode,
                        freq_text(s.hz),
                        s.duration_ms(now) / 1000,
                        s.decodes,
                        if s.active() { "  (running)" } else { "" },
                        if s.note.is_empty() {
                            String::new()
                        } else {
                            format!("  - {}", s.note)
                        }
                    );
                    if ui
                        .selectable_value(
                            &mut self.selected,
                            Some(s.id),
                            egui::RichText::new(text).monospace(),
                        )
                        .clicked()
                    {
                        self.note = s.note.clone();
                    }
                }
            });
        let Some(s) = self
            .selected
            .and_then(|id| list.iter().find(|s| s.id == id))
        else {
            return;
        };
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label("Note");
            if ui
                .add(egui::TextEdit::singleline(&mut self.note).desired_width(240.0))
                .lost_focus()
            {
                store.edit_session(s.id, Some(self.note.clone()), None);
            }
            if ui
                .button(if s.starred { "Unstar" } else { "Star" })
                .clicked()
            {
                store.edit_session(s.id, None, Some(!s.starred));
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Show its decodes").clicked() {
                self.sh.borrow_mut().show_session = Some(s.id);
                // the decodes are in the History window: bring it up
                cx.open_panel("store_history");
            }
            if s.hz > 0.0 && ui.button("Tune there").clicked() {
                tune_to(cx, s.hz, &s.mode);
            }
            ui.checkbox(&mut self.with_decodes, "with its decodes");
            if !s.active() && ui.button("Delete").clicked() {
                store.delete_sessions(vec![s.id], self.with_decodes);
                self.selected = None;
            }
        });
    }
}
