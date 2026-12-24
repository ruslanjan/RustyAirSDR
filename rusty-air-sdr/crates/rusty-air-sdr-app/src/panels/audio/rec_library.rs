// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The Recording library: the files of the recordings folder with what
//! their names and headers say (length, rate, centre frequency, mode).
//! "Open" makes an IQ recording the source. As in the C++ app, the library
//! reads only names and headers, never the samples; it deletes nothing.

use super::*;
use rusty_air_sdr_source::{FileOptions, probe};
use std::sync::Mutex;

pub(super) const LIBRARY_PANEL: &str = "rec_library";

/// Most files the list shows (the newest first).
const MAX_ROWS: usize = 500;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct RecRow {
    pub name: String,
    pub path: PathBuf,
    pub modified: i64,
    /// False: an audio file (it cannot be a source).
    pub iq: bool,
    pub seconds: f64,
    pub rate: f64,
    pub center: f64,
    /// The mode id of the file name ("rusty_air_sdr_<mode>_..."), or empty.
    pub mode: String,
}

/// The mode id that a RustyAirSDR file name holds.
pub(super) fn mode_of(name: &str) -> String {
    let rest = name.strip_prefix("rusty_air_sdr_audio_").or_else(|| name.strip_prefix("rusty_air_sdr_")).unwrap_or("");
    rest.split('_').next().filter(|m| !m.is_empty() && !m.contains('.')).unwrap_or("").to_owned()
}

fn row_of(path: &Path) -> Option<RecRow> {
    let name = path.file_name()?.to_str()?.to_owned();
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("");
    let md = std::fs::metadata(path).ok()?;
    let modified = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
    let mut r = RecRow { mode: mode_of(&name), name, path: path.to_path_buf(), modified, iq: false, seconds: 0.0, rate: 0.0, center: 0.0 };
    let audio = crate::filedlg::is_audio_recording(&lower);
    match ext {
        "mp3" => {
            r.seconds = md.len() as f64 * 8.0 / (f64::from(rusty_air_sdr_audio::MP3_KBPS) * 1000.0);
        }
        "wav" if audio => {
            if let Ok(h) = rusty_air_sdr_audio::wav::wav_info(path) {
                r.seconds = h.seconds();
                r.rate = f64::from(h.rate);
            }
        }
        // the data file of a SigMF pair: listed by its .sigmf-meta (alone when that is missing or empty)
        _ if ext != "sigmf-meta" && rusty_air_sdr_source::sigmf::has_meta(path) => return None,
        _ if ext == "wav" || ext.starts_with("sigmf-") || IqFormat::from_extension(ext).is_some() => {
            let info = probe(path, &FileOptions::default()).ok()?;
            r.iq = true;
            r.rate = info.rate;
            r.center = info.center;
            if let Some(n) = info.total_samples().filter(|_| info.rate > 0.0) {
                r.seconds = n as f64 / info.rate;
            }
        }
        _ => return None,
    }
    Some(r)
}

/// The recordings of `dir`, the newest first.
pub(super) fn list_recordings(dir: &Path) -> Vec<RecRow> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut rows: Vec<RecRow> = rd.flatten().filter_map(|e| row_of(&e.path())).collect();
    rows.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.name.cmp(&b.name)));
    rows.truncate(MAX_ROWS);
    rows
}

