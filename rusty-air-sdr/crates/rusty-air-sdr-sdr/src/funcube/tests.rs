// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::proto::REPORT_LEN;
use super::*;
use std::sync::{Arc, Mutex};

/// A dongle that answers like the firmware and logs every report it gets.
struct FakeDongle {
    log: Arc<Mutex<Vec<[u8; REPORT_LEN]>>>,
    query: &'static str,
    freq: u32,
    regs: [u8; 256],
    refuse: Vec<u8>,
}

impl HidLink for FakeDongle {
    fn exchange(&mut self, r: &[u8; REPORT_LEN]) -> std::result::Result<[u8; REPORT_LEN], String> {
        self.log.lock().unwrap().push(*r);
        let mut a = [0u8; REPORT_LEN];
        a[0] = r[0];
        if self.refuse.contains(&r[0]) {
            return Ok(a);
        }
        a[1] = 1;
        match r[0] {
            cmd::QUERY => a[2..2 + self.query.len()].copy_from_slice(self.query.as_bytes()),
            cmd::SET_FREQ_HZ => {
                self.freq = u32::from_le_bytes([r[1], r[2], r[3], r[4]]);
                a[2..6].copy_from_slice(&self.freq.to_le_bytes());
            }
            cmd::GET_FREQ_HZ => a[2..6].copy_from_slice(&self.freq.to_le_bytes()),
            c @ 110..=126 => self.regs[usize::from(c)] = r[1],
            c @ 150..=166 => a[2] = self.regs[usize::from(c - 40)],
            _ => a[1] = 0,
        }
        Ok(a)
    }
}

struct FakeAudio;

impl Source for FakeAudio {
    fn sample_rate(&self) -> f64 {
        192_000.0
    }
    fn center_frequency(&self) -> Hz {
        0.0
    }
    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        Ok(f)
    }
    fn set_gain(&mut self, _: Option<f32>) -> Result<()> {
        Ok(())
    }
    fn read(&mut self, out: &mut [Complex32]) -> Result<usize> {
        out.fill(Complex32::new(0.5, -0.25));
        Ok(out.len())
    }
    fn is_realtime(&self) -> bool {
        true
    }
    fn describe(&self) -> String {
        "fake".into()
    }
}

type Log = Arc<Mutex<Vec<[u8; REPORT_LEN]>>>;

fn dongle(query: &'static str, refuse: Vec<u8>) -> (FakeDongle, Log) {
    let log = Log::default();
    let mut regs = [0u8; 256];
    regs[usize::from(cmd::SET_LNA_GAIN)] = 1;
    regs[usize::from(cmd::SET_MIXER_GAIN)] = 1;
    regs[usize::from(cmd::SET_IF_GAIN)] = 12;
    (
        FakeDongle {
            log: Arc::clone(&log),
            query,
            freq: 100_000_000,
            regs,
            refuse,
        },
        log,
    )
}

fn open(model: Model, refuse: Vec<u8>) -> (FunCubeSource, Log) {
    let (d, log) = dongle("FCDAPP 20.03 Brd 1.0 No blk", refuse);
    let s = FunCubeSource::with_parts(Box::new(d), Box::new(FakeAudio), model, Path::Usb).unwrap();
    (s, log)
}

fn cmds(log: &Log) -> Vec<u8> {
    log.lock().unwrap().iter().map(|r| r[0]).collect()
}

#[test]
fn only_safe_commands_can_be_sent() {
    // boot loader reset, flash erase / write, I2C, reset to boot loader
    for c in [8u8, 24, 25, 26, 27, 28, 200, 201, 255] {
        assert!(proto::report(c, &[]).is_none(), "{c}");
    }
    let r = proto::report(cmd::SET_FREQ_HZ, &145_800_000u32.to_le_bytes()).unwrap();
    assert_eq!(&r[..5], &[101, 0x40, 0xBB, 0xB0, 0x08]);
    assert!(r[5..].iter().all(|&b| b == 0));
    assert!(proto::report(cmd::QUERY, &[0; 64]).is_none());
}

#[test]
fn opens_reads_state_and_changes_nothing() {
    let (s, log) = open(Model::ProPlus, vec![]);
    // query, gains, frequency: nothing is set when it opens
    assert_eq!(
        cmds(&log),
        vec![
            cmd::QUERY,
            cmd::GET_LNA_GAIN,
            cmd::GET_MIXER_GAIN,
            cmd::GET_IF_GAIN,
            cmd::GET_FREQ_HZ
        ]
    );
    assert_eq!(s.center_frequency(), 100e6);
    assert_eq!(s.gains().lna, 1.0);
    assert_eq!(s.gains().if1, 12.0);
    assert!(s.describe().contains("FCDAPP 20.03"));
    assert_eq!(s.sample_rates(), vec![192_000.0]);
    assert!(!s.controls().amp);
}

