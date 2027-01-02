// SPDX-License-Identifier: GPL-3.0-or-later

//! The bank feeds clear speech to recording taps, including its asynchronous
//! flush after EOF. Background audio never becomes main speaker audio.
use super::*;
use rusty_air_sdr_core::{AudioBlock, codec::StreamAudio};
use rusty_air_sdr_engine::{Engine, EngineConfig, TapMask};

struct VoiceRx(ModeId);
impl Receiver for VoiceRx {
    fn mode(&self) -> ModeId {
        self.0
    }

    fn process(&mut self, _: &[Complex32], out: &mut RxOutput) {
        for slot in ["1", "3"] {
            out.decodes.push(
                Decode::new(self.0, "call")
                    .field("voice", "on")
                    .field("timeslot", slot)
                    .field("wide_stream", "untrusted"),
            );
        }
        out.audio = Some(audio(0.9));
        for slot in ["1", "2", "3", "5"] {
            out.streams.push(StreamAudio {
                stream: slot.into(),
                block: audio(0.25),
            });
        }
    }

    fn flush(&mut self) -> RxOutput {
        let mut out = RxOutput::default();
        out.streams.push(StreamAudio {
            stream: "3".into(),
            block: audio(0.5),
        });
        out
    }

    fn reset(&mut self) {}
    fn status(&self) -> RxStatus {
        RxStatus::default()
    }
}

fn audio(level: f32) -> AudioBlock {
    AudioBlock {
        rate: 8000,
        channels: 1,
        samples: vec![level; 80],
    }
}

struct Events(crossbeam_channel::Sender<(String, f32)>);
impl Tap for Events {
    fn name(&self) -> &str {
        "recorder"
    }
    fn wants(&self) -> TapMask {
        TapMask::STREAMS | TapMask::AUDIO
    }
    fn event(&mut self, ev: &TapEvent<'_>, _: &mut TapCtx) {
        match ev {
            TapEvent::StreamAudio(a) => self
                .0
                .try_send((a.stream.clone(), a.block.samples[0]))
                .unwrap(),
            TapEvent::Audio(_) => self.0.try_send(("main".into(), 0.0)).unwrap(),
            _ => {}
        }
    }
}

#[test]
fn wide_tetra_streams_reach_recorder_without_playing_or_crossing_slots() {
    let e = Engine::spawn(EngineConfig::default(), false);
    let (tx, rx) = crossbeam_channel::bounded(32);
    e.add_tap(Box::new(Events(tx))).unwrap();
    let mut bank = Bank::new();
    bank.set_output(Some(Box::new(e.decode_injector())));
    for (id, mode) in [
        (1, ModeId("tetra")),
        (2, ModeId("tetra")),
        (3, ModeId("dmr")),
    ] {
        bank.add_receiver(
            ChannelId(id),
            ChannelSpec::new(mode, CENTER),
            &BOMB_INFO,
            Box::new(VoiceRx(mode)),
        )
        .unwrap();
    }
    let block = vec![Complex32::default(); 8192];
    let mut seen = std::collections::HashSet::new();
    for _ in 0..2 {
        bank.process(&block, CENTER, 1e6);
        bank.flush();
        let audio: Vec<_> = (0..6)
            .map(|_| rx.recv_timeout(Duration::from_secs(3)).unwrap())
            .collect();
        let until = std::time::Instant::now() + Duration::from_secs(3);
        let mut decodes = e.take_decodes(32);
        while decodes.len() < 6 && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
            decodes.extend(e.take_decodes(32));
        }
        assert_eq!(decodes.len(), 6);
        let keys: Vec<_> = decodes
            .iter()
            .filter_map(|d| field(d, "wide_stream"))
            .collect();
        assert_eq!(keys.len(), 4);
        for (i, key) in keys.iter().enumerate() {
            let prefix = format!(
                "wide:tetra:{}:{}:",
                i / 2 + 1,
                if i % 2 == 0 { 1 } else { 3 }
            );
            assert!(key.starts_with(&prefix));
            assert!(seen.insert(key.to_string()));
            assert_eq!(audio[i], (key.to_string(), 0.25));
        }
        assert_eq!(audio[4], (keys[1].to_owned(), 0.5));
        assert_eq!(audio[5], (keys[3].to_owned(), 0.5));
    }
    assert!(rx.is_empty());
}
