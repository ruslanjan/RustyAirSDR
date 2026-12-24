// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The command palette (Ctrl+K), as in the C++ app: type some letters of a
//! command, a window or a mode and push Enter. The arrow keys move the
//! selection; Escape closes the palette.

use super::RustyAirSdrApp;
use super::view_menu::Cmd;
use crate::settings::Workspace;
use egui::{Align2, Key, RichText};
use rusty_air_sdr_core::ModeId;

/// Most rows that the list shows.
const MAX_ROWS: usize = 12;

#[derive(Default)]
pub(super) struct PaletteUi {
    pub open: bool,
    query: String,
    selected: usize,
    focus: bool,
}

impl PaletteUi {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.query.clear();
        self.selected = 0;
        self.focus = self.open;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Action {
    Cmd(Cmd),
    Workspace(Workspace),
    Panel(String),
    Mode(ModeId),
}

/// One row: the kind ("Mode"), the name and what it does.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Item {
    pub kind: &'static str,
    pub name: String,
    pub action: Action,
}

/// True when each word of `query` is in `text` (letter case ignored).
pub(super) fn matches(text: &str, query: &str) -> bool {
    let t = text.to_lowercase();
    query.to_lowercase().split_whitespace().all(|w| t.contains(w))
}

/// The rows for `query`, best first: a name that starts with the query is
/// before a name that only contains it. A mode is found by its other words too ("WBFM"), as in the mode list: these
/// come last.
pub(super) fn filter(items: &[Item], query: &str) -> Vec<Item> {
    let q = query.trim().to_lowercase();
    let rank = |i: &Item| match &i.action {
        _ if matches(&format!("{} {}", i.kind, i.name), &q) => Some(u8::from(!i.name.to_lowercase().starts_with(&q))),
        Action::Mode(m) if rusty_air_sdr_modes::registry::info(*m).is_some_and(|d| d.matches(&q)) => Some(2),
        _ => None,
    };
    let mut v: Vec<(u8, &Item)> = items.iter().filter_map(|i| Some((rank(i)?, i))).collect();
    v.sort_by_key(|(r, _)| *r);
    v.into_iter().take(MAX_ROWS).map(|(_, i)| i.clone()).collect()
}

impl RustyAirSdrApp {
    /// Every command, tab, window and mode.
    pub(super) fn palette_items(&self) -> Vec<Item> {
        let mut v: Vec<Item> = Cmd::ALL.iter().map(|c| Item { kind: "Command", name: c.name().to_owned(), action: Action::Cmd(*c) }).collect();
        v.extend(Workspace::ALL.iter().map(|w| Item { kind: "Tab", name: w.name().to_owned(), action: Action::Workspace(*w) }));
        v.extend(self.panels.iter().filter(|p| p.in_menu()).map(|p| Item { kind: "Window", name: p.title().to_owned(), action: Action::Panel(p.id().to_owned()) }));
        v.extend(rusty_air_sdr_modes::registry::all().iter().map(|d| Item { kind: "Mode", name: d.info.name.to_owned(), action: Action::Mode(d.info.id) }));
        v
    }

    pub(super) fn run_action(&mut self, ctx: &egui::Context, a: Action) {
        match a {
            Action::Cmd(c) => self.run_cmd(ctx, c),
            Action::Workspace(w) => self.s.workspace = w,
            Action::Panel(id) => self.open_panel(&id),
            Action::Mode(m) if m != self.s.mode => {
                self.s.mode = m;
                self.mode_picked_now(ctx);
            }
            Action::Mode(_) => {}
        }
    }

    pub(super) fn palette_ui(&mut self, ctx: &egui::Context) {
        if !self.extras.palette.open {
            return;
        }
        let rows = filter(&self.palette_items(), &self.extras.palette.query);
        let mut run = None;
        let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
        let p = &mut self.extras.palette;
        p.selected = p.selected.min(rows.len().saturating_sub(1));
        let (down, up, enter) = ctx.input_mut(|i| {
            (i.consume_key(egui::Modifiers::NONE, Key::ArrowDown), i.consume_key(egui::Modifiers::NONE, Key::ArrowUp), i.key_pressed(Key::Enter))
        });
        if down && p.selected + 1 < rows.len() {
            p.selected += 1;
        }
        if up {
            p.selected = p.selected.saturating_sub(1);
        }
        egui::Window::new("Command palette")
            .id(egui::Id::unique("command-palette"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .anchor(Align2::CENTER_TOP, [0.0, 90.0])
            .fixed_size([460.0, 0.0])
            .show(ctx, |ui| {
                let edit = ui.add(egui::TextEdit::singleline(&mut p.query).hint_text("Type a command, a window or a mode").desired_width(f32::INFINITY));
                edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Command palette"));
                if std::mem::take(&mut p.focus) {
                    edit.request_focus();
                }
                if edit.changed() {
                    p.selected = 0;
                }
                for (n, it) in rows.iter().enumerate() {
                    // a command with a key shows the key beside its kind
                    let key = match &it.action {
                        Action::Cmd(c) => c.key().map(|k| format!("{}   {}", ui.ctx().format_shortcut(&k), it.kind)),
                        _ => None,
                    };
                    let right = RichText::new(key.unwrap_or_else(|| it.kind.to_owned())).weak().small();
                    let b = egui::Button::selectable(n == p.selected, &it.name).right_text(right).min_size(egui::vec2(ui.available_width(), 0.0));
                    if ui.add(b).clicked() {
                        run = Some(it.action.clone());
                    }
                }
                if rows.is_empty() {
                    ui.weak("Nothing matches");
                }
                if enter && run.is_none() {
                    run = rows.get(p.selected).map(|i| i.action.clone());
                    close |= run.is_none();
                }
            });
        if let Some(a) = run {
            self.extras.palette.open = false;
            self.run_action(ctx, a);
        } else if close {
            self.extras.palette.open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_of_a_command_is_listed_in_the_settings() {
        for c in Cmd::ALL {
            if let Some(k) = c.key() {
                let name = k.format(&egui::ModifierNames::NAMES, false);
                assert!(
                    crate::app::settings_window::rows_more::CONTROLS.iter().any(|(key, _)| *key == name),
                    "{name} ({}) is not in Settings > Keyboard and mouse",
                    c.name()
                );
            }
        }
    }

    #[test]
    fn the_filter_finds_and_orders() {
        let item = |kind, name: &str| Item { kind, name: name.to_owned(), action: Action::Cmd(Cmd::About) };
        let items = [item("Mode", "DMR"), item("Window", "Recording library"), item("Mode", "FM broadcast"), item("Command", "Full screen")];
        let names = |q| filter(&items, q).into_iter().map(|i| i.name).collect::<Vec<_>>();
        assert_eq!(names("f"), ["FM broadcast", "Full screen"]);
        assert_eq!(names("rec lib"), ["Recording library"]);
        assert_eq!(names("mode"), ["DMR", "FM broadcast"]);
        assert!(names("zzz").is_empty());
        assert_eq!(names("").len(), 4);
        // the other names of a mode, after what has the word in its name
        let mode = |id, name: &str| Item { kind: "Mode", name: name.to_owned(), action: Action::Mode(ModeId(id)) };
        let items = [mode("fm", "FM broadcast"), mode("nfm", "NFM"), item("Window", "WBFM notes")];
        let names = |q| filter(&items, q).into_iter().map(|i| i.name).collect::<Vec<_>>();
        assert_eq!(names("WBFM"), ["WBFM notes", "FM broadcast"]);
    }
}
