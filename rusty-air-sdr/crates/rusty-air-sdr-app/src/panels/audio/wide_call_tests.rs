// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn burst(id: u32, hz: u32) -> Decode {
    Decode::new(ModeId("tetra"), "call")
        .field("call_id", id)
        .field("talkgroup", id)
        .field("timeslot", 3)
        .field("wide_freq_hz", hz)
}

fn start(id: u32, hz: u32, key: &str) -> Decode {
    burst(id, hz)
        .field("voice", "on")
        .field("audio", "start")
        .field("wide_stream", key)
}

#[test]
fn anonymous_tetra_voice_has_a_replay_without_caller_ids() {
    let mut r = Rig::new("wide-anonymous");
    let key = "wide:tetra:4:3:80";
    let wide = || {
        Decode::new(ModeId("tetra"), "call")
            .field("timeslot", 3)
            .field("wide_freq_hz", 390877000)
    };
    r.frame(
        false,
        &[wide().field("voice", "on").field("wide_stream", key)],
    );
    r.rec.feed(key, &sound(0.4));
    r.frame(
        false,
        &[wide().field("voice_frames", 12).field("duration_s", "0.4")],
    );
    r.wait_end(false);
    let desk = r.calls.desk.as_ref().unwrap().lock();
    assert_eq!(desk.calls.len(), 1);
    let id = desk.calls.iter().next().unwrap().id;
    assert_eq!(desk.tapes[&id].clip.as_ref().unwrap().words().len(), 3200);
}

#[test]
fn tetra_same_slot_different_carriers_preserve_separate_replays() {
    let mut r = Rig::new("wide-replay");
    let a = "wide:tetra:4:3:51";
    let b = "wide:tetra:8:3:52";
    r.frame(false, &[start(11, 393127000, a), start(12, 390877000, b)]);
    r.rec.feed("3", &sound(0.9));
    r.rec.feed(a, &sound(0.4));
    r.rec.feed(b, &sound(0.7));
    r.frame(
        false,
        &[
            burst(11, 393127000).field("duration_s", "0.4"),
            burst(12, 390877000).field("duration_s", "0.7"),
        ],
    );
    r.wait_end(false);
    let desk = r.calls.desk.clone().unwrap();
    let d = desk.lock();
    for (tg, n) in [(11, 3200), (12, 5600)] {
        let id = r.id_of(tg);
        let clip = d
            .tapes
            .get(&id)
            .and_then(|t| t.clip.as_ref())
            .expect("whole-span voice is replayable");
        assert_eq!(clip.words().len(), n);
        assert!(matches!(
            d.row(r.calls.find(id).unwrap()),
            RowAudio::Save(_)
        ));
    }
    assert!(wavs(&r.dir).is_empty());
}

#[test]
fn tetra_short_wide_call_before_ui_frame_keeps_pcm_and_saves_its_frequency() {
    let mut r = Rig::new("wide-short");
    let key = "wide:tetra:4:3:53";
    r.rec.feed(key, &sound(0.4));
    r.frame(
        true,
        &[
            start(14, 393127000, key),
            burst(14, 393127000).field("duration_s", "0.4"),
        ],
    );
    r.rec.feed(key, &sound(0.2));
    r.wait_end(true);
    let files = wavs(&r.dir);
    assert_eq!(files.len(), 1);
    assert!((secs_of(&files[0]) - 0.6).abs() < 0.01);
    assert!(
        std::fs::read_to_string(files[0].with_extension("json"))
            .unwrap()
            .contains("\"frequency_hz\": 393127000")
    );
}

#[test]
fn unrelated_wide_audio_never_silences_main_or_leaks_into_invalid_rows() {
    let mut r = Rig::new("wide-main");
    let key = "wide:tetra:4:3:55";
    let main = || {
        Decode::new(ModeId("tetra"), "call")
            .field("call_id", 19)
            .field("talkgroup", 19)
            .field("timeslot", 3)
    };
    r.frame(
        false,
        &[
            main().field("voice", "on"),
            start(16, 393127000, key).field("encrypted", "yes"),
            start(17, 390877000, "3"),
            start(18, 393902000, "wide:tetra:4:2:55"),
        ],
    );
    r.rec.feed(key, &sound(0.5));
    r.rec.feed(MAIN, &sound(0.3));
    r.frame(false, &[main().field("duration_s", "0.3")]);
    r.wait_end(false);
    let desk = r.calls.desk.clone().unwrap();
    let d = desk.lock();
    assert_eq!(d.tapes.len(), 1);
    assert_eq!(
        d.tapes[&r.id_of(19)].clip.as_ref().unwrap().words().len(),
        2400
    );
}

