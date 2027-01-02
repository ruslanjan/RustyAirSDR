// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Directory discovery and reusable search results for the recording library.

use rusty_air_sdr_source::{FileOptions, IqFormat, probe};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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

fn candidate(path: &Path) -> Option<RecRow> {
    let name = path.file_name()?.to_str()?.to_owned();
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("");
    if !matches!(ext, "mp3" | "wav") && !ext.starts_with("sigmf-") && IqFormat::from_extension(ext).is_none() {
        return None;
    }
    let md = std::fs::metadata(path).ok()?;
    let modified = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
    let mut row = RecRow { mode: mode_of(&name), name, path: path.to_path_buf(), modified, iq: false, seconds: 0.0, rate: 0.0, center: 0.0 };
    if ext == "mp3" {
        row.seconds = md.len() as f64 * 8.0 / (f64::from(rusty_air_sdr_audio::MP3_KBPS) * 1000.0);
    }
    Some(row)
}

fn probe_row(mut r: RecRow) -> Option<RecRow> {
    let path = &r.path;
    let lower = r.name.to_ascii_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("");
    let audio = crate::filedlg::is_audio_recording(&lower);
    match ext {
        "mp3" => {}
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
    latest(rd.flatten().filter_map(|e| candidate(&e.path())).collect())
}

fn latest(mut rows: Vec<RecRow>) -> Vec<RecRow> {
    rows.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.name.cmp(&b.name)));
    // A rejected header or a redundant SigMF data file must not spend a slot.
    rows.into_iter().filter_map(probe_row).take(MAX_ROWS).collect()
}

/// Older versions listed a Rewind clip under the name of its data file until it was complete: a note that was typed
/// then goes to the `.sigmf-meta` that the list shows, when that has none.
pub(super) fn take_old_names(rows: &[RecRow], notes: &mut std::collections::BTreeMap<String, String>) {
    for r in rows {
        if let Some(stem) = r.name.strip_suffix(".sigmf-meta")
            && notes.get(&r.name).is_none_or(|n| n.trim().is_empty())
            && let Some(old) = notes.remove(&format!("{stem}.cs8"))
        {
            notes.insert(r.name.clone(), old);
        }
    }
}

/// Indices stay valid until the directory is replaced. Notes can change the
/// members of a search, but never the order in which recordings are displayed.
#[derive(Default)]
pub(super) struct Catalog {
    rows: Vec<RecRow>,
    filter: Option<String>,
    indices: Vec<usize>,
}

impl Catalog {
    pub(super) fn replace(&mut self, rows: Vec<RecRow>, notes: &mut BTreeMap<String, String>) {
        take_old_names(&rows, notes);
        self.rows = rows;
        self.indices.clear();
        self.filter = None;
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn notes_changed(&mut self) {
        self.filter = None;
    }

    pub(super) fn filter(&mut self, query: &str, notes: &BTreeMap<String, String>) {
        if self.filter.as_deref() == Some(query) {
            return;
        }
        self.filter = Some(query.to_owned());
        self.indices.clear();
        let lower = query.to_lowercase();
        let words: Vec<_> = lower.split_whitespace().collect();
        if words.is_empty() {
            self.indices.extend(0..self.rows.len());
            return;
        }
        for (index, row) in self.rows.iter().enumerate() {
            let note = notes.get(&row.name).map_or("", String::as_str);
            let text = format!("{} {note}", row.name).to_lowercase();
            if words.iter().all(|&word| text.contains(word)) {
                self.indices.push(index);
            }
        }
    }

    pub(super) fn shown(&self) -> impl ExactSizeIterator<Item = &RecRow> {
        self.indices.iter().map(|&i| &self.rows[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recording(i: usize) -> RecRow {
        let name = format!("rusty_air_sdr_audio_fm_98.000MHz_{i:05}.mp3");
        RecRow {
            path: Path::new("recordings").join(&name), name, modified: (i / 2) as i64,
            iq: false, seconds: 12.0, rate: 0.0, center: 0.0, mode: "fm".into(),
        }
    }

    #[test]
    fn latest_skips_failed_probes_before_limiting_and_breaks_ties_by_name() {
        let mut rows: Vec<_> = (0..MAX_ROWS + 2).rev().map(recording).collect();
        let mut unreadable = recording(1000);
        unreadable.name = "missing.sigmf-meta".into();
        unreadable.path = PathBuf::new();
        rows.push(unreadable);
        let shown = latest(rows);
        assert_eq!(shown.len(), MAX_ROWS);
        assert_eq!(shown[0], recording(MAX_ROWS));
        assert_eq!(shown[1], recording(MAX_ROWS + 1));
        assert_eq!(shown.last(), Some(&recording(3)));
    }

    #[test]
    fn changing_notes_and_replacing_rows_both_invalidate_the_same_query() {
        let mut catalog = Catalog::default();
        let mut notes = BTreeMap::from([(recording(2).name, "FÄHRE #port".to_owned())]);
        catalog.replace(vec![recording(1), recording(2)], &mut notes);
        for _ in 0..2 {
            catalog.filter("  ", &notes);
            assert_eq!(catalog.shown().len(), 2);
        }
        let query = "FM fähre #PORT";
        catalog.filter(query, &notes);
        assert!(std::ptr::eq(catalog.shown().next().unwrap(), &catalog.rows[1]));
        notes.clear();
        catalog.notes_changed();
        catalog.filter(query, &notes);
        assert_eq!(catalog.shown().len(), 0);
        notes.insert(recording(3).name, "fähre #port".into());
        catalog.replace(vec![recording(3)], &mut notes);
        catalog.filter(query, &notes);
        assert_eq!(catalog.shown().next(), Some(&recording(3)));
    }

    #[test]
    #[ignore = "manual timings"]
    fn measure_library_filter() {
        use std::{hint::black_box, time::Instant};
        let rows: Vec<_> = (0..MAX_ROWS).map(recording).collect();
        let mut notes = rows.iter().map(|r| (r.name.clone(), "Ferry #port".to_owned())).collect();
        let mut catalog = Catalog::default();
        catalog.replace(rows, &mut notes);
        let expected = MAX_ROWS * recording(0).name.len();
        for query in ["", "FM #port"] {
            let start = Instant::now();
            for _ in 0..200 {
                let words: Vec<String> = black_box(query).to_lowercase().split_whitespace().map(str::to_owned).collect();
                let shown: Vec<RecRow> = catalog.rows.iter().filter(|r| {
                    let text = format!("{} {}", r.name, notes.get(&r.name).map_or("", String::as_str)).to_lowercase();
                    words.iter().all(|w| text.contains(w))
                }).cloned().collect();
                assert_eq!(black_box(shown.iter().map(|r| r.name.len()).sum::<usize>()), expected);
            }
            let old = start.elapsed();
            let start = Instant::now();
            for _ in 0..200 {
                catalog.filter(black_box(query), &notes);
                assert_eq!(black_box(catalog.shown().map(|r| r.name.len()).sum::<usize>()), expected);
            }
            println!("500 recordings x 200, {query:?}, clone {old:?}, borrowed {:?}", start.elapsed());
        }
    }
}
