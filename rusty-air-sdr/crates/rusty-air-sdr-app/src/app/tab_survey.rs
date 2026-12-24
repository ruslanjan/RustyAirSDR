// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What every mode really gives. Plays the built-in test signal of each mode to its receiver and writes one line per
//! mode (tab-separated) to `TAB_SURVEY` (a file). The first two columns, sorted, are the lines of
//! `rusty-air-sdr-modes/data/mode_outputs.tsv`, from which the right panel takes the tabs of a mode ("calls" is kept
//! from there: which modes have voice calls is not measured). Slow, so ignored:
//!
//! `TAB_SURVEY=/tmp/tabs.tsv cargo test --profile ci -p rusty-air-sdr-app --lib tab_survey -- --ignored --nocapture`
//!
//! `TAB_SURVEY_ONLY` (comma list of mode ids), `TAB_SURVEY_SECS` (seconds of signal, 150: with 20 the slow modes gave nothing yet) and `TAB_SURVEY_WALL` (seconds
//! of work per mode, 25) narrow it.

use crate::widgets::calls::CallsPanel;
use rusty_air_sdr_core::quality::QUALITY_KEY;
use rusty_air_sdr_core::{Complex32, RxOutput};
use rusty_air_sdr_modes::outputs;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

fn number(key: &str, default: f64) -> f64 {
    std::env::var(key).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

#[test]
#[ignore = "slow: every mode decodes its test signal"]
fn tab_survey() {
    let path = std::env::var("TAB_SURVEY").expect("TAB_SURVEY: the file to write");
    let only: Option<BTreeSet<String>> = std::env::var("TAB_SURVEY_ONLY").ok().map(|v| v.split(',').map(str::to_owned).collect());
    let (secs, wall) = (number("TAB_SURVEY_SECS", 150.0), Duration::from_secs_f64(number("TAB_SURVEY_WALL", 25.0)));
    let modes: Vec<_> = rusty_air_sdr_modes::registry::all().iter().filter(|d| only.as_ref().is_none_or(|o| o.contains(d.info.id.0))).collect();
    let out = Mutex::new(std::fs::File::create(path).unwrap());
    writeln!(out.lock().unwrap(), "# id\toutputs\tgroup\tname\taudio\tsignal_s\tdecodes\tpositions\tkinds\tcalls\ttext\timages\ttables\tparams").unwrap();
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(2, |n| n.get()) {
            s.spawn(|| {
                while let Some(d) = modes.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let line = std::panic::catch_unwind(|| survey(d, secs, wall)).unwrap_or_else(|_| format!("{}\tPANIC", d.info.id));
                    writeln!(out.lock().unwrap(), "{line}").unwrap();
                }
            });
        }
    });
}

fn survey(d: &'static rusty_air_sdr_modes::ModeDef, secs: f64, wall: Duration) -> String {
    let i = &d.info;
    let mut rx = (d.receiver)();
    rx.set_tuning(i.default_frequency, 0.0);
    let params = rx.params().len();
    let mut calls = CallsPanel::default();
    calls.scope(true, Some(i.id), i.default_frequency);
    let (mut decodes, mut positions, mut heard) = (0usize, 0usize, false);
    let (mut text, mut images, mut tables, mut kinds) = (BTreeMap::new(), BTreeSet::new(), BTreeMap::new(), BTreeSet::new());
    let mut played = 0.0;
    if let Some(make) = d.generator {
        let mut generator = make();
        let mut buf = vec![Complex32::new(0.0, 0.0); ((i.sample_rate / 20.0) as usize).clamp(256, 1 << 20)];
        let start = Instant::now();
        let mut take = |out: RxOutput| {
            decodes += out.decodes.len();
            positions += out.decodes.iter().filter(|d| d.position.is_some()).count();
            for d in &out.decodes {
                if let Some((_, v)) = d.fields.iter().find(|f| f.0 == "kind" || f.0 == "type") {
                    kinds.insert(v.chars().take(24).collect::<String>());
                }
            }
            heard |= out.audio.is_some_and(|a| a.samples.iter().any(|s| s.abs() > 1e-4));
            calls.push(&out.decodes);
            for t in out.text {
                *text.entry(t.channel).or_insert(0usize) += t.text.len();
            }
            images.extend(out.images.into_iter().map(|m| m.title));
            for t in out.tables.into_iter().filter(|t| t.key != QUALITY_KEY) {
                tables.insert(t.title, t.rows.len());
            }
        };
        while played < secs && start.elapsed() < wall {
            generator.generate(&mut buf);
            let mut out = RxOutput::default();
            rx.process(&buf, &mut out);
            take(out);
            played += buf.len() as f64 / i.sample_rate;
        }
        take(rx.flush());
    }
    calls.tick(SystemTime::now());
    let words: Vec<_> = [
        ("decodes", decodes > 0),
        ("calls", outputs::of(i.id).calls),
        ("text", !text.is_empty()),
        ("images", !images.is_empty()),
        ("tables", !tables.is_empty()),
    ]
    .into_iter()
    .filter_map(|(w, there)| there.then_some(w))
    .collect();
    let words = if words.is_empty() { "-".to_owned() } else { words.join(" ") };
    let kv = |m: &BTreeMap<String, usize>| m.iter().map(|(k, n)| format!("{k}={n}")).collect::<Vec<_>>().join("; ");
    let set = |m: &BTreeSet<String>| m.iter().take(8).cloned().collect::<Vec<_>>().join("; ");
    format!(
        "{}\t{words}\t{}\t{}\t{}{}\t{played:.1}\t{decodes}\t{positions}\t{}\t{}\t{}\t{}\t{}\t{params}",
        i.id,
        i.group,
        i.name,
        if i.audio { "audio" } else { "" },
        if heard { "+heard" } else { "" },
        set(&kinds),
        calls.len(),
        kv(&text),
        set(&images),
        kv(&tables),
    )
    .replace(['\n', '\r'], " ")
}
