// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The Android app. Android's `NativeActivity` loads the library of
//! `crates/rusty-air-sdr-android`, and its `android_main` calls [`android_main`]
//! here on a thread of its own.
//!
//! What is different from the desktop program:
//! * the data, the settings and the logs are in the app's own folder (the
//!   internal storage of the app), because Android has no home folder;
//! * USB radios come from the USB service of Android (`usb`);
//! * the log also goes to `logcat` (tag `RustyAirSDR`);
//! * a foreground service keeps the app running while it receives or records
//!   and another app is on the screen (`service`);
//! * the window is the whole screen, and the app starts with the phone
//!   layout and the touch interface (`app::mobile`).

mod insets;
mod picker;
mod service;
mod storage;
mod usb;

pub(crate) use picker::{pick_copied, pick_file, take_picked};
pub(crate) use service::AndroidService;
pub(crate) use storage::{open_folder, shared_dir};

pub use android_activity::AndroidApp;

use crate::android_current::Current;
use crate::app::Options;
use std::ffi::CString;
use std::path::Path;

/// The names of the environment variables that the app reads for its folders.
const DATA_DIR_ENV: &str = "RUSTYAIRSDR_DATA_DIR";
const STATE_DIR_ENV: &str = "XDG_STATE_HOME";
const TMP_DIR_ENV: &str = "TMPDIR";

/// Priorities of `android/log.h`.
const ANDROID_LOG_INFO: libc::c_int = 4;
const ANDROID_LOG_WARN: libc::c_int = 5;
const ANDROID_LOG_ERROR: libc::c_int = 6;

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(prio: libc::c_int, tag: *const libc::c_char, text: *const libc::c_char) -> libc::c_int;
}

/// The activity that is current, for the calls to Java and the insets of the
/// screen. Android can make the activity again in the same process: each
/// [`android_main`] puts its `AndroidApp` here and takes it out at its end.
static APP: Current<AndroidApp> = Current::new();

/// The parts of the start that are for the process, not for one activity.
static PROCESS: std::sync::Once = std::sync::Once::new();

/// The current activity and its number (`None`: there is no activity). The
/// caller holds the copy during its Java calls, so that the reference to the
/// activity stays valid when the activity ends in this time.
pub(super) fn current() -> Option<(u64, AndroidApp)> {
    APP.get()
}

/// Takes the activity out of [`APP`] when `android_main` ends (also when it
/// ends with a panic), with all that belongs to that activity.
struct ActivityEnd(u64);

impl Drop for ActivityEnd {
    fn drop(&mut self) {
        if APP.clear(self.0) {
            forget_activity_state();
        }
    }
}

/// Forgets what was read from or started on an activity that is not the
/// current one: the insets of its window and its open file picker (the
/// answer of that picker never comes to the new activity).
fn forget_activity_state() {
    insets::forget();
    crate::picker::reset();
}

/// Most height of a system bar that the app leaves free, points.
const MAX_INSET: f32 = 96.0;

/// The height of the parts of the window that the system bars cover: (top,
/// bottom) in points. `window_px`: the height of the window in pixels;
/// `content`: the top and the bottom of the free part in pixels (Android's
/// content rectangle; all zero before Android has set it).
pub(crate) fn insets_of(window_px: f32, content: (i32, i32), pixels_per_point: f32) -> (f32, f32) {
    let (top, bottom) = (content.0 as f32, content.1 as f32);
    if pixels_per_point <= 0.0 || bottom <= top || window_px <= 0.0 {
        return (0.0, 0.0);
    }
    let pt = |px: f32| (px / pixels_per_point).clamp(0.0, MAX_INSET);
    (pt(top), pt(window_px - bottom))
}

/// Keeps the status bar and the navigation bar of Android free: an empty
/// panel at each side of the window that a bar covers.
pub(crate) fn inset_panels(ui: &mut egui::Ui) {
    let Some((activity, app)) = current() else {
        return;
    };
    let r = app.content_rect();
    let ppp = ui.ctx().pixels_per_point();
    let window_px = ui.ctx().viewport_rect().height() * ppp;
    let (top, bottom) = insets::insets(activity, insets_of(window_px, (r.top, r.bottom), ppp), ppp, MAX_INSET);
    if top > 0.0 {
        egui::Panel::top("android-inset-top").exact_size(top).show_separator_line(false).show(ui, |_| {});
    }
    if bottom > 0.0 {
        egui::Panel::bottom("android-inset-bottom").exact_size(bottom).show_separator_line(false).show(ui, |_| {});
    }
    // the app gets no event when Android changes the insets: look again after
    // a turn, and while a bar is at the side (a turn by 180 degrees moves it
    // to the other side in a window of the same size)
    let size = ui.ctx().viewport_rect().size();
    let turned = ui.ctx().data_mut(|d| std::mem::replace(d.get_temp_mut_or(egui::Id::new("android-inset-size"), egui::Vec2::ZERO), size)) != size;
    // the bar of the three buttons is at the side when the phone is on its side
    let (left, right) = insets::sides(activity, ppp, MAX_INSET);
    if turned || left > 0.0 || right > 0.0 {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    }
    if left > 0.0 {
        egui::Panel::left("android-inset-left").exact_size(left).resizable(false).show_separator_line(false).show(ui, |_| {});
    }
    if right > 0.0 {
        egui::Panel::right("android-inset-right").exact_size(right).resizable(false).show_separator_line(false).show(ui, |_| {});
    }
}

