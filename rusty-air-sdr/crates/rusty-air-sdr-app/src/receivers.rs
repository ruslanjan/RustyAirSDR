// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The receivers and their row at the bottom of the window ("RX 1 +"), as
//! in the C++ app: each receiver is a whole [`RustyAirSdrApp`] with its own
//! engine, radio, mode and panels. The row selects the receiver on the
//! screen; the others continue in the background. Only one receiver plays
//! its sound. A receiver costs CPU, so the row starts with one.

use crate::app::{RustyAirSdrApp, Options};
use crate::save_note::SaveNote;
use crate::settings_file::SettingsFile;
use crate::widgets::icons::{Icon, icon_button};
use crate::widgets::rx_state::RxState;
use egui::{Color32, Panel, Sense, Ui, vec2};
use rusty_air_sdr_store::saves;
use std::time::{Duration, Instant};

pub const MAX_RECEIVERS: u8 = 4;
/// The settings are saved this long after the click, key or touch.
const SAVE_AFTER: Duration = Duration::from_millis(500);
/// The time between two saves while a finger or a button is down: a drag
/// changes a value in each frame, and each save writes to the flash.
const SAVE_GAP: Duration = Duration::from_secs(3);

/// When to save after an input at `now`. `due`: the save that waits already,
/// `last`: the last save, `down`: a finger or a button is down.
fn save_time(now: Instant, due: Option<Instant>, last: Option<Instant>, down: bool) -> Instant {
    let soon = now + SAVE_AFTER;
    let at = match last {
        Some(last) if down => soon.max(last + SAVE_GAP),
        _ => soon,
    };
    // the first input counts: a key that is held does not put it off
    due.map_or(at, |due| due.min(at))
}
/// Bit n: receiver n was open at exit (n = 2..=4).
const OPEN_KEY: &str = "rusty-air-sdr-rx-open";

/// The storage key of receiver `id`: the first receiver uses the plain key.
pub fn rx_key(key: &str, id: u8) -> String {
    if id <= 1 { key.to_owned() } else { format!("{key}.rx{id}") }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Select(u8),
    Hear(u8),
    Close(u8),
    Add,
}

pub struct Receivers {
    apps: Vec<RustyAirSdrApp>,
    /// The receiver on the screen and the one that plays its sound (ids).
    shown: u8,
    heard: u8,
    no_engine: bool,
    /// A screenshot run: one receiver, nothing saved.
    shot: bool,
    /// The saved settings; eframe keeps only the place of the window.
    store: Option<SettingsFile>,
    save_note: SaveNote,
    /// When the changes of a click, key or touch are saved.
    save_at: Option<Instant>,
    /// The last save after an input.
    saved_at: Option<Instant>,
    ctx: egui::Context,
}

impl Receivers {
    pub fn new(cc: &eframe::CreationContext<'_>, mut opts: Options) -> Receivers {
        let (shot, no_engine) = (opts.screenshot.is_some(), opts.no_engine);
        let ctx = cc.egui_ctx.clone();
        ctx.add_plugin(crate::widgets::touch_scroll::TouchScroll::default());
        let mut store = opts.store.take();
        let st = store.as_ref().map(|s| s as &dyn eframe::Storage);
        let first = RustyAirSdrApp::with_id(&ctx, st, opts, 1);
        let mask = st
            .and_then(|st| crate::settings_load::text(st, OPEN_KEY, crate::settings_load::OLD_OPEN_KEY))
            .and_then(|t| ron::from_str::<u32>(&t).ok())
            .unwrap_or(0);
        let save_note = SaveNote::new(store.as_mut().and_then(|s| s.note.take()));
        let mut r = Receivers { apps: vec![first], shown: 1, heard: 1, no_engine, shot, store, save_note, save_at: None, saved_at: None, ctx };
        for id in 2..=MAX_RECEIVERS {
            if mask & (1 << id) != 0 {
                r.open(id);
            }
        }
        r
    }

