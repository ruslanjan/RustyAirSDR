// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;
use rusty_air_sdr_usb::fake::{FakeChip, FakeRtl};
use std::sync::mpsc;

/// Bytes from a channel; a closed channel is an unplugged dongle.
struct ChanStream(mpsc::Receiver<Vec<u8>>);

impl ByteStream for ChanStream {
    fn next_block(&mut self, sink: &mut dyn FnMut(&[u8])) -> std::result::Result<(), String> {
        match self.0.recv_timeout(Duration::from_millis(20)) {
            Ok(b) => {
                sink(&b);
                Ok(())
            }
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(()),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err("the RTL-SDR was unplugged".into()),
        }
    }
}

fn fake_source(chip: FakeChip, cfg: &RtlUsbConfig) -> (RtlUsbSource, mpsc::Sender<Vec<u8>>) {
    let mut f = FakeRtl::new(chip);
    if chip == FakeChip::R828D {
        f.vendor = "RTLSDRBlog";
        f.product = "Blog V4";
    }
    let dev = RtlSdr::open(AnyUsb(Box::new(f))).map_err(|e| e.0).unwrap();
    let (tx, rx) = mpsc::channel();
    let s = RtlUsbSource::start(dev, Box::new(ChanStream(rx)), "fake".into(), cfg).unwrap();
    (s, tx)
}

