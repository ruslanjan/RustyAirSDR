// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;

// Reference implementation from the widget before extraction.
fn original(s: &mut String, piece: &str) {
    s.push_str(piece);
    if s.len() <= TEXT_CAP {
        return;
    }
    let mut cut = s.len() - TEXT_CAP;
    while !s.is_char_boundary(cut) {
        cut += 1;
    }
    if let Some(nl) = s[cut..].find('\n').filter(|n| *n < 4096) {
        cut += nl + 1;
    }
    s.drain(..cut);
}

#[test]
fn byte_window_matches_each_trim_and_compaction() {
    let mut expected = String::new();
    let mut w = Window::default();
    let pieces = [
        "a".repeat(TEXT_CAP),
        "\u{20AC}".repeat(2),
        "abcd\n".repeat(500),
        "\u{1f609}".repeat(2049),
        "abc".repeat(230),
        "x".repeat(4095) + "\n",
        "z".repeat(4096) + "\n",
    ];
    for piece in pieces
        .iter()
        .chain(pieces[1..].iter().cycle().take(400))
        .chain([
            &("a\n".repeat(TEXT_CAP / 2)),
            &("\u{20AC}".repeat(TEXT_CAP)),
        ])
    {
        original(&mut expected, piece);
        w.append(piece);
        assert_eq!(w.text(), expected);
        assert!(w.data.len() <= TEXT_CAP + 64 * 1024);
    }
    w.clear();
    assert_eq!(w.text(), "");
    assert_eq!(cut(&("a".repeat(4095) + "\n"), 0), 4096);
    assert_eq!(cut(&("a".repeat(4096) + "\n"), 0), 0);
    assert_eq!(cut(&("a".repeat(4095) + "\u{20ac}\n"), 0), 0);
}

#[test]
fn clearing_text_preserves_channel_order_until_a_mode_reset() {
    let mut log = TextLog::default();
    let item = |name: &str| TextOut {
        channel: name.into(),
        text: "text".into(),
    };
    log.push(&[item("B"), item("A"), item("B")]);
    assert_eq!(log.text("B"), Some("texttext"));
    log.clear_text();
    assert!(log.is_empty());
    assert_eq!(log.names().collect::<Vec<_>>(), ["B", "A"]);
    log.clear();
    assert_eq!(log.names().len(), 0);
}

#[test]
#[ignore = "manual timings"]
fn measure_full_text_window() {
    use std::hint::black_box;
    use std::time::Instant;
    let mut old = "x".repeat(TEXT_CAP);
    let mut new = Window::default();
    new.append(&old);
    let mut times = Vec::new();
    for _ in 0..25 {
        let t = Instant::now();
        for _ in 0..2000 {
            original(&mut old, black_box("abc"));
            black_box(old.as_str());
        }
        let before = t.elapsed().as_micros();
        let t = Instant::now();
        for _ in 0..2000 {
            new.append(black_box("abc"));
            black_box(new.text());
        }
        let after = t.elapsed().as_micros();
        assert_eq!(old, new.text());
        times.push((before, after));
    }
    times.sort();
    let before = times[12].0;
    times.sort_by_key(|v| v.1);
    println!(
        "2000 pieces, full window, median us before={before} after={}",
        times[12].1
    );
}