    fn open(&mut self, id: u8) {
        let opts = Options { no_engine: self.no_engine, ..Options::default() };
        let st = self.store.as_ref().map(|s| s as &dyn eframe::Storage);
        self.apps.push(RustyAirSdrApp::with_id(&self.ctx, st, opts, id));
        self.apps.sort_by_key(|a| a.rx_id);
    }

    /// Opens the receiver with the lowest free number and shows it.
    fn add(&mut self) {
        let free = (2..=MAX_RECEIVERS).find(|id| self.apps.iter().all(|a| a.rx_id != *id));
        if let Some(id) = free {
            self.open(id);
            self.shown = id;
        }
    }

    /// Runs the receivers without the window (Android, while another app is on the screen).
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn run_hidden(&mut self) {
        for a in &mut self.apps {
            a.run_hidden();
        }
    }

    #[cfg(test)]
    pub(crate) fn first(&mut self) -> &mut RustyAirSdrApp {
        &mut self.apps[0]
    }

    /// Stops receiver `id` (not the first) and lets its radio go.
    fn close(&mut self, id: u8) {
        if id < 2 {
            return;
        }
        if let Some(i) = self.apps.iter().position(|a| a.rx_id == id) {
            let mut a = self.apps.remove(i);
            eframe::App::on_exit(&mut a, None);
        }
        if self.shown == id {
            self.shown = 1;
        }
        if self.heard == id {
            self.heard = self.shown;
        }
    }

    /// Saves what changed. `eframe`: its own file, when it is at hand.
    fn save_settings(&mut self, eframe: Option<&dyn eframe::Storage>) {
        let Some(store) = &mut self.store else {
            return;
        };
        for a in &mut self.apps {
            eframe::App::save(a, store);
        }
        let mask = self.apps.iter().filter(|a| a.rx_id > 1).fold(0u32, |m, a| m | 1 << a.rx_id);
        eframe::set_value(store, OPEN_KEY, &mask);
        if let Some(e) = eframe {
            store.take_window(e);
        }
        eframe::Storage::flush(store);
    }

    /// The changes of a click, a key or a touch are saved soon. The save of
    /// eframe comes every half minute and only when something draws, and
    /// Android can end the app a second after the user leaves it.
    fn note_input(&mut self, ctx: &egui::Context) {
        use egui::Event;
        if self.store.is_none() {
            return;
        }
        let (used, left, down) = ctx.input(|i| {
            let down = i.pointer.any_down();
            let used = |e: &Event| match e {
                // a drag
                Event::PointerMoved(_) => down,
                Event::MouseMoved(_) | Event::PointerGone => false,
                _ => true,
            };
            (i.events.iter().any(used), i.events.contains(&Event::WindowFocused(false)), down)
        });
        if left {
            self.save_at = None;
            self.save_settings(None);
        } else if used {
            self.save_at = Some(save_time(Instant::now(), self.save_at, self.saved_at, down));
        }
        self.save_when_due(ctx);
    }

    fn save_when_due(&mut self, ctx: &egui::Context) {
        let Some(at) = self.save_at else { return };
        let now = Instant::now();
        if now >= at {
            self.save_at = None;
            self.saved_at = Some(now);
            self.save_settings(None);
            // a failure shows without a touch
            ctx.request_repaint_after(Duration::from_secs(1));
        } else {
            ctx.request_repaint_after(at - now);
        }
    }

