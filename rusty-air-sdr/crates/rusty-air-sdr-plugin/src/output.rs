// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What a plugin reported during one call, with a limit on each item. A
//! plugin cannot fill the memory of the program or put control characters
//! into the tables: text is cut and cleaned, counts are limited, numbers
//! that are not finite are dropped.

use rusty_air_sdr_core::{AudioBlock, Decode, ImageOut, ModeId, RxOutput, TableOut, TextOut};

pub const MAX_DECODES: usize = 256;
pub const MAX_FIELDS: usize = 32;
pub const MAX_CELL: usize = 512;
pub const MAX_KEY: usize = 64;
const MAX_TEXT_BYTES: usize = 64 << 10;
const MAX_AUDIO_SECONDS: usize = 2;
const MAX_TABLES: usize = 8;
const MAX_COLUMNS: usize = 24;
const MAX_ROWS: usize = 2000;
const MAX_IMAGES: usize = 4;
const MAX_IMAGE_SIDE: u32 = 4096;
pub const MAX_IMAGE_BYTES: usize = 4 << 20;
const MAX_LOG_LINES: usize = 20;
/// The most tables without a definition that one instance is warned about.
const MAX_UNDEFINED: usize = 8;

/// At most `max` bytes (on a character boundary), control characters as spaces.
pub fn clean(s: &str, max: usize) -> String {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end]
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// The text of an error on one line, at most 1000 bytes: a library can give an error of many lines.
pub fn one_line(s: &str) -> String {
    clean(&s.split_whitespace().collect::<Vec<_>>().join(" "), 1000)
}

/// The status text of a plugin. The words with which the program says that a plugin stopped are for
/// the program only: a plugin cannot look as if it failed.
pub fn status_text(s: &str) -> String {
    let s = clean(s, 200);
    if s.trim_start().starts_with(crate::STOPPED) { format!("the plugin says: {s}") } else { s }
}

/// The output of a plugin instance that the receiver has not taken yet.
#[derive(Default)]
pub struct Pending {
    pub decodes: Vec<Decode>,
    open_decode: Option<Decode>,
    text: Vec<TextOut>,
    text_bytes: usize,
    audio: Vec<f32>,
    audio_rate: u32,
    /// In the order in which the plugin defined them.
    tables: Vec<TableOut>,
    changed: Vec<String>,
    /// The tables that the plugin did not define or write since the last reset, the oldest first.
    idle: Vec<String>,
    /// Tables that a new one replaced: they are reported empty one time.
    replaced: Vec<TableOut>,
    images: Vec<ImageOut>,
    image_keys: Vec<String>,
    pub status: String,
    pub locked: bool,
    pub snr_db: Option<f32>,
    log_lines: usize,
    /// The tables that got a row but have no definition: one warning for each.
    undefined: Vec<String>,
    /// Items that were dropped because a limit was reached (docs/PLUGINS.md, section 9).
    pub dropped: u64,
    /// The log has a warning about them.
    told: bool,
}

impl Pending {
    pub fn decode_begin(&mut self, mode: ModeId, summary: &str) {
        self.open_decode = Some(Decode::new(mode, clean(summary, MAX_CELL)));
    }

    pub fn decode_field(&mut self, key: &str, value: &str) {
        let Some(d) = &mut self.open_decode else { return };
        if d.fields.len() < MAX_FIELDS {
            d.fields.push((clean(key, MAX_KEY), clean(value, MAX_CELL)));
        } else {
            self.dropped += 1;
        }
    }

    pub fn decode_position(&mut self, lat: f64, lon: f64) {
        if let Some(d) = self.open_decode.take() {
            // `at` refuses a position that is not on the Earth
            self.open_decode = Some(d.at(lat, lon));
        }
    }

    pub fn decode_end(&mut self) {
        if let Some(d) = self.open_decode.take() {
            if self.decodes.len() < MAX_DECODES {
                self.decodes.push(d);
            } else {
                self.dropped += 1;
            }
        }
    }

    pub fn text(&mut self, channel: &str, text: &str) {
        if self.text_bytes + text.len() > MAX_TEXT_BYTES {
            self.dropped += 1;
            return;
        }
        self.text_bytes += text.len();
        let channel = if channel.is_empty() {
            "plugin".to_owned()
        } else {
            clean(channel, MAX_KEY)
        };
        // running text keeps its new lines, nothing else
        let text = text
            .chars()
            .map(|c| if c.is_control() && c != '\n' { ' ' } else { c })
            .collect();
        self.text.push(TextOut { channel, text });
    }

