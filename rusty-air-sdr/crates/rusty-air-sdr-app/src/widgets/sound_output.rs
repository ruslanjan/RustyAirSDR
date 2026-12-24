// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The sound output of the receiver: a list of the system's sound outputs
//! (every host API of the build: WASAPI on Windows, ALSA on Linux, CoreAudio,
//! AAudio), so the sound can go to another card or to a virtual cable
//! (VAC "Line 1", VB-Cable) for another program. The choice is the id of
//! `rusty_air_sdr_engine::output_devices`, "" for the system default.
//! The list is read on a thread of its own, once and again with "Find
//! devices": reading it walks every host API, which takes long on some
//! systems, and the window must not stop meanwhile.

use egui::{Id, Ui};
use rusty_air_sdr_engine::OutputDevice;
use std::sync::{Arc, Mutex};

/// The text of the system default in the list.
pub const DEFAULT_TEXT: &str = "System default";

/// The text of the list while it is being read.
pub const READING_TEXT: &str = "Reading the sound outputs\u{2026}";

/// The list and whether a thread reads it now.
#[derive(Default)]
struct Read {
    list: Option<Arc<Vec<OutputDevice>>>,
    reading: bool,
}

type Shared = Arc<Mutex<Read>>;

fn list_id() -> Id {
    Id::unique("sound-output-list")
}

fn shared(ctx: &egui::Context) -> Shared {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Shared>(list_id()).clone())
}

/// The cached list of outputs; None while it is read the first time (the
/// reading starts at the first call, on its own thread).
pub fn devices(ctx: &egui::Context) -> Option<Arc<Vec<OutputDevice>>> {
    let sh = shared(ctx);
    let list = sh.lock().unwrap_or_else(|e| e.into_inner()).list.clone();
    if list.is_none() {
        read(ctx, false, rusty_air_sdr_engine::output_devices);
    }
    list
}

/// Reads the list of outputs again, on its own thread; with `say`, a note
/// says how many there are when it is done. The list read before stays
/// until then.
pub fn refresh(ctx: &egui::Context, say: bool) {
    read(ctx, say, rusty_air_sdr_engine::output_devices);
}

/// True while a thread reads the list.
pub fn reading(ctx: &egui::Context) -> bool {
    shared(ctx).lock().unwrap_or_else(|e| e.into_inner()).reading
}

pub(crate) fn read(ctx: &egui::Context, say: bool, list: fn() -> Vec<OutputDevice>) {
    let sh = shared(ctx);
    {
        let mut g = sh.lock().unwrap_or_else(|e| e.into_inner());
        if g.reading {
            return;
        }
        g.reading = true;
    }
    let ctx = ctx.clone();
    let spawned = std::thread::Builder::new()
        .name("sound-outputs".into())
        .spawn({
            let sh = sh.clone();
            move || {
                let v = Arc::new(list());
                let n = v.len();
                {
                    let mut g = sh.lock().unwrap_or_else(|e| e.into_inner());
                    g.list = Some(v);
                    g.reading = false;
                }
                if say {
                    crate::notice::show(&ctx, format!("{n} sound outputs found"));
                }
                ctx.request_repaint();
            }
        });
    if spawned.is_err() {
        // no thread: an empty list, so the picker still offers the default
        let mut g = sh.lock().unwrap_or_else(|e| e.into_inner());
        g.list = Some(Arc::default());
        g.reading = false;
    }
}

/// Puts a list in the cache (the tests: no sound card in the container).
#[cfg(test)]
pub fn set_devices(ctx: &egui::Context, v: Vec<OutputDevice>) {
    let sh = shared(ctx);
    let mut g = sh.lock().unwrap_or_else(|e| e.into_inner());
    g.list = Some(Arc::new(v));
    g.reading = false;
}

/// The text of one output; with more than one host API, the host too.
pub fn label(d: &OutputDevice, many_hosts: bool) -> String {
    let mut t = d.name.clone();
    if many_hosts {
        t.push_str(&format!(" ({})", d.host));
    }
    if d.default {
        t.push_str(" \u{2014} default");
    }
    t
}

/// The text of the chosen output `id`.
pub fn chosen_text(id: &str, list: &[OutputDevice]) -> String {
    if id.is_empty() {
        return DEFAULT_TEXT.to_owned();
    }
    let many = many_hosts(list);
    match list.iter().find(|d| d.id == id || d.name == id) {
        Some(d) => label(d, many),
        None => format!("{id} (not found: plays on the default)"),
    }
}

