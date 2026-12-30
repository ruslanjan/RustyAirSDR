// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! `Command::SetAmp`: the user's amp switch is for the radio it was set on.

use super::*;
use std::sync::Mutex;

/// A radio with an amp; every `set_amp` is written down with the driver's name.
struct AmpSource {
    inner: FakeSource,
    name: String,
    on: bool,
    calls: Arc<Mutex<Vec<String>>>,
}

impl Source for AmpSource {
    fn sample_rate(&self) -> f64 {
        self.inner.sample_rate()
    }
    fn center_frequency(&self) -> Hz {
        self.inner.center_frequency()
    }
    fn set_center_frequency(&mut self, f: Hz) -> Result<Hz> {
        self.inner.set_center_frequency(f)
    }
    fn set_gain(&mut self, _db: Option<f32>) -> Result<()> {
        Ok(())
    }
    fn controls(&self) -> rusty_air_sdr_core::SourceControls {
        rusty_air_sdr_core::SourceControls {
            amp: true,
            amp_on: self.on,
            bias_tee: true,
            bits: 8,
            ..Default::default()
        }
    }
    fn set_amp(&mut self, on: bool) -> Result<()> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("{} {on}", self.name));
        self.on = on;
        Ok(())
    }
    fn set_bias_tee(&mut self, on: bool) -> Result<()> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("{} bias {on}", self.name));
        if !on && self.name == "broken" {
            return Err(Error::Device("bias command failed".into()));
        }
        Ok(())
    }
    fn read(&mut self, out: &mut [Complex32]) -> Result<usize> {
        self.inner.read(out)
    }
    fn is_realtime(&self) -> bool {
        self.inner.is_realtime()
    }
    fn describe(&self) -> String {
        self.name.clone()
    }
}

fn device(driver: &str) -> SourceKind {
    SourceKind::Device {
        driver: driver.into(),
        args: String::new(),
    }
}

fn amp_on(s: &crate::Snapshot) -> Option<bool> {
    s.controls.map(|c| c.amp_on)
}

/// Factories whose radios write down every amp and antenna power call.
fn logged(calls: &Arc<Mutex<Vec<String>>>) -> (crate::worker::Factories, Arc<Counts>) {
    let c2 = calls.clone();
    let (mut f, counts) = factories(tone_src(0.0), 1, None);
    let c3 = counts.clone();
    f.open_source = Box::new(move |k: &SourceKind, _r: &crate::deps::OpenRequest| {
        c3.opens.fetch_add(1, Ordering::SeqCst);
        let name = match k {
            SourceKind::Device { driver, .. } => driver.clone(),
            _ => "test".into(),
        };
        let mut source = tone_src(0.0);
        if name == "bad-rate" {
            source.rate = 0.0;
        }
        source.fail_read = name == "read-error";
        Ok(Box::new(AmpSource {
            inner: FakeSource {
                c: source,
                n: 0,
                center: 100e6,
            },
            name,
            on: false,
            calls: c2.clone(),
        }))
    });
    (f, counts)
}

#[test]
fn the_amp_stays_off_on_another_radio() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let (f, counts) = logged(&calls);
    let mut c = cfg(ModeId("ais"), 0.0, false);
    c.source = device("hackrf");
    let e = Engine::spawn_with(c, true, f);
    wait_for(&e, 5.0, |s| amp_on(s) == Some(false));
    // the user switches the HackRF's amp on
    assert!(e.send(Command::SetAmp(true)));
    wait_for(&e, 5.0, |s| amp_on(s) == Some(true));
    // Start again on the same radio: it opens with the amp on again
    let opens = counts.opens.load(Ordering::SeqCst);
    assert!(e.send(Command::SetSource(device("hackrf"))));
    wait_for(&e, 5.0, |s| {
        counts.opens.load(Ordering::SeqCst) > opens && amp_on(s) == Some(true)
    });
    assert_eq!(*calls.lock().unwrap(), ["hackrf true", "hackrf bias false", "hackrf false", "hackrf true"]);
    // another radio: its amp is never switched on, though no "off" came
    let opens = counts.opens.load(Ordering::SeqCst);
    assert!(e.send(Command::SetSource(device("airspyhf"))));
    wait_for(&e, 5.0, |s| {
        counts.opens.load(Ordering::SeqCst) > opens && s.source == "airspyhf" && amp_on(s).is_some()
    });
    assert_eq!(amp_on(&e.snapshot()), Some(false));
    // and back on the first radio: off too, until the user switches it on
    let opens = counts.opens.load(Ordering::SeqCst);
    assert!(e.send(Command::SetSource(device("hackrf"))));
    wait_for(&e, 5.0, |s| {
        counts.opens.load(Ordering::SeqCst) > opens && s.source == "hackrf" && amp_on(s).is_some()
    });
    assert_eq!(amp_on(&e.snapshot()), Some(false));
    assert_eq!(*calls.lock().unwrap(), [
        "hackrf true", "hackrf bias false", "hackrf false", "hackrf true",
        "hackrf bias false", "hackrf false", "airspyhf bias false", "airspyhf false",
    ]);
}