pub(super) fn length_text(sec: f64) -> String {
    if sec <= 0.0 {
        return String::new();
    }
    let s = sec.round() as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

fn rate_text(r: &RecRow) -> String {
    match r.rate {
        x if x <= 0.0 => String::new(),
        x if r.iq => format!("{:.3} Msps", x / 1e6),
        x => format!("{:.1} kHz", x / 1e3),
    }
}

fn center_text(r: &RecRow) -> String {
    if r.center > 0.0 { format!("{:.3} MHz", r.center / 1e6) } else { String::new() }
}

const TIP_OPEN: &str = "Makes this recording the IQ file source, as File > Open IQ file";

/// What was pressed in the list.
#[derive(Default)]
struct Act {
    open: Option<PathBuf>,
    /// A note was edited, and its field was left.
    save: bool,
    /// A letter of a note was typed.
    typed: bool,
}

pub(super) struct LibraryPanel {
    dir: Arc<Mutex<String>>,
    shown_dir: String,
    rows: Vec<RecRow>,
    search: String,
    loaded: bool,
    /// The tags of the saved notes.
    tags: Vec<String>,
    /// The recording whose buttons are shown (phone).
    selected: Option<PathBuf>,
    /// The last tap opened it: the page scrolls to its buttons.
    opened: bool,
    /// The note of `selected` had the keyboard in the last frame.
    typing: bool,
    notes: std::collections::BTreeMap<String, String>,
    error: String,
    /// `filedlg::moves_done` and "no storage access" when the folder was read.
    seen: (u32, bool),
    /// The folder is the shared one, and the app may not read it yet (an older Android).
    closed: bool,
    /// When the list was drawn last (egui's clock).
    drawn: f64,
    /// When `files` was looked at.
    looked: f64,
    files: (Option<std::time::SystemTime>, bool),
}

/// When a file came or went, and if a recording runs.
fn files_now(dir: &str) -> (Option<std::time::SystemTime>, bool) {
    (std::fs::metadata(dir).and_then(|m| m.modified()).ok(), crate::panels::busy::recording())
}

fn now_seen() -> (u32, bool) {
    (crate::filedlg::moves_done(), crate::filedlg::shared_problem().is_some())
}

fn note_id(name: &str) -> egui::Id {
    egui::Id::unique(("rec-note", name))
}

impl LibraryPanel {
    pub(super) fn new(dir: Arc<Mutex<String>>) -> LibraryPanel {
        LibraryPanel { dir, shown_dir: String::new(), rows: Vec::new(), search: String::new(), loaded: false, tags: Vec::new(), selected: None, opened: false, typing: false, notes: Default::default(), error: String::new(), seen: (0, false), closed: false, drawn: 0.0, looked: 0.0, files: (None, false) }
    }

    fn reload(&mut self) {
        self.shown_dir = self.dir.lock().map(|d| d.clone()).unwrap_or_default();
        self.rows = list_recordings(Path::new(&self.shown_dir));
        self.seen = now_seen();
        self.files = files_now(&self.shown_dir);
        self.closed = self.seen.1 && std::fs::read_dir(&self.shown_dir).is_err();
        // a file that cannot be read now would be closed to the notes until the next start
        self.notes = if self.closed { Default::default() } else { rec_notes::load(Path::new(&self.shown_dir)) };
        self.loaded = true;
        self.read_tags();
    }

    /// New recordings come into the list by themselves: when it is opened again, and while it is open. The notes stay as they
    /// are: one may be typed in now.
    fn look_for_files(&mut self, now: f64) {
        let again = now - self.drawn > 1.0;
        self.drawn = now;
        if !again && now - self.looked < 1.0 {
            return;
        }
        self.looked = now;
        let files = files_now(&self.shown_dir);
        if again || files != self.files {
            self.files = files;
            self.rows = list_recordings(Path::new(&self.shown_dir));
        }
    }

    /// The row of tags follows the saved notes, not each key: a new row above the list would move the field one types in.
    fn read_tags(&mut self) {
        self.tags = self.notes.values().flat_map(|n| rec_notes::tags(n)).map(str::to_owned).collect();
        self.tags.sort();
        self.tags.dedup();
    }

    fn matches(&self, r: &RecRow, words: &[String]) -> bool {
        let lower = format!("{} {}", r.name, self.notes.get(&r.name).map_or("", String::as_str)).to_lowercase();
        words.iter().all(|w| lower.contains(w))
    }

    /// The note of a recording; `act` says when it has to be saved.
    fn note_field(&mut self, ui: &mut Ui, r: &RecRow, width: f32, act: &mut Act) {
        let note = self.notes.entry(r.name.clone()).or_default();
        // the file name, not the place in the list: what comes above it must not take the focus away
        let id = note_id(&r.name);
        let e = ui.add(egui::TextEdit::singleline(note).id(id).desired_width(width).hint_text("note #tag"));
        e.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, format!("Note of {}", r.name)));
        act.save |= e.lost_focus();
        act.typed |= e.changed();
    }

    fn table(&mut self, ui: &mut Ui, shown: &[RecRow]) -> Act {
        let mut act = Act::default();
        // a bar with its own place: the floating one lies over the last row and does not show that there is more
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        egui::ScrollArea::both().max_height(380.0).show(ui, |ui| {
            egui::Grid::new("rec-library").striped(true).num_columns(8).show(ui, |ui| {
                for h in ["", "File", "Date (UTC)", "Length", "Rate", "Centre", "Recorded in", "Note and #tags"] {
                    ui.strong(h);
                }
                ui.end_row();
                for r in shown {
                    // first, so that a narrow window does not hide them
                    ui.horizontal(|ui| {
                        if r.iq {
                            if ui.small_button("Open").on_hover_text(TIP_OPEN).clicked() {
                                act.open = Some(r.path.clone());
                            }
                        } else {
                            ui.weak("audio");
                        }
                        if ui.small_button("Copy path").on_hover_text("Copies the path of the file").clicked() {
                            ui.ctx().copy_text(r.path.to_string_lossy().into_owned());
                        }
                    });
                    ui.label(&r.name).on_hover_text(r.path.to_string_lossy());
                    ui.label(if r.modified > 0 { Utc::from_unix(r.modified).text() } else { String::new() });
                    ui.label(length_text(r.seconds));
                    ui.label(rate_text(r));
                    ui.label(center_text(r));
                    ui.label(&r.mode);
                    self.note_field(ui, r, 160.0, &mut act);
                    ui.end_row();
                }
            });
        });
        act
    }

    /// The phone: two lines for each recording; a tap opens its buttons and its note below it.
    fn phone_rows(&mut self, ui: &mut Ui, shown: &[RecRow]) -> Act {
        let mut act = Act::default();
        let (mut pick, mut typing) = (None, false);
        for r in shown {
            let on = self.selected.as_ref() == Some(&r.path);
            let date = if r.modified > 0 { format!("{} UTC", Utc::from_unix(r.modified).text()) } else { String::new() };
            let kind = if r.iq { "IQ" } else { "audio" };
            let second = [date, length_text(r.seconds), rate_text(r), center_text(r), r.mode.clone(), kind.to_owned()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ");
            let row = crate::widgets::sheet::two_lines(ui, on, &r.name, &second);
            let top = ui.cursor().top();
            if row.clicked() {
                pick = Some((!on).then(|| r.path.clone()));
            }
            if !on {
                continue;
            }
            ui.horizontal_wrapped(|ui| {
                if r.iq && ui.button("Open").on_hover_text(TIP_OPEN).clicked() {
                    act.open = Some(r.path.clone());
                }
                if ui.button("Copy path").clicked() {
                    ui.ctx().copy_text(r.path.to_string_lossy().into_owned());
                }
                if !r.iq {
                    ui.weak("Audio: play it with a music app.");
                }
            });
            self.note_field(ui, r, ui.available_width(), &mut act);
            // the last recording: what the tap opened is not left below the screen
            if std::mem::take(&mut self.opened) {
                ui.scroll_to_rect(egui::Rect::from_min_max(egui::pos2(row.rect.left(), top), ui.min_rect().max), None);
            }
            // the keyboard covers the lower half of a phone: the note that one types in goes above it
            typing = ui.memory(|m| m.has_focus(note_id(&r.name)));
            if typing && !self.typing {
                ui.scroll_to_rect(row.rect, Some(egui::Align::TOP));
            }
            ui.separator();
        }
        self.typing = typing;
        // after the rows: the note of the open one must still be drawn to say that it was edited
        if let Some(p) = pick {
            self.opened = p.is_some();
            self.selected = p;
        }
        if self.typing {
            // room to scroll the last note above the keyboard
            ui.add_space(0.5 * ui.ctx().content_rect().height());
        }
        act
    }
}