    fn row(&self, ui: &mut Ui) -> Option<Act> {
        let mut act = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for a in &self.apps {
                let id = a.rx_id;
                let (state, what) = a.rx_summary();
                let (dot_rect, _) = ui.allocate_exact_size(vec2(14.0, 22.0), Sense::hover());
                let dot = match state {
                    RxState::Receiving => Color32::from_rgb(110, 200, 120),
                    RxState::Starting | RxState::Searching | RxState::Elsewhere => Color32::from_rgb(200, 200, 200),
                    RxState::Error => Color32::from_rgb(255, 90, 80),
                    RxState::Stopped | RxState::EndOfFile => Color32::from_gray(110),
                };
                ui.painter().circle_filled(dot_rect.center(), 3.5, dot);
                let chip = egui::Button::selectable(self.shown == id, format!("RX {id}  {what}"));
                let tip = format!("{}. Select to show this receiver.", state.word());
                if ui.add(chip).on_hover_text(tip).clicked() {
                    act = Some(Act::Select(id));
                }
                let heard = self.heard == id;
                let icon = if heard { Icon::Speaker } else { Icon::SpeakerOff };
                if icon_button(ui, icon, &format!("Hear RX {id}"), false, heard, vec2(26.0, 22.0), None)
                    .on_hover_text("Only one receiver plays its sound at a time: select to hear this one")
                    .clicked()
                {
                    act = Some(Act::Hear(id));
                }
                if id > 1
                    && icon_button(ui, Icon::Close, &format!("Close RX {id}"), false, false, vec2(22.0, 22.0), None)
                        .on_hover_text("Close this receiver: it stops and lets its radio go")
                        .clicked()
                {
                    act = Some(Act::Close(id));
                }
                ui.separator();
            }
            let room = self.apps.len() < usize::from(MAX_RECEIVERS) && !self.shot;
            let add = ui.add_enabled_ui(room, |ui| icon_button(ui, Icon::Plus, "Add a receiver", false, false, vec2(26.0, 22.0), None)).inner;
            let tip = if room { "Add a receiver: another radio with its own mode. Each receiver uses more CPU." } else { "The most receivers are open" };
            if add.on_hover_text(tip).on_disabled_hover_text(tip).clicked() {
                act = Some(Act::Add);
            }
        });
        act
    }
}

impl eframe::App for Receivers {
    /// Also runs while the window is hidden, where `ui` does not.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.save_when_due(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let mut busy = false;
        for a in &mut self.apps {
            a.silenced = a.rx_id != self.heard;
            if a.rx_id != self.shown {
                a.background(&ctx);
                busy |= a.running();
            }
        }
        #[cfg(target_os = "android")]
        crate::android::inset_panels(ui);
        // the phone layout has no room for the row while there is one receiver
        let phone = self.apps.len() == 1 && self.apps[0].phone(&ctx);
        let touch = self.apps.iter().any(|a| a.rx_id == self.shown && a.phone(&ctx));
        self.save_note.ui(ui, touch);
        let act = if phone {
            None
        } else {
            let row = Panel::bottom("receiver-row").show(ui, |ui| self.row(ui));
            crate::tour::mark(&ctx, crate::tour::Anchor::Receivers, row.response.rect);
            row.inner
        };
        for a in self.apps.iter_mut().filter(|a| a.rx_id != self.shown) {
            a.tx_guard_hidden(ui);
        }
        if let Some(a) = self.apps.iter_mut().find(|a| a.rx_id == self.shown) {
            a.ui(ui, frame);
        }
        match act {
            Some(Act::Select(id)) => self.shown = id,
            Some(Act::Hear(id)) => self.heard = id,
            Some(Act::Close(id)) => self.close(id),
            Some(Act::Add) => self.add(),
            None => {}
        }
        self.note_input(&ctx);
        if busy {
            // the receivers in the background give their data to the panels
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        crate::weblink::end_frame(&ctx);
    }

    /// eframe calls this every 30 seconds and at the end. `eframe`: its own
    /// file, with the place of the window and the memory of egui.
    fn save(&mut self, eframe: &mut dyn eframe::Storage) {
        // the saves that failed before (a full storage)
        saves::retry();
        self.save_settings(Some(eframe));
        // a failure shows without a touch
        self.ctx.request_repaint_after(Duration::from_secs(1));
    }

    /// A screenshot run leaves the user's settings file alone, the places of windows and scroll bars too.
    fn persist_egui_memory(&self) -> bool {
        !self.shot
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        for a in &mut self.apps {
            a.on_exit(gl);
        }
        // the last changes go to the disk before the program ends
        saves::wait(Duration::from_secs(10));
    }
}