    /// Mono audio. A block with another rate than the block before it in the same call is dropped.
    pub fn audio(&mut self, samples: impl ExactSizeIterator<Item = f32>, rate: u32) {
        if !(4000..=192_000).contains(&rate) || (!self.audio.is_empty() && rate != self.audio_rate)
        {
            self.dropped += 1;
            return;
        }
        self.audio_rate = rate;
        let room = (rate as usize * MAX_AUDIO_SECONDS).saturating_sub(self.audio.len());
        self.dropped += u64::from(samples.len() > room);
        self.audio.extend(samples.take(room).map(|x| {
            if x.is_finite() {
                x.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        }));
    }

    pub fn table_define(&mut self, key: &str, title: &str, columns: &str) {
        let key = clean(key, MAX_KEY);
        let at = self.tables.iter().position(|t| t.key == key);
        if at.is_none() && self.tables.len() >= MAX_TABLES {
            // a plugin can have other tables after each reset: they take the places of the old ones
            let Some(i) = self.idle.first().and_then(|old| self.tables.iter().position(|t| t.key == *old)) else {
                self.dropped += 1;
                return;
            };
            self.idle.remove(0);
            self.replaced.push(self.tables.remove(i));
        }
        self.idle.retain(|k| *k != key);
        self.replaced.retain(|t| t.key != key);
        let columns = columns
            .split('\t')
            .take(MAX_COLUMNS)
            .map(|c| clean(c, MAX_KEY))
            .collect();
        let t = TableOut {
            key: key.clone(),
            title: clean(title, 128),
            columns,
            rows: Vec::new(),
        };
        match at {
            Some(i) => self.tables[i] = t,
            None => self.tables.push(t),
        }
        self.changed.push(key);
    }

    /// A new row at the top of a table that was defined before. A table that was not
    /// defined drops the row; the first time for each key, the text of a warning comes back.
    pub fn table_row(&mut self, key: &str, cells: &str) -> Option<String> {
        let key = clean(key, MAX_KEY);
        let Some(t) = self.tables.iter_mut().find(|t| t.key == key) else {
            if self.undefined.len() >= MAX_UNDEFINED || self.undefined.contains(&key) {
                return None;
            }
            let why = format!(
                "the rows of the table \"{key}\" are dropped: call table_define for it first \
                 (at most {MAX_TABLES} tables)"
            );
            self.undefined.push(key);
            return Some(why);
        };
        let mut row: Vec<String> = cells
            .split('\t')
            .take(t.columns.len())
            .map(|c| clean(c, MAX_CELL))
            .collect();
        row.resize(t.columns.len(), String::new());
        t.rows.insert(0, row);
        t.rows.truncate(MAX_ROWS);
        self.idle.retain(|k| *k != key);
        self.changed.push(key);
        None
    }

    pub fn table_clear(&mut self, key: &str) {
        let key = clean(key, MAX_KEY);
        if let Some(t) = self.tables.iter_mut().find(|t| t.key == key) {
            t.rows.clear();
            self.changed.push(key);
        }
    }

    /// True when an image of this size is permitted (the host then reads the pixels).
    pub fn image_ok(&self, width: i32, height: i32) -> Option<usize> {
        let (w, h) = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
        let bytes = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
        (w > 0 && h > 0 && w <= MAX_IMAGE_SIDE && h <= MAX_IMAGE_SIDE && bytes <= MAX_IMAGE_BYTES)
            .then_some(bytes)
    }

    pub fn image(
        &mut self,
        key: &str,
        title: &str,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        partial: bool,
    ) {
        let key = clean(key, MAX_KEY);
        if !self.image_keys.contains(&key) {
            if self.image_keys.len() >= MAX_IMAGES {
                self.dropped += 1;
                return;
            }
            self.image_keys.push(key.clone());
        }
        self.images.retain(|i| i.key != key);
        self.images.push(ImageOut {
            key,
            title: clean(title, 128),
            width,
            height,
            rgba,
            partial,
        });
    }

    /// True one time for each instance: something was dropped.
    pub fn tell_dropped(&mut self) -> bool {
        self.dropped > 0 && !std::mem::replace(&mut self.told, true)
    }

    /// True when the plugin can write one more log line in this call.
    pub fn log_ok(&mut self) -> bool {
        self.log_lines += 1;
        self.dropped += u64::from(self.log_lines > MAX_LOG_LINES);
        self.log_lines <= MAX_LOG_LINES
    }

    /// After a reset: forgets the status and what the receiver has not taken. The plugin
    /// defines its tables in `open`, which does not run again: a table keeps its definition,
    /// loses its rows and is reported empty. When there is no room for a new table, it takes the
    /// place of the oldest one that was not used since the reset.
    pub fn forget(&mut self) {
        let mut tables = std::mem::take(&mut self.tables);
        for t in &mut tables {
            t.rows.clear();
        }
        // at most the tables of one reset wait here
        let mut replaced = std::mem::take(&mut self.replaced);
        replaced.truncate(MAX_TABLES);
        *self = Pending {
            changed: tables.iter().map(|t| t.key.clone()).collect(),
            idle: tables.iter().map(|t| t.key.clone()).collect(),
            replaced,
            tables,
            undefined: std::mem::take(&mut self.undefined),
            dropped: self.dropped,
            told: self.told,
            ..Pending::default()
        };
    }

    /// Moves what the plugin reported into the output of the receiver. Returns the count of decodes.
    pub fn drain_into(&mut self, out: &mut RxOutput) -> u64 {
        let n = self.decodes.len() as u64;
        out.decodes.append(&mut self.decodes);
        out.text.append(&mut self.text);
        self.text_bytes = 0;
        self.log_lines = 0;
        self.open_decode = None;
        out.images.append(&mut self.images);
        if !self.audio.is_empty() {
            let samples = std::mem::take(&mut self.audio);
            match &mut out.audio {
                Some(a) if a.rate == self.audio_rate && a.channels == 1 => {
                    a.samples.extend(samples)
                }
                _ => {
                    out.audio = Some(AudioBlock {
                        rate: self.audio_rate,
                        channels: 1,
                        samples,
                    })
                }
            }
        }
        out.tables.append(&mut self.replaced);
        // each changed table one time, in the order in which the plugin changed them
        let changed = std::mem::take(&mut self.changed);
        for (i, key) in changed.iter().enumerate() {
            if !changed[..i].contains(key)
                && let Some(t) = self.tables.iter().find(|t| t.key == *key)
            {
                out.tables.push(t.clone());
            }
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tables(p: &mut Pending) -> Vec<(String, usize)> {
        let mut out = RxOutput::default();
        p.drain_into(&mut out);
        out.tables.iter().map(|t| (t.key.clone(), t.rows.len())).collect()
    }

    /// A plugin can give its tables other names after each reset, for example the name of the station.
    #[test]
    fn new_tables_after_a_reset_take_the_places_of_unused_ones() {
        let mut p = Pending::default();
        p.table_define("fixed", "Fixed", "A");
        for n in 0..30 {
            for i in 0..7 {
                p.table_define(&format!("t{n}_{i}"), "T", "A\tB");
                assert_eq!(p.table_row(&format!("t{n}_{i}"), "1\t2"), None, "reset {n}");
            }
            assert_eq!(p.table_row("fixed", "1"), None, "a table that is used stays (reset {n})");
            assert_eq!(p.dropped, 0);
            p.forget();
            // used first after the reset: it is the oldest, but it is not replaced
            p.table_row("fixed", "1");
        }
        // the ones that were replaced are reported empty, so that the app has no old rows
        tables(&mut p);
        p.forget();
        p.table_define("new", "New", "A");
        p.table_define("t29_0", "T", "A");
        let t = tables(&mut p);
        assert_eq!(t.len(), 9, "{t:?}");
        assert!(t.iter().all(|t| t.1 == 0) && t[0].0 == "fixed", "{t:?}");
        // without a reset the limit stays
        let mut p = Pending::default();
        (0..9).for_each(|i| p.table_define(&i.to_string(), "T", "A"));
        assert_eq!((p.dropped, p.tables.len()), (1, MAX_TABLES));
    }

    /// Each limit of one call is told one time (docs/PLUGINS.md, section 9).
    #[test]
    fn what_is_above_a_limit_is_told() {
        let told = |f: &dyn Fn(&mut Pending)| {
            let mut p = Pending::default();
            f(&mut p);
            (p.tell_dropped(), p.tell_dropped())
        };
        let mode = ModeId("m");
        let fields = |p: &mut Pending, n: usize| {
            p.decode_begin(mode, "s");
            (0..n).for_each(|_| p.decode_field("k", "v"));
            p.decode_end();
        };
        assert_eq!(told(&|p| fields(p, MAX_FIELDS)), (false, false));
        assert_eq!(told(&|p| fields(p, MAX_FIELDS + 1)), (true, false));
        assert_eq!(told(&|p| p.audio(vec![0.0; 16_000].into_iter(), 8000)), (false, false));
        assert_eq!(told(&|p| p.audio(vec![0.0; 16_001].into_iter(), 8000)), (true, false));
        assert_eq!(told(&|p| (0..MAX_LOG_LINES).for_each(|_| assert!(p.log_ok()))), (false, false));
        assert_eq!(told(&|p| (0..=MAX_LOG_LINES).for_each(|_| { p.log_ok(); })), (true, false));
    }

    #[test]
    fn a_plugin_cannot_say_that_it_stopped() {
        assert_eq!(status_text("locked\n"), "locked ");
        for s in ["plugin stopped: x", " plugin stopped: x"] {
            assert_eq!(status_text(s), format!("the plugin says: {s}"));
        }
    }
}