/// Run alone with an installed codec, RUSTYAIRSDR_CODEC_HOST and a recording
/// containing a clear TETRA call on another carrier. No audio is written.
#[test]
#[ignore = "requires a whole-span IQ fixture and TETRA speech codec"]
fn replay_real_tetra_whole_span() {
    use rusty_air_sdr_core::SourceKind;
    use rusty_air_sdr_engine::{Command, Engine, EngineConfig};
    use rusty_air_sdr_wide::{Wide, WideConfig, auto::AutoConfig};
    use std::time::Instant;
    let val = |k| std::env::var(k).expect("provide recording metadata");
    let center = val("CALLREC_CENTER").parse().unwrap();
    let offset = val("CALLREC_OFFSET").parse().unwrap();
    let _codecs =
        rusty_air_sdr_codecs::install_system(std::env::var_os("CALLREC_CODECS").map(PathBuf::from));
    // Remove wall-clock pacing and limit the handoff to a single 10 ms
    // block to exercise overload without loading unrelated applications.
    let stress = std::env::var("CALLREC_STRESS").as_deref() == Ok("1");
    let rate: f64 = val("CALLREC_RATE").parse().unwrap();
    let engine = Engine::spawn(
        EngineConfig {
            source: SourceKind::File {
                path: val("CALLREC_FILE"),
                rate: Some(rate),
                center: Some(center),
                looped: false,
            },
            mode: ModeId("tetra"),
            offset,
            audio: false,
            unpaced: stress,
            ..EngineConfig::default()
        },
        false,
    );
    let mut rig = Rig::new("real-span");
    let wide = Wide::spawn(if stress {
        WideConfig { queue_blocks: 2, queue_samples: (rate * 0.01).clamp(256., 131072.) as usize }
    } else {
        WideConfig::default()
    });
    assert!(wide.set_output(Some(Box::new(engine.decode_injector()))));
    assert!(wide.set_auto(Some(AutoConfig {
        force: "tetra".into(),
        ..Default::default()
    })));
    assert!(engine.add_tap(Box::new(wide.tap())).is_some());
    assert!(engine.add_tap(rig.rec.tap()).is_some());
    assert!(engine.send(Command::Start));
    let deadline = Instant::now() + Duration::from_secs(150);
    let mut idle = None;
    let mut starts = 0;
    let mut annotated = 0;
    let mut ids = std::collections::HashMap::new();
    let mut queries = Vec::new();
    rig.calls.show_mode(ModeId("tetra"));
    rig.calls.search = "tetra".into();
    loop {
        assert!(Instant::now() < deadline, "timeout");
        let decodes = engine.take_decodes(10000);
        for d in &decodes {
            // Show only timing and routing metadata. Never print subscriber IDs.
            let get = |key: &str| d.fields.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
            if get("wide_freq_hz").is_some() && ["call_id", "audio", "voice", "voice_frames"]
                .iter().any(|k| get(k).is_some())
            {
                let group = get("call_id").map(|id| {
                    let next = ids.len();
                    *ids.entry(id.to_owned()).or_insert(next)
                });
                let routing: Vec<_> = d.fields.iter().filter(|(k, _)| matches!(k.as_str(),
                    "timeslot" | "voice" | "audio" | "duration_s" | "voice_frames" | "encrypted"
                    | "wide_freq_hz" | "wide_stream" | "errors_pct" | "event")).collect();
                println!("{:.2}s call {group:?} {routing:?}", engine.stream_seconds());
            }
            if d.fields.iter().any(|(k, _)| k == "wide_stream") {
                annotated += 1;
            }
            if d.fields.iter().any(|(k, v)| k == "voice" && v == "on") {
                starts += 1;
            }
        }
        rig.calls.take(
            &decodes,
            !engine.is_idle(),
            Some(ModeId("tetra")),
            center + offset,
        );
        rig.calls.tick(SystemTime::now());
        rig.calls.publish(SystemTime::now());
        rig.rec.tick(false, &mut rig.dir, false, center + offset);
        if !rig.calls.is_empty() {
            let t = Instant::now();
            let expected = rig.calls.visible_ids(true);
            let fresh = t.elapsed().as_nanos();
            let t = Instant::now();
            let shown = rig.calls.displayed_ids(true);
            queries.push((fresh, t.elapsed().as_nanos()));
            assert_eq!(&*shown, expected.as_slice());
        }
        if engine.is_idle()
            && engine.stream_seconds() > 0.0
            && idle.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(3)
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    rig.rec.flush();
    let status = wide.status();
    let desk = rig.calls.desk.as_ref().unwrap().lock();
    for c in rig.calls.calls().filter(|c| c.wide_freq_hz.is_some()) {
        let tape = desk.tapes.get(&c.id);
        let clip = tape.and_then(|t| t.clip.as_ref());
        let peak = clip.and_then(|v| v.pcm.iter().map(|x| x.unsigned_abs()).max());
        println!("row {} events {} active {} reception {:?} slot {} carrier {:?} stream {} duration {:?} buffered {:?} peak {:?}",
            c.id, c.events, c.active, c.reception(clip.is_some()), c.slot,
            c.wide_freq_hz, c.wide_stream.is_some(), c.duration_s, tape.map(|t| t.secs), peak);
    }
    let count = rig.calls.calls().filter(|c| c.wide_freq_hz.is_some()).count();
    let audible = rig.calls.calls()
        .filter(|c| {
            c.wide_freq_hz.is_some()
                && !c.active
                && !c.encrypted
                && desk
                    .tapes
                    .get(&c.id)
                    .and_then(|t| t.clip.as_ref())
                    .is_some_and(|v| v.words().iter().any(|x| x.unsigned_abs() > 100))
        })
        .count();
    println!(
        "seconds {:.2}, wide dropped blocks {}, starts {starts}, streams {annotated}, wide rows {count}, audible clips {audible}",
        engine.stream_seconds(),
        status.dropped_blocks
    );
    println!("stress {stress}, blocks {}, deferred reads {}, dropped samples {}",
        status.blocks, status.replay_waits, status.dropped_samples);
    assert_eq!((status.dropped_blocks, status.dropped_samples), (0, 0));
    assert!(audible > 0);
    assert!(!queries.is_empty());
    let p95 = (queries.len() - 1) * 95 / 100;
    queries.sort_unstable_by_key(|t| t.0);
    let fresh = queries[p95].0;
    queries.sort_unstable_by_key(|t| t.1);
    println!("{} filtered timeline queries, p95 ns fresh {fresh}, cached {}", queries.len(), queries[p95].1);
}