/// Android: where the recordings are that it does not show to the app. True: open the file list, which has the picker.
fn earlier_line(ui: &mut Ui) -> bool {
    ui.add(egui::Label::new(egui::RichText::new(crate::filedlg::EARLIER).weak()).wrap());
    ui.button("Open IQ file…").on_hover_text("The list of IQ files, with the file picker of Android").clicked()
}

impl Panel for LibraryPanel {
    fn id(&self) -> &'static str {
        LIBRARY_PANEL
    }
    fn title(&self) -> &str {
        "Recording library"
    }
    fn group(&self) -> PanelGroup {
        PanelGroup::Radio
    }
    fn window_size(&self) -> [f32; 2] {
        [1120.0, 460.0]
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        let dir_now = self.dir.lock().map(|d| d.clone()).unwrap_or_default();
        if !self.loaded || dir_now != self.shown_dir || self.seen != now_seen() {
            self.reload();
        }
        self.look_for_files(ui.input(|i| i.time));
        let phone = crate::widgets::sheet::phone(ui);
        if !phone {
            ui.set_min_width(640.0);
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Refresh").clicked() {
                self.reload();
                crate::notice::show(ui.ctx(), format!("{} recordings in the folder", self.rows.len()));
            }
            if ui.button("Open folder").on_hover_text("Open the recordings folder in the file manager").clicked() {
                crate::widgets::codecs::reveal(ui.ctx(), Path::new(&self.shown_dir));
            }
            ui.weak(crate::filedlg::folder_text(&self.shown_dir));
        });
        let search = ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search the file names and the notes").desired_width(300.0_f32.min(ui.available_width())));
        search.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Search the file names and the notes"));
        if crate::filedlg::own_files_only() && earlier_line(ui) {
            cx.requests.pick_file = true;
        }
        if self.seen.1 {
            crate::filedlg::access_line(ui);
        }
        if self.closed {
            return;
        }
        if self.rows.is_empty() {
            ui.weak(if crate::filedlg::own_files_only() {
                "No recordings since the app was installed. Use Record IQ or Record audio."
            } else {
                "No recordings in this folder yet. Use Record IQ or Record audio, or put a SigMF or WAV file here."
            });
            return;
        }
        let words: Vec<String> = self.search.to_lowercase().split_whitespace().map(str::to_owned).collect();
        if !self.tags.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Tags:");
                for t in self.tags.iter().take(24) {
                    if ui.selectable_label(self.search == *t, t).clicked() {
                        self.search = if self.search == *t { String::new() } else { t.clone() };
                    }
                }
            });
        }
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
        let shown: Vec<RecRow> = self.rows.iter().filter(|r| self.matches(r, &words)).cloned().collect();
        if shown.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.weak(format!("No recording matches the search. {} are hidden.", self.rows.len()));
                if ui.button("Clear search").clicked() {
                    self.search.clear();
                }
            });
            return;
        }
        let act = if phone { self.phone_rows(ui, &shown) } else { self.table(ui, &shown) };
        if act.save {
            // the start of the app is just adding the notes of the old folder to this file
            if crate::filedlg::moving().is_some() {
                rec_notes::add(&mut self.notes, rec_notes::load(Path::new(&self.shown_dir)));
            }
            self.error = rec_notes::result(rec_notes::save(Path::new(&self.shown_dir), &self.notes));
            self.read_tags();
        } else if act.typed && crate::filedlg::moving().is_none() {
            // each letter: Android can end the app while the field still has the keyboard
            let _ = rec_notes::save(Path::new(&self.shown_dir), &self.notes);
        }
        if let Some(p) = act.open {
            cx.requests.open_file = Some(p.to_string_lossy().into_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_lists_iq_and_audio_files() {
        let dir = std::env::temp_dir().join(format!("rusty-air-sdr-lib-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 1 s of cu8 at 1 Msps; the rate and the centre come from the name
        std::fs::write(dir.join("rusty_air_sdr_fm_98.000MHz_1Msps_20261017-101500.cu8"), vec![127u8; 2_000_000]).unwrap();
        let mut w = rusty_air_sdr_audio::WavWriter::create(dir.join("rusty_air_sdr_audio_am_7.100MHz_20261017-101500.wav"), 48_000, 1).unwrap();
        w.write_f32(&vec![0.0; 96_000]).unwrap();
        w.finish().unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        // an older version was ended while it recorded: no .sigmf-meta
        let lone = dir.join("rusty_air_sdr_dmr_430.000MHz_1Msps_20261017-101500.sigmf-data");
        std::fs::write(&lone, vec![3u8; 3_000_000]).unwrap();
        let rows = list_recordings(&dir);
        let r = rows.iter().find(|r| r.path == lone).unwrap();
        assert_eq!((r.iq, r.rate, r.center, r.seconds), (true, 1e6, 430e6, 1.5));
        std::fs::remove_file(&lone).unwrap();
        let rows = list_recordings(&dir);
        assert_eq!(rows.len(), 2);
        let iq = rows.iter().find(|r| r.iq).unwrap();
        assert_eq!((iq.mode.as_str(), iq.rate, iq.center), ("fm", 1e6, 98e6));
        assert!((iq.seconds - 1.0).abs() < 1e-6);
        let audio = rows.iter().find(|r| !r.iq).unwrap();
        assert_eq!((audio.mode.as_str(), audio.rate), ("am", 48_000.0));
        assert_eq!(length_text(audio.seconds), "0:02");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_line_about_an_earlier_install_fits_a_small_phone() {
        use egui_kittest::kittest::Queryable;
        let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(320.0, 300.0)).build_ui_state(|ui, on: &mut bool| *on |= earlier_line(ui), false);
        h.run();
        assert!(h.get_by_label_contains("before a reinstall").rect().right() <= 320.0);
        h.get_by_label("Open IQ file…").click();
        h.run();
        assert!(*h.state());
    }

    #[test]
    fn names_and_lengths() {
        assert_eq!(mode_of("rusty_air_sdr_dvb_554.000MHz_10Msps_20261009-071530.cs8"), "dvb");
        assert_eq!(mode_of("capture.cu8"), "");
        assert_eq!(length_text(3725.0), "1:02:05");
        assert_eq!(length_text(0.0), "");
    }
}
