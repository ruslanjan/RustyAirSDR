// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Bounded receiver text, in order of channel creation.

use rusty_air_sdr_core::TextOut;

/// Most text kept per channel (bytes); the oldest text goes first.
pub const TEXT_CAP: usize = 200 * 1024;
/// Most text channels kept; the oldest channel goes first.
pub const MAX_CHANNELS: usize = 32;

#[derive(Default)]
struct Window {
    data: String,
    start: usize,
}

impl Window {
    fn text(&self) -> &str {
        &self.data[self.start..]
    }

    fn append(&mut self, piece: &str) {
        if self.text().len() + piece.len() <= TEXT_CAP {
            self.data.push_str(piece);
            return;
        }
        // A piece that replaces the whole window need never be copied in full.
        if piece.len() >= TEXT_CAP {
            let start = cut(piece, piece.len() - TEXT_CAP);
            self.clear();
            self.data.push_str(&piece[start..]);
            return;
        }
        self.data.push_str(piece);
        self.start = cut(&self.data, self.data.len() - TEXT_CAP);
        // Keep a contiguous slice for rendering. Reclaim the prefix only
        // after 64 KiB has expired, instead of shifting 200 KiB per message.
        if self.start >= 64 * 1024 {
            self.data.drain(..self.start);
            self.start = 0;
        }
    }

    fn clear(&mut self) {
        self.data.clear();
        self.start = 0;
    }
}

fn cut(text: &str, offset: usize) -> usize {
    let start = text.ceil_char_boundary(offset);
    // The last partial code point cannot be an ASCII newline.
    let tail = &text[start..];
    tail[..tail.floor_char_boundary(4096)]
        .find('\n')
        .map_or(start, |i| start + i + 1)
}

#[derive(Default)]
pub struct TextLog {
    channels: Vec<(String, Window)>,
}

impl TextLog {
    pub fn push(&mut self, items: &[TextOut]) {
        for t in items {
            let i = match self.channels.iter().position(|c| c.0 == t.channel) {
                Some(i) => i,
                None => {
                    if self.channels.len() >= MAX_CHANNELS {
                        self.channels.remove(0);
                    }
                    self.channels.push((t.channel.clone(), Window::default()));
                    self.channels.len() - 1
                }
            };
            self.channels[i].1.append(&t.text);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.channels.iter().all(|(_, w)| w.text().is_empty())
    }

    pub fn clear(&mut self) {
        self.channels.clear();
    }

    pub fn clear_text(&mut self) {
        for (_, w) in &mut self.channels {
            w.clear();
        }
    }

    pub fn names(&self) -> impl ExactSizeIterator<Item = &str> {
        self.channels.iter().map(|(name, _)| name.as_str())
    }

    pub fn text(&self, channel: &str) -> Option<&str> {
        self.channels
            .iter()
            .find(|c| c.0 == channel)
            .map(|c| c.1.text())
    }
}

#[cfg(test)]
mod tests;