fn many_hosts(list: &[OutputDevice]) -> bool {
    list.first()
        .is_some_and(|f| list.iter().any(|d| d.host != f.host))
}

/// The picker: a list of the outputs and a "Find devices" button. `width`:
/// the width of the list (None: the default). True when the choice changed.
pub fn picker(ui: &mut Ui, id: &mut String, width: Option<f32>, salt: &str) -> bool {
    let read = devices(ui.ctx());
    let list: &[OutputDevice] = read.as_deref().map_or(&[], |v| v.as_slice());
    let many = many_hosts(list);
    let before = id.clone();
    // while the list is read: the choice by its id, which is all there is yet
    let text = match &read {
        Some(_) => chosen_text(id, list),
        None if id.is_empty() => DEFAULT_TEXT.to_owned(),
        None => id.clone(),
    };
    let mut combo = egui::ComboBox::from_id_salt(("sound-output", salt)).selected_text(text);
    if let Some(w) = width {
        combo = combo.width(w);
    }
    combo
        .show_ui(ui, |ui| {
            ui.selectable_value(id, String::new(), DEFAULT_TEXT);
            if read.is_none() {
                ui.weak(READING_TEXT);
            }
            for d in list {
                ui.selectable_value(id, d.id.clone(), label(d, many)).on_hover_text(&d.id);
            }
        })
        .response
        .on_hover_text("Where the receiver's sound plays: a sound card, or a virtual cable (VAC, VB-Cable) for another program");
    *id != before
}

/// The "Find devices" button: reads the list again and says how many.
pub fn find_button(ui: &mut Ui, size: Option<egui::Vec2>) {
    let busy = reading(ui.ctx());
    let text = if busy { "Finding\u{2026}" } else { "Find devices" };
    let r = match size {
        Some(s) => ui.add_enabled_ui(!busy, |ui| {
            ui.add_sized(s, egui::Button::new(egui::RichText::new(text).size(16.0)))
        }).inner,
        None => {
            // as wide with either text: the left panel is as wide as this row, and the spectrum moved with it
            let font = egui::TextStyle::Button.resolve(ui.style());
            let w = ui.painter().layout_no_wrap("Find devices".to_owned(), font, egui::Color32::PLACEHOLDER).size().x;
            let min = egui::vec2(w + 2.0 * ui.spacing().button_padding.x, 0.0);
            ui.add_enabled(!busy, egui::Button::new(text).min_size(min))
        }
    };
    if r.on_hover_text("Read the list of sound outputs again (a cable or card added since)")
        .clicked()
    {
        refresh(ui.ctx(), true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(id: &str, name: &str, host: &str, default: bool) -> OutputDevice {
        OutputDevice {
            id: id.into(),
            name: name.into(),
            host: host.into(),
            default,
        }
    }

    #[test]
    fn texts() {
        let one = vec![
            dev("wasapi:a", "Speakers", "WASAPI", true),
            dev("wasapi:b", "Line 1 (Virtual Audio Cable)", "WASAPI", false),
        ];
        assert_eq!(chosen_text("", &one), DEFAULT_TEXT);
        assert_eq!(
            chosen_text("wasapi:b", &one),
            "Line 1 (Virtual Audio Cable)"
        );
        assert_eq!(chosen_text("wasapi:a", &one), "Speakers \u{2014} default");
        assert!(chosen_text("wasapi:gone", &one).contains("not found"));
        let two = vec![
            dev("alsa:x", "Card", "ALSA", true),
            dev("jack:y", "Card", "JACK", false),
        ];
        assert_eq!(chosen_text("jack:y", &two), "Card (JACK)");
    }

    fn slow_list() -> Vec<OutputDevice> {
        std::thread::sleep(std::time::Duration::from_millis(300));
        vec![dev("wasapi:b", "Line 1 (Virtual Audio Cable)", "WASAPI", false)]
    }

    #[test]
    fn the_list_is_read_off_the_ui_thread() {
        // review B2: a slow host API must not stop the window
        let ctx = egui::Context::default();
        let t0 = std::time::Instant::now();
        read(&ctx, false, slow_list);
        assert!(t0.elapsed() < std::time::Duration::from_millis(100), "the caller waited");
        assert!(reading(&ctx));
        // a second ask while reading starts no second thread
        read(&ctx, false, slow_list);
        while reading(&ctx) {
            assert!(t0.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let v = devices(&ctx).expect("read");
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].id, "wasapi:b");
    }
}