#[cfg(any(target_os = "android", test))]
impl crate::away::Workers for Receivers {
    fn work(&self) -> crate::away::Work {
        let works: Vec<_> = self.apps.iter().map(RustyAirSdrApp::work).filter(|w| w.any()).collect();
        let each = |f: fn(&crate::away::Work) -> bool| works.iter().filter(|w| w.receiving).all(f);
        let mut all = crate::away::Work { starting: each(|w| w.starting), waiting: each(|w| w.waiting), ..Default::default() };
        // the text is of the receiver that does the most important work, as the title
        if let Some(w) = works.iter().rev().max_by_key(|w| (w.transmitting, w.recording)) {
            all.what = if works.len() > 1 { format!("{} and {} more", w.what, works.len() - 1) } else { w.what.clone() };
        }
        for w in works {
            all.receiving |= w.receiving;
            all.recording |= w.recording;
            all.transmitting |= w.transmitting;
            all.radio |= w.radio;
        }
        all
    }
    fn stop_all(&mut self) {
        self.apps.iter_mut().for_each(RustyAirSdrApp::stop_all);
    }
    fn finish(&mut self) {
        self.apps.iter_mut().for_each(RustyAirSdrApp::finish);
    }
}

/// The receivers for the window (`eframe::App`) and for the event loop
/// around it, which runs them while the window draws nothing.
#[cfg(target_os = "android")]
#[derive(Default, Clone)]
pub struct Shared(std::rc::Rc<std::cell::RefCell<Option<(Receivers, crate::away::Away)>>>);

/// The window's side of [`Shared`]: the receivers go when the window goes.
#[cfg(target_os = "android")]
pub struct SharedApp(Shared);

#[cfg(target_os = "android")]
impl Shared {
    pub fn open(&self, cc: &eframe::CreationContext<'_>, opts: Options) -> SharedApp {
        *self.0.borrow_mut() = Some((Receivers::new(cc, opts), crate::away::Away::default()));
        SharedApp(self.clone())
    }

    /// Runs the receivers when the window did not. True: look again soon.
    pub fn run_hidden(&self) -> bool {
        let Some((r, away)) = &mut *self.0.borrow_mut() else { return false };
        let now = std::time::Instant::now();
        if away.due(now) {
            r.run_hidden();
            away.step(now, r, &mut crate::android::AndroidService);
        }
        away.busy()
    }
}