fn read_n(s: &mut RtlUsbSource, n: usize) -> Vec<Complex32> {
    let mut v = Vec::new();
    let mut buf = vec![Complex32::default(); 4096];
    let until = Instant::now() + Duration::from_secs(5);
    while v.len() < n && Instant::now() < until {
        let k = s.read(&mut buf).unwrap();
        v.extend_from_slice(&buf[..k]);
        if k == 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    v
}

#[test]
fn known_ids_and_names() {
    assert_eq!(KNOWN_DEVICES.len(), 42);
    assert_eq!(known_device(0x0bda, 0x2838), Some("Generic RTL2832U OEM"));
    assert_eq!(known_device(0x0bda, 0x2832), Some("Generic RTL2832U"));
    assert_eq!(known_device(0x1d50, 0x6089), None);
    assert_eq!(
        device_name(
            "Generic RTL2832U OEM",
            Some("RTLSDRBlog"),
            Some("Blog V4"),
            Some("00000001")
        ),
        "RTL-SDR Blog V4 (SN 00000001)"
    );
    assert_eq!(
        device_name("Generic RTL2832U OEM", None, Some("Blog V4"), None),
        "RTL-SDR Blog V4"
    );
    assert_eq!(
        device_name(
            "Generic RTL2832U OEM",
            Some("Realtek"),
            Some("RTL2838UHIDIR"),
            Some(" ")
        ),
        "Generic RTL2832U OEM"
    );
    assert_eq!(nearest_gain(&[0, 9, 14, 27, 496], 2.4), Some(27));
    assert_eq!(nearest_gain(&[0, 9, 14, 27, 496], 99.0), Some(496));
    assert_eq!(nearest_gain(&[], 10.0), None);
    let (ct, rc) = control_parts(rusty_air_sdr_usb::transfer::REQ_VENDOR_IN);
    assert_eq!(ct, nusb::transfer::ControlType::Vendor);
    assert_eq!(rc, nusb::transfer::Recipient::Device);
}

#[test]
fn listing_without_dongles_does_not_panic() {
    // no RTL-SDR in CI: empty, or whatever is plugged in on a developer's machine
    let v = list_rtl_devices();
    for (i, (n, name)) in v.iter().enumerate() {
        assert_eq!(*n, i as u32);
        assert!(!name.is_empty());
    }
    if v.is_empty() {
        assert!(matches!(RtlUsbSource::open(0), Err(Error::Device(_))));
    }
    assert!(RtlUsbSource::open(1000).is_err());
}

#[test]
fn fake_dongle_streams_tunes_and_sets_gain() {
    for chip in [FakeChip::R820T, FakeChip::R828D, FakeChip::E4000] {
        let cfg = RtlUsbConfig {
            center: 433.92e6,
            gain: Some(30.0),
            ..RtlUsbConfig::default()
        };
        let (mut s, tx) = fake_source(chip, &cfg);
        assert_eq!(s.sample_rate(), 2_400_000.0);
        assert!((s.center_frequency() - 433.92e6).abs() < 1.0, "{chip:?}");
        assert!(s.is_realtime());
        assert!(s.describe().starts_with("fake ("), "{}", s.describe());
        // odd block sizes: the converter carries the odd byte
        let bytes: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
        for c in bytes.chunks(333) {
            tx.send(c.to_vec()).unwrap();
        }
        let got = read_n(&mut s, 5_000);
        assert_eq!(got.len(), 5_000);
        let mut want = Vec::new();
        crate::queue::cu8_to_complex(&bytes, &mut want);
        assert_eq!(got, want);

        assert_eq!(s.set_center_frequency(100.1e6).unwrap(), 100.1e6);
        assert_eq!(s.center_frequency(), 100.1e6);
        s.set_gain(None).unwrap();
        assert_eq!(s.gain_control().unwrap().value, None);
        s.set_gain(Some(12.5)).unwrap();
        let control = s.gain_control().unwrap();
        assert_eq!(control.value, Some(control.snap(12.5)));
        assert_eq!(s.set_sample_rate(2_048_000.0).unwrap(), 2_048_000.0);
        assert_eq!(s.sample_rate(), 2_048_000.0);
        assert!(s.set_sample_rate(500_000.0).is_err());
        if chip != FakeChip::E4000 {
            // the VGA set by hand stays over a retune, until an overall gain is asked for
            let vga = |s: &RtlUsbSource| s.gain_stages()[2].value;
            assert_eq!(vga(&s), 8.0);
            s.set_gain_stage("rtl.vga", 14.0).unwrap();
            s.set_center_frequency(446e6).unwrap();
            assert_eq!(vga(&s), 14.0);
            // automatic gain has the same VGA before and after a retune
            s.set_gain(None).unwrap();
            assert_eq!(vga(&s), 8.0);
            s.set_center_frequency(447e6).unwrap();
            assert_eq!(vga(&s), 8.0);
        }
        s.set_ppm(5).unwrap();
        assert_eq!(s.dropped_samples(), 0);
    }
}

#[test]
fn failed_gain_write_restores_the_previous_tuner_mode_and_value() {
    for previous in [None, Some(297)] {
        let mut current = previous;
        let mut writes = Vec::new();
        let result = change_tuner_gain(&mut current, Some(496), |gain| {
            writes.push(gain);
            if gain == Some(496) { Err("tuner gain failed") } else { Ok(()) }
        });
        assert_eq!(result.unwrap_err(), "tuner gain failed");
        assert_eq!(writes, [Some(496), previous]);
        assert_eq!(current, previous);
    }
    let mut current = None;
    let e = change_tuner_gain(&mut current, Some(297), |_| Err("unplugged")).unwrap_err();
    assert!(e.contains("Failed to restore previous gain"));
}

#[test]
fn gain_is_replayed_when_leaving_direct_sampling() {
    let cfg = RtlUsbConfig { center: 7.1e6, gain: Some(29.0), ..Default::default() };
    let (mut s, _tx) = fake_source(FakeChip::R820T, &cfg);
    assert_eq!(s.gain_control().unwrap(), rusty_air_sdr_core::GainControl::fixed());
    s.set_center_frequency(100e6).unwrap();
    assert_eq!(lock(&s.shared.dev).as_ref().unwrap().get_tuner_gain(), 297);
    assert_eq!(s.gain_control().unwrap().value, Some(29.7));
    s.set_gain_stage("rtl.vga", 7.0).unwrap();
    let stages = s.gain_stages();
    assert_eq!(stages[2].value, 7.0);
    s.set_center_frequency(99e6).unwrap();
    assert_eq!(s.gain_stages(), stages);
    s.set_ppm(5).unwrap();
    assert_eq!(s.gain_stages(), stages);
    s.set_center_frequency(7.1e6).unwrap();
    assert!(s.gain_stages().is_empty());
    s.set_center_frequency(100e6).unwrap();
    assert_eq!(s.gain_stages(), stages);
    assert!(s.gain_control().unwrap().manual_stages);
}

#[test]
fn manual_gain_picks_a_tuner_step() {
    let cfg = RtlUsbConfig {
        gain: Some(29.0),
        ..RtlUsbConfig::default()
    };
    let (s, _tx) = fake_source(FakeChip::R820T, &cfg);
    let g = lock(&s.shared.dev).as_ref().unwrap().get_tuner_gain();
    assert_eq!(g, 297);
    assert_eq!(s.gain_control().unwrap().value, Some(29.7));
    assert_eq!(s.tuner(), Tuner::R820T);
}

#[test]
fn unplug_is_a_device_error_and_full_queue_drops_oldest() {
    let cfg = RtlUsbConfig {
        buffer_samples: 100,
        ..RtlUsbConfig::default()
    };
    let (mut s, tx) = fake_source(FakeChip::R820T, &cfg);
    tx.send(vec![128; 300]).unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    while s.buffered() < 100 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(s.dropped_samples(), 50);
    drop(tx);
    let mut buf = vec![Complex32::default(); 1000];
    assert_eq!(s.read(&mut buf).unwrap(), 100);
    let until = Instant::now() + Duration::from_secs(5);
    let err = loop {
        match s.read(&mut buf) {
            Err(e) => break e,
            Ok(_) if Instant::now() > until => panic!("no error after unplug"),
            Ok(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    };
    assert!(
        matches!(&err, Error::Device(m) if m.contains("unplugged")),
        "{err}"
    );
    assert!(s.describe().contains("stopped"));
}

#[test]
fn stall_is_a_device_error() {
    let cfg = RtlUsbConfig {
        stall_timeout: Duration::from_millis(100),
        ..RtlUsbConfig::default()
    };
    let (mut s, _tx) = fake_source(FakeChip::R820T, &cfg);
    std::thread::sleep(Duration::from_millis(400));
    let mut buf = vec![Complex32::default(); 10];
    assert!(matches!(s.read(&mut buf), Err(Error::Device(m)) if m.contains("no samples")));
}

#[test]
fn dead_dongle_control_errors() {
    let cfg = RtlUsbConfig::default();
    let (mut s, _tx) = fake_source(FakeChip::R820T, &cfg);
    // make every transfer fail from now on
    lock(&s.shared.dev).as_mut().unwrap().transport().0 = Box::new(Dead);
    assert!(matches!(
        s.set_center_frequency(99e6),
        Err(Error::Device(_))
    ));
    assert!(s.set_sample_rate(1_000_000.0).is_err());
    // the old frequency is kept
    assert!((s.center_frequency() - 100e6).abs() < 1.0);
}

struct Dead;
impl UsbTransfer for Dead {
    fn control_in(&mut self, _: u8, _: u8, _: u16, _: u16, _: &mut [u8], _: u32) -> i32 {
        code::NO_DEVICE
    }
    fn control_out(&mut self, _: u8, _: u8, _: u16, _: u16, _: &[u8], _: u32) -> i32 {
        code::NO_DEVICE
    }
    fn bulk_read(&mut self, _: u8, _: &mut [u8], _: u32) -> i32 {
        code::NO_DEVICE
    }
}

#[test]
fn radio_settings_direct_sampling_and_models() {
    let cfg = RtlUsbConfig {
        center: 7.1e6,
        ..RtlUsbConfig::default()
    };
    let (mut s, _tx) = fake_source(FakeChip::R820T, &cfg);
    assert!(s.controls().rtl && s.controls().bits == 8);
    assert_eq!(s.sample_rates().len(), RTL_RATES.len());
    // generic dongle at 7.1 MHz: Auto samples the Q input, with a note
    assert!(
        s.notes().iter().any(|n| n.contains("Q input")),
        "{:?}",
        s.notes()
    );
    let mut r = rusty_air_sdr_core::RadioSettings {
        rtl_agc: true,
        ..Default::default()
    };
    s.apply_radio_settings(&r).unwrap();
    r.treat_as_v4 = true;
    s.apply_radio_settings(&r).unwrap();
    assert!(s.describe().contains("Blog V4"), "{}", s.describe());
    assert!(s.notes().is_empty(), "{:?}", s.notes());
    r.treat_as_v4 = false;
    r.direct_sampling = rusty_air_sdr_core::DirectSampling::Off;
    s.apply_radio_settings(&r).unwrap();
    s.set_center_frequency(100e6).unwrap();
    assert!(s.notes().is_empty());
    let (v4, _tx) = fake_source(FakeChip::R828D, &RtlUsbConfig::default());
    assert!(v4.describe().contains("Blog V4"));
}

/// The Android app starts when a dongle of `KNOWN_DEVICES` is connected:
/// each one must be in the USB filter of the APK (decimal numbers).
#[test]
fn android_filter_has_every_dongle() {
    let xml = include_str!("../../../../android/res/xml/usb_device_filter.xml");
    for (vid, pid, name) in KNOWN_DEVICES {
        let entry = format!("<usb-device vendor-id=\"{vid}\" product-id=\"{pid}\" />");
        assert!(
            xml.contains(&entry),
            "{name} ({vid:04x}:{pid:04x}) is not in android/res/xml/usb_device_filter.xml"
        );
    }
}

#[test]
fn transfers_hold_about_10_ms_at_any_rate() {
    let plan = |rate: u32| {
        source::transfer_plan(&RtlUsbConfig {
            sample_rate: rate,
            ..RtlUsbConfig::default()
        })
    };
    // 2.4 MS/s: the default (49 152 bytes, 10 ms; 15 queued)
    assert_eq!(plan(2_400_000), (15, 3 * 32 * 512));
    // 3.2 MS/s: more transfers, so the queue holds the same time
    assert_eq!(plan(3_200_000), (20, 3 * 32 * 512));
    // 240 kS/s (MPT1327 and other narrow modes): 5 632 bytes are 11.7 ms, not 102 ms
    let (n, size) = plan(240_000);
    assert_eq!(size, 5632);
    assert!((13..=64).contains(&n), "{n}");
    // the queue keeps about the same time as at 2.4 MS/s
    assert!(n as f64 * size as f64 / 480_000.0 >= 0.15, "{n}");
    for rate in [225_001, 300_000, 900_001, 1_024_000, 2_048_000] {
        let (n, size) = plan(rate);
        assert!(size % 512 == 0 && size > 0 && size <= 49_152, "{rate}");
        assert!(
            size as f64 / (2.0 * rate as f64) <= 0.0125,
            "{rate}: {size}"
        );
        assert!((1..=64).contains(&n), "{rate}: {n}");
    }
}

fn r828d(vendor: &'static str, product: &'static str) -> Dev {
    let mut f = FakeRtl::new(FakeChip::R828D);
    f.vendor = vendor;
    f.product = product;
    RtlSdr::open(AnyUsb(Box::new(f))).map_err(|e| e.0).unwrap()
}

#[test]
fn v4_crystal_when_its_strings_were_not_read() {
    // no strings: taken as a V4, the 28.8 MHz crystal (not 16 MHz: 446 MHz would be heard at about 246 MHz)
    let mut d = r828d("", "");
    assert_eq!(d.get_xtal_freq().1, 16_000_000);
    v4_model(&mut d, "fake", false, None);
    assert!(d.check_dongle_model("RTLSDRBlog", "Blog V4"));
    assert_eq!(d.get_xtal_freq().1, 28_800_000);
    // the system listed "Blog V4" (Windows keeps the product string but not the manufacturer)
    let mut d = r828d("", "Blog V4");
    v4_model(&mut d, "fake", false, Some("Blog V4"));
    assert_eq!(d.get_xtal_freq().1, 28_800_000);
    // no strings read, but the system lists another product: not guessed to be a V4, the 16 MHz crystal stays
    let mut d = r828d("", "");
    v4_model(&mut d, "fake", false, Some("RTL2838UHIDIR"));
    assert_eq!(d.get_xtal_freq().1, 16_000_000);
    assert!(!d.check_dongle_model("RTLSDRBlog", "Blog V4"));
    // an empty listed name is no name: the guess applies
    let mut d = r828d("", "");
    v4_model(&mut d, "fake", false, Some(" "));
    assert_eq!(d.get_xtal_freq().1, 28_800_000);
    let mut d = r828d("Realtek", "RTL2838UHIDIR");
    v4_model(&mut d, "fake", false, Some("RTL2838UHIDIR"));
    assert_eq!(d.get_xtal_freq().1, 16_000_000);
    v4_model(&mut d, "fake", true, None);
    assert_eq!(d.get_xtal_freq().1, 28_800_000);
    // a detected V4 and an R820T are left as they are
    let mut d = r828d("RTLSDRBlog", "Blog V4");
    v4_model(&mut d, "fake", false, None);
    assert_eq!(d.get_xtal_freq().1, 28_800_000);
    let mut f = FakeRtl::new(FakeChip::R820T);
    f.vendor = "";
    f.product = "";
    let mut d = RtlSdr::open(AnyUsb(Box::new(f))).map_err(|e| e.0).unwrap();
    v4_model(&mut d, "fake", false, None);
    assert_eq!(d.get_xtal_freq().1, 28_800_000);
    assert!(!d.check_dongle_model("RTLSDRBlog", "Blog V4"));
}

#[test]
fn usb_string_descriptors() {
    let raw = [
        18, 3, b'B', 0, b'l', 0, b'o', 0, b'g', 0, b' ', 0, b'V', 0, b'4', 0, 0, 0,
    ];
    let s = transfer::decode_string_descriptor(&raw).unwrap();
    let mut out = [0u8; 32];
    let n = transfer::copy_ascii(&s, &mut out) as usize;
    assert_eq!(&out[..n], b"Blog V4");
    assert!(transfer::decode_string_descriptor(&[4, 2, 0, 0]).is_none());
    assert!(transfer::decode_string_descriptor(&[]).is_none());
    // a length past the data is cut to the data
    assert_eq!(
        transfer::decode_string_descriptor(&[40, 3, b'A', 0]).as_deref(),
        Some("A")
    );
}

/// A dongle whose tuner stops locking when the flag goes off.
struct Unlocked(FakeRtl, Arc<AtomicBool>);

impl UsbTransfer for Unlocked {
    fn control_in(&mut self, rt: u8, rq: u8, v: u16, i: u16, b: &mut [u8], t: u32) -> i32 {
        self.0.lock = self.1.load(Ordering::Relaxed);
        self.0.control_in(rt, rq, v, i, b, t)
    }
    fn control_out(&mut self, rt: u8, rq: u8, v: u16, i: u16, d: &[u8], t: u32) -> i32 {
        self.0.lock = self.1.load(Ordering::Relaxed);
        self.0.control_out(rt, rq, v, i, d, t)
    }
    fn bulk_read(&mut self, ep: u8, b: &mut [u8], t: u32) -> i32 {
        self.0.bulk_read(ep, b, t)
    }
    fn string_descriptor(&mut self, w: UsbString, o: &mut [u8]) -> i32 {
        self.0.string_descriptor(w, o)
    }
    fn reset_device(&mut self) -> i32 {
        self.0.reset_device()
    }
    fn delay_ms(&mut self, _: u32) {}
}

#[test]
fn a_tuner_that_does_not_lock_is_told() {
    let lock = Arc::new(AtomicBool::new(true));
    let usb = Unlocked(FakeRtl::new(FakeChip::R820T), lock.clone());
    let dev = RtlSdr::open(AnyUsb(Box::new(usb))).map_err(|e| e.0).unwrap();
    let (_tx, rx) = mpsc::channel();
    let cfg = RtlUsbConfig::default();
    let mut s = RtlUsbSource::start(dev, Box::new(ChanStream(rx)), "fake".into(), &cfg).unwrap();
    assert!(s.notes().is_empty(), "{:?}", s.notes());
    lock.store(false, Ordering::Relaxed);
    s.set_center_frequency(1.7e9).unwrap();
    let n = s.notes();
    assert!(n.len() == 1 && n[0].contains("does not lock at 1700.000 MHz"), "{n:?}");
    lock.store(true, Ordering::Relaxed);
    s.set_center_frequency(446e6).unwrap();
    assert!(s.notes().is_empty(), "{:?}", s.notes());
}