#[test]
fn boot_loader_and_silence_are_errors() {
    let (d, _) = dongle("FCDBL", vec![]);
    let e = FunCubeSource::with_parts(
        Box::new(d),
        Box::new(FakeAudio),
        Model::ProPlus,
        Path::System,
    );
    assert!(matches!(e, Err(Error::Device(m)) if m.contains("boot loader")));
    let (d, _) = dongle("garbage", vec![]);
    assert!(
        FunCubeSource::with_parts(Box::new(d), Box::new(FakeAudio), Model::ProPlus, Path::Usb)
            .is_err()
    );
    struct Dead;
    impl HidLink for Dead {
        fn exchange(
            &mut self,
            _: &[u8; REPORT_LEN],
        ) -> std::result::Result<[u8; REPORT_LEN], String> {
            Err("the dongle did not answer for 1 s".into())
        }
    }
    assert!(
        FunCubeSource::with_parts(Box::new(Dead), Box::new(FakeAudio), Model::Pro, Path::Usb)
            .is_err()
    );
}

#[test]
fn tunes_with_ppm_and_reports_a_refusal() {
    let (mut s, log) = open(Model::ProPlus, vec![]);
    assert_eq!(s.set_center_frequency(145.8e6).unwrap(), 145.8e6);
    let last = *log.lock().unwrap().last().unwrap();
    assert_eq!(
        u32::from_le_bytes([last[1], last[2], last[3], last[4]]),
        145_800_000
    );
    s.set_ppm(10.0).unwrap();
    let last = *log.lock().unwrap().last().unwrap();
    assert_eq!(
        u32::from_le_bytes([last[1], last[2], last[3], last[4]]),
        145_801_458
    );
    assert!((s.center_frequency() - 145.8e6).abs() < 1.0);
    assert!(s.set_center_frequency(f64::NAN).is_err());

    let (mut s, _) = open(Model::ProPlus, vec![cmd::SET_FREQ_HZ]);
    let e = s.set_center_frequency(300e6).unwrap_err().to_string();
    assert!(e.contains("410-2050 MHz"), "{e}");
    assert_eq!(s.notes().len(), 1);
    assert_eq!(s.center_frequency(), 100e6);
}

#[test]
fn overall_gain_never_switches_the_pro_plus_lna() {
    let (mut s, log) = open(Model::ProPlus, vec![]);
    log.lock().unwrap().clear();
    s.set_gain(Some(80.0)).unwrap();
    s.set_gain(Some(-5.0)).unwrap();
    s.set_gain(None).unwrap();
    let l = log.lock().unwrap().clone();
    assert!(l.iter().all(|r| r[0] == cmd::SET_IF_GAIN), "{l:?}");
    assert_eq!(l.iter().map(|r| r[1]).collect::<Vec<_>>(), vec![59, 0, 30]);
    drop(l);
    // only its own stage switches it
    s.set_gain_stage("fcdpp.lna", 0.0).unwrap();
    assert_eq!(
        *log.lock().unwrap().last().unwrap().first().unwrap(),
        cmd::SET_LNA_GAIN
    );
    assert_eq!(s.gains().lna, 0.0);
    s.set_gain_stage("fcdpp.mixer", 0.4).unwrap();
    assert_eq!(s.gains().mixer, 0.0);
    assert!(s.set_gain_stage("fcd.lna", 5.0).is_err());
    let keys: Vec<String> = s.gain_stages().into_iter().map(|g| g.key).collect();
    assert_eq!(keys, vec!["fcdpp.lna", "fcdpp.mixer", "fcdpp.if"]);
}