#[cfg(target_os = "android")]
impl eframe::App for SharedApp {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        if let Some((r, away)) = &mut *self.0.0.borrow_mut() {
            r.ui(ui, frame);
            let now = std::time::Instant::now();
            away.frame(now);
            away.step(now, r, &mut crate::android::AndroidService);
            if away.busy() {
                // a stopped receiver draws nothing new, and the service must end then
                ui.ctx().request_repaint_after(Duration::from_millis(500));
            }
        }
    }
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if let Some((r, _)) = &mut *self.0.0.borrow_mut() {
            r.save(storage);
        }
    }
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let Some((mut r, _)) = self.0.0.borrow_mut().take() {
            r.on_exit(gl);
            // the end of the process waits for this
            crate::away::Service::finished(&mut crate::android::AndroidService);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::App as _;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    #[test]
    fn keys_of_the_receivers() {
        assert_eq!(rx_key("rusty-air-sdr-settings", 1), "rusty-air-sdr-settings");
        assert_eq!(rx_key("panel.memories", 3), "panel.memories.rx3");
    }

    #[test]
    fn a_screenshot_run_leaves_the_settings_file_alone() {
        for shot in [false, true] {
            let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
            let screenshot = shot.then(|| "x.png".into());
            let rx = Receivers::new(&cc, Options { no_engine: true, screenshot, ..Options::default() });
            assert_eq!(rx.persist_egui_memory(), !shot);
        }
    }

    #[test]
    fn a_drag_saves_less_often_and_its_end_saves_soon() {
        let now = Instant::now();
        let ms = Duration::from_millis;
        // the first change of a drag, and a drag long after the last save
        assert_eq!(save_time(now, None, None, true), now + SAVE_AFTER);
        assert_eq!(save_time(now + ms(9000), None, Some(now), true), now + ms(9500));
        // the drag goes on after a save: the gap counts, and more input does not put the save off
        let due = save_time(now + ms(100), None, Some(now), true);
        assert_eq!(due, now + SAVE_GAP);
        assert_eq!(save_time(now + ms(200), Some(due), Some(now), true), due);
        // the finger goes up
        assert_eq!(save_time(now + ms(300), Some(due), Some(now), false), now + ms(300) + SAVE_AFTER);
        // a key that is held
        let due = save_time(now, None, Some(now), false);
        assert_eq!(save_time(now + ms(400), Some(due), Some(now), false), due);
    }

    #[test]
    fn a_change_is_saved_soon_and_without_the_save_of_eframe() {
        let dir = std::env::temp_dir().join(format!("rusty-air-sdr-soon-{}", std::process::id()));
        let path = dir.join("app.ron");
        let store = Some(SettingsFile::open(path.clone()));
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut rx = Receivers::new(&cc, Options { no_engine: true, store, ..Options::default() });
        let mut frame = eframe::Frame::_new_kittest();
        let mut h = Harness::builder().with_size(vec2(1400.0, 840.0)).with_max_steps(60).with_accessibility_check(false).build_ui(move |ui| rx.ui(ui, &mut frame));
        h.run_steps(4);
        assert!(!path.exists(), "nothing was changed");
        h.key_press(egui::Key::F24);
        h.run_steps(2);
        std::thread::sleep(SAVE_AFTER);
        h.run_steps(2);
        assert!(saves::wait(Duration::from_secs(60)));
        assert!(path.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_row_adds_selects_and_closes_receivers() {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let mut rx = Receivers::new(&cc, Options { no_engine: true, ..Options::default() });
        let mut frame = eframe::Frame::_new_kittest();
        // the check of the names is for the tests of the parts; this one is of the row
        // a whole app takes 4 to 6 passes before no new widget turns up (more on a busy machine), as in the other app tests
        let mut h = Harness::builder().with_size(vec2(1400.0, 840.0)).with_max_steps(60).with_accessibility_check(false).build_ui(move |ui| {
            rx.ui(ui, &mut frame);
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::NULL, (rx.apps.len(), rx.shown, rx.heard)));
        });
        let state = |h: &Harness<'_>| h.ctx.data(|d| d.get_temp::<(usize, u8, u8)>(egui::Id::NULL)).unwrap();
        h.run();
        assert_eq!(state(&h), (1, 1, 1));
        h.get_by_label("Add a receiver").click();
        h.run();
        assert_eq!(state(&h), (2, 2, 1));
        h.get_by_label("Hear RX 2").click();
        h.run();
        assert_eq!(state(&h), (2, 2, 2));
        h.get_by_label_contains("RX 1  ").click();
        h.run();
        assert_eq!(state(&h).1, 1);
        // a station armed on RX 2 can be stopped from RX 1
        h.get_by_label_contains("RX 2  ").click();
        h.run();
        h.get_all_by_label("Ham").last().expect("the page button, after the menu").click();
        h.run();
        h.get_by_label("Arm TX").click();
        h.run_steps(3);
        h.get_by_label_contains("RX 1  ").click();
        h.run_steps(3);
        assert!(h.query_by_label_contains("RX 2: ARMED").is_some());
        h.get_by_label("Halt TX").click();
        h.run_steps(3);
        assert!(h.query_by_label_contains("ARMED").is_none() && h.query_by_label_contains("TX armed").is_none());
        h.get_by_label("Close RX 2").click();
        h.run();
        assert_eq!(state(&h), (1, 1, 1));
    }
}