#[test]
fn antenna_power_stays_off_on_another_radio() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let (f, counts) = logged(&calls);
    let mut c = cfg(ModeId("ais"), 0.0, false);
    c.source = device("rtlsdr");
    let e = Engine::spawn_with(c, true, f);
    wait_for(&e, 5.0, |s| s.source == "rtlsdr");
    // the user turns antenna power on for the first radio
    assert!(e.send(Command::SetBiasTee(true)));
    let t0 = Instant::now();
    while !calls
        .lock()
        .unwrap()
        .contains(&"rtlsdr bias true".to_string())
    {
        assert!(t0.elapsed() < Duration::from_secs(5), "bias-tee never set");
        std::thread::sleep(Duration::from_millis(5));
    }
    // the same radio started again keeps it
    let opens = counts.opens.load(Ordering::SeqCst);
    assert!(e.send(Command::SetSource(device("rtlsdr"))));
    wait_for(&e, 5.0, |_| counts.opens.load(Ordering::SeqCst) > opens);
    wait_for(&e, 5.0, |s| s.source == "rtlsdr");
    // another radio with antenna power: never given the old choice
    let opens = counts.opens.load(Ordering::SeqCst);
    assert!(e.send(Command::SetSource(device("hackrf"))));
    wait_for(&e, 5.0, |s| {
        counts.opens.load(Ordering::SeqCst) > opens && s.source == "hackrf"
    });
    // and back on the first: off until the user turns it on there again
    let opens = counts.opens.load(Ordering::SeqCst);
    assert!(e.send(Command::SetSource(device("rtlsdr"))));
    wait_for(&e, 5.0, |s| {
        counts.opens.load(Ordering::SeqCst) > opens && s.source == "rtlsdr"
    });
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        *calls.lock().unwrap(),
        [
            "rtlsdr bias true", "rtlsdr bias false", "rtlsdr false", "rtlsdr bias true",
            "rtlsdr bias false", "rtlsdr false", "hackrf bias false", "hackrf false",
        ]
    );
}

#[test]
fn stop_powers_down_before_idle_and_shutdown_repeats_it_after_restart() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let (f, _) = logged(&calls);
    let mut c = cfg(ModeId("ais"), 0.0, false);
    c.source = device("radio");
    let e = Engine::spawn_with(c, true, f);
    wait_for(&e, 5.0, |s| amp_on(s) == Some(false));
    assert!(e.send(Command::SetBiasTee(true)));
    assert!(e.send(Command::SetAmp(true)));
    wait_for(&e, 5.0, |s| amp_on(s) == Some(true));
    assert!(e.send(Command::Stop));
    wait_idle(&e);
    let cycle = ["radio bias true", "radio true", "radio bias false", "radio false"];
    assert_eq!(*calls.lock().unwrap(), cycle);
    assert!(e.send(Command::Start));
    wait_for(&e, 5.0, |s| amp_on(s) == Some(true));
    drop(e);
    assert_eq!(*calls.lock().unwrap(), cycle.repeat(2));
}

#[test]
fn bias_failure_does_not_skip_amp_shutdown_without_ui_commands() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let (f, _) = logged(&calls);
    let mut c = cfg(ModeId("ais"), 0.0, false);
    c.source = device("broken");
    let e = Engine::spawn_with(c, true, f);
    wait_for(&e, 5.0, |s| s.source == "broken" && s.controls.is_some());
    drop(e);
    assert_eq!(*calls.lock().unwrap(), ["broken bias false", "broken false"]);
}

#[test]
fn release_power_on_rejected_open_and_before_reconnecting() {
    for name in ["bad-rate", "read-error"] {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (f, _) = logged(&calls);
        let mut c = cfg(ModeId("ais"), 0.0, false);
        c.source = device(name);
        let e = Engine::spawn_with(c, true, f);
        wait_for(&e, 5.0, |s| s.error.is_some() && s.controls.is_none());
        assert_eq!(*calls.lock().unwrap(), [format!("{name} bias false"), format!("{name} false")]);
    }
}

/// The IQ recorder fixes its format by the bits of the radio, also when it starts before the radio.
#[test]
fn a_tap_gets_the_bits_of_the_radio_with_the_samples() {
    struct Bits(Arc<Mutex<Vec<(TapMask, u8)>>>);
    impl Tap for Bits {
        fn name(&self) -> &str {
            "bits"
        }
        fn wants(&self) -> TapMask {
            TapMask::IQ | TapMask::CHANNEL_IQ
        }
        fn event(&mut self, ev: &TapEvent<'_>, ctx: &mut TapCtx) {
            self.0.lock().unwrap().push((ev.mask(), ctx.bits));
        }
    }
    let (f, _) = logged(&Arc::default());
    let mut c = cfg(ModeId("ais"), 0.0, false);
    c.source = device("hackrf");
    let e = Engine::spawn_with(c, false, f);
    let seen = Arc::new(Mutex::new(Vec::new()));
    e.add_tap(Box::new(Bits(seen.clone()))).unwrap();
    assert!(e.send(Command::Start));
    wait_for(&e, 5.0, |_| {
        let s = seen.lock().unwrap();
        [TapMask::IQ, TapMask::CHANNEL_IQ].iter().all(|m| s.contains(&(*m, 8)))
    });
    assert!(seen.lock().unwrap().iter().all(|s| s.1 == 8));
}