#[test]
fn pro_gain_tables() {
    assert_eq!(proto::pro_lna_code(-5.0), 0);
    assert_eq!(proto::pro_lna_code(0.4), 4);
    assert_eq!(proto::pro_lna_code(22.0), 12);
    assert_eq!(proto::pro_lna_code(99.0), 14);
    assert_eq!(proto::pro_lna_code(f32::NAN), 12);
    assert_eq!(proto::pro_lna_db(2), None);
    let (mut s, log) = open(Model::Pro, vec![]);
    s.set_gain(Some(26.0)).unwrap();
    assert_eq!(
        &log.lock().unwrap().last().unwrap()[..2],
        &[cmd::SET_LNA_GAIN, 13]
    );
    assert_eq!(s.gains().lna, 25.0);
    let c = s.gain_control().unwrap();
    assert_eq!(c.tenths.len(), proto::PRO_LNA.len());
    assert_eq!((c.snap(22.5), c.snap(27.5)), (20.0, 25.0));
    s.set_gain_stage("fcd.if2", 7.0).unwrap();
    assert_eq!(
        &log.lock().unwrap().last().unwrap()[..2],
        &[cmd::SET_IF_GAIN2, 2]
    );
    s.set_gain_stage("fcd.mixer", 12.0).unwrap();
    assert_eq!(
        &log.lock().unwrap().last().unwrap()[..2],
        &[cmd::SET_MIXER_GAIN, 1]
    );
    s.set_gain_stage("fcd.if1", -3.0).unwrap();
    assert_eq!(
        &log.lock().unwrap().last().unwrap()[..2],
        &[cmd::SET_IF_GAIN, 0]
    );
}

#[test]
fn antenna_power_on_a_board_without_it() {
    let (mut s, log) = open(Model::Pro, vec![cmd::SET_BIAS_TEE]);
    assert!(s.set_bias_tee(false).is_ok());
    assert!(s.set_bias_tee(true).is_err());
    let (mut s, _) = open(Model::ProPlus, vec![]);
    s.set_bias_tee(true).unwrap();
    assert!(cmds(&log).contains(&cmd::SET_BIAS_TEE));
}

#[test]
fn samples_come_from_the_sound_card() {
    let (mut s, _) = open(Model::ProPlus, vec![]);
    let mut b = [Complex32::default(); 8];
    assert_eq!(s.read(&mut b).unwrap(), 8);
    assert_eq!(b[3], Complex32::new(0.5, -0.25));
    assert_eq!(s.sample_rate(), 192_000.0);
}

#[test]
fn finds_the_dongles_sound_card() {
    let cards = |v: &[(&str, &str)]| -> Vec<(String, String)> {
        v.iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect()
    };
    // Linux (ALSA through cpal): the direct device of the card
    let alsa = cards(&[
        ("Default Audio Device", "default"),
        ("FUNcube Dongle V2.0, USB Audio", "sysdefault:CARD=V20"),
        ("FUNcube Dongle V2.0, USB Audio", "plughw:CARD=V20,DEV=0"),
        ("FUNcube Dongle V2.0, USB Audio", "hw:CARD=V20,DEV=0"),
        ("HDA Intel PCH, ALC892 Analog", "hw:CARD=PCH,DEV=0"),
    ]);
    assert_eq!(
        pick_card(&alsa, Model::ProPlus, None).as_deref(),
        Some("hw:CARD=V20,DEV=0")
    );
    // a card id without the long name
    let bare = cards(&[("USB Audio", "hw:CARD=V10,DEV=0")]);
    assert_eq!(
        pick_card(&bare, Model::Pro, None).as_deref(),
        Some("hw:CARD=V10,DEV=0")
    );
    assert_eq!(pick_card(&bare, Model::ProPlus, None), None);
    // Windows: no system id, the name is the id
    let win = cards(&[(
        "Microphone (2- FUNcube Dongle V2.0)",
        "Microphone (2- FUNcube Dongle V2.0)",
    )]);
    assert_eq!(
        pick_card(&win, Model::ProPlus, None).as_deref(),
        Some("Microphone (2- FUNcube Dongle V2.0)")
    );
    // the user's audio= wins
    assert_eq!(
        pick_card(&alsa, Model::ProPlus, Some("pch")).as_deref(),
        Some("hw:CARD=PCH,DEV=0")
    );
    assert_eq!(pick_card(&alsa, Model::ProPlus, Some("nothing")), None);
}

#[test]
fn a_missing_dongle_is_a_device_error() {
    for a in ["index=7", "index=7,use=vendor"] {
        assert!(
            matches!(crate::open("funcube", a, 192e3), Err(Error::Device(_))),
            "{a}"
        );
    }
    assert!(crate::open("funcube", "use=c", 192e3).is_err());
    let c = crate::choice::driver_choices("funcube");
    assert_eq!(c.len(), 2);
    assert_eq!(c[1].available, hid::SYSTEM_HID);
}