/// Writes one line to `logcat`.
pub(crate) fn logcat(level: log::Level, text: &str) {
    let prio = match level {
        log::Level::Error => ANDROID_LOG_ERROR,
        log::Level::Warn => ANDROID_LOG_WARN,
        _ => ANDROID_LOG_INFO,
    };
    let Ok(text) = CString::new(text.replace('\0', " ")) else {
        return;
    };
    // SAFETY: the two pointers are C strings that live until the call returns.
    unsafe {
        __android_log_write(prio, c"RustyAirSDR".as_ptr(), text.as_ptr());
    }
}

/// Points the app's folders into `dir` (the internal storage of the app).
/// `files`: the files folder of the app on the shared storage.
fn set_folders(dir: &Path, files: Option<&Path>) {
    let set = |key: &str, sub: &str| {
        let p = dir.join(sub);
        let _ = std::fs::create_dir_all(&p);
        // SAFETY: `android_main` calls this once, at the start of the process
        // (`PROCESS`), before it starts a thread, so no other thread of the
        // app reads or writes the environment at this time.
        unsafe { std::env::set_var(key, &p) };
    };
    set(DATA_DIR_ENV, "data");
    set(STATE_DIR_ENV, "state");
    set(TMP_DIR_ENV, "tmp");
    let files = files.map_or_else(|| dir.join("files"), Path::to_path_buf);
    let _ = std::fs::create_dir_all(&files);
    // SAFETY: as above.
    unsafe { std::env::set_var(crate::filedlg::FILES_DIR_ENV, &files) };
    // The user cannot open the internal storage, so the plugins are read
    // from the files folder (a plugin is data: docs/PLUGINS.md).
    let plugins = files.join("plugins");
    let _ = std::fs::create_dir_all(&plugins);
    // SAFETY: as above.
    unsafe { std::env::set_var("RUSTYAIRSDR_PLUGIN_DIR", &plugins) };
    // the codec files that the user put into the files folder (`codec_import`)
    let from = files.join("codecs");
    let _ = std::fs::create_dir_all(&from);
    if let Some(text) = crate::codec_import::import_dir(&from, &dir.join("data").join("codecs")).text() {
        crate::filedlg::set_notice(text);
    }
}

/// The start of the process: the folders, the log, the USB service and the
/// plugins. Android calls [`android_main`] again when it makes the activity
/// again in the same process; these parts are not done a second time.
fn start_process(app: &AndroidApp) {
    if let Some(d) = app.internal_data_path() {
        set_folders(&d, app.external_data_path().as_deref());
    }
    crate::applog::init();
    rusty_air_sdr_source::usbhost::set_host(Box::new(usb::AndroidUsb));
    // the plugins (docs/PLUGINS.md), before the first use of the mode list
    rusty_air_sdr_plugin::install_system();
}

/// The Android app: sets the folders, the log and the USB service, then
/// runs the window until Android closes the activity. Android calls it once
/// for each activity that it makes, so more than once in a process is possible.
pub fn android_main(app: AndroidApp) {
    PROCESS.call_once(|| start_process(&app));
    // This activity is the current one from now on. What an older activity
    // left (it can end later than this start) is not for this one.
    let number = APP.set(app.clone());
    forget_activity_state();
    rusty_air_sdr_store::saves::new_run();
    let _end = ActivityEnd(number);
    log::info!("Android activity {number} started");
    // before the window: the panels take their folders when they are made
    static SHARED: std::sync::Once = std::sync::Once::new();
    SHARED.call_once(crate::filedlg::start_shared_dir);
    let mut native = crate::native_options(false, None);
    // eframe has no default folder for its settings file on Android
    native.persistence_path = app.internal_data_path().map(|d| d.join("settings").join("app.ron"));
    native.android_app = Some(app);
    // the app writes this file itself, and eframe gets another one: `opts` must go to the window
    let opts = Options { store: crate::settings_file::SettingsFile::of_window(&mut native), ..Options::default() };
    if let Some(p) = native.persistence_path.as_ref().and_then(|p| p.parent()) {
        let _ = std::fs::create_dir_all(p);
    }
    let end = service::run_window(native, opts);
    log::info!("the Android activity {number} closed ({end:?})");
    log::logger().flush();
}
