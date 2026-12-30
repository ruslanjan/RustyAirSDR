// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the saved settings.

use super::*;

#[test]
fn source_kinds() {
    let mut f = SourceForm::default();
    assert_eq!(f.to_kind(), Ok(SourceKind::TestSignal(ModeId("fm"))));
    f.kind = SourceType::File;
    assert!(f.to_kind().is_err());
    f.file_path = "/tmp/a.cu8".into();
    assert_eq!(f.to_kind(), Ok(SourceKind::File { path: "/tmp/a.cu8".into(), rate: None, center: None, looped: true }));
    f.file_rate = "2.4M".into();
    f.file_center = "100.1".into();
    f.file_loop = false;
    assert_eq!(
        f.to_kind(),
        Ok(SourceKind::File { path: "/tmp/a.cu8".into(), rate: Some(2.4e6), center: Some(100.1e6), looped: false })
    );
    f.file_rate = "fast".into();
    assert!(f.to_kind().unwrap_err().contains("sample rate"));
    f.kind = SourceType::RtlTcp;
    assert_eq!(f.to_kind(), Ok(SourceKind::RtlTcp { host: "127.0.0.1".into(), port: 1234 }));
    f.rtl_host = " ".into();
    assert!(f.to_kind().is_err());
    (f.kind, f.rtl_usb_index) = (SourceType::RtlUsb, 1);
    assert_eq!(f.to_kind(), Ok(SourceKind::RtlUsb { index: 1 }));
    // the Driver list's other choice: the same dongle on librtlsdr
    f.rtl_driver = "vendor".into();
    assert_eq!(f.to_kind(), Ok(SourceKind::Device { driver: "rtlsdr".into(), args: "index=1,use=vendor".into() }));
    f.rtl_driver = "rust".into();
    assert_eq!(f.to_kind(), Ok(SourceKind::RtlUsb { index: 1 }));
    f.kind = SourceType::Device;
    assert!(f.to_kind().is_err());
    f.device_driver = " hackrf ".into();
    f.device_args = "serial=925f".into();
    assert_eq!(f.to_kind(), Ok(SourceKind::Device { driver: "hackrf".into(), args: "serial=925f".into() }));
}

#[test]
fn old_settings_without_usb_fields_load() {
    // a settings file written before the USB source existed
    let old = r#"{"source":{"kind":"RtlTcp","test_mode":"Ais","test_follows_mode":false,"file_path":"","file_rate":"","file_center":"","file_loop":true,"rtl_host":"10.0.0.2","rtl_port":1235},"mode":"Ais"}"#;
    let s: Settings = serde_json::from_str::<Settings>(old).unwrap().sanitized();
    assert_eq!(s.mode, ModeId("ais"));
    assert_eq!(s.source.test_mode, ModeId("ais"));
    assert_eq!(s.source.kind, SourceType::RtlTcp);
    assert_eq!(s.source.rtl_port, 1235);
    assert_eq!(s.source.rtl_usb_index, 0);
    let mut n = s.clone();
    n.source.kind = SourceType::RtlUsb;
    n.source.rtl_usb_index = 2;
    let back: Settings = serde_json::from_str(&serde_json::to_string(&n).unwrap()).unwrap();
    assert_eq!(back, n);
}

#[test]
fn the_rf_amp_is_never_saved() {
    let s = Settings { rf_amp: true, ..Settings::default() };
    assert!(!serde_json::to_string(&s).unwrap().contains("rf_amp"));
    assert!(!serde_json::from_str::<Settings>(r#"{"rf_amp":true}"#).unwrap().rf_amp);
}

#[test]
fn round_trip_and_defaults() {
    let s = Settings {
        mode: ModeId("ais"),
        offset: 25_000.0,
        params: BTreeMap::from([("ais".to_owned(), BTreeMap::from([("k".to_owned(), "v".to_owned())]))]),
        ..Settings::default()
    };
    let json = serde_json::to_string(&s).unwrap();
    let back: Settings = serde_json::from_str(&json).unwrap();
    assert_eq!(back, s);
    // missing fields take their defaults
    let partial: Settings = serde_json::from_str(r#"{"mode":"Adsb"}"#).unwrap();
    assert_eq!(partial.clone().sanitized().mode, ModeId("adsb"));
    assert_eq!(partial.fft_size, 2048);
    let new: Settings = serde_json::from_str(r#"{"mode":"pocsag"}"#).unwrap();
    assert_eq!(new.sanitized().mode, ModeId("pocsag"));
    // a mode this build does not have: the default mode at its frequency
    let unknown: Settings = serde_json::from_str(r#"{"mode":"dvbt9","center":5e6}"#).unwrap();
    let unknown = unknown.sanitized();
    assert_eq!(unknown.mode, DEFAULT_MODE);
    assert_eq!(unknown.center, 98e6);
}

#[test]
fn middle_80_is_persistent_and_opt_in_for_old_profiles() {
    let mut s: Settings = serde_json::from_str(r#"{"prefs":{"fft_auto":true}}"#).unwrap();
    assert!(!s.prefs.middle_80);
    s.prefs.middle_80 = true;
    let back: Settings = ron::from_str(&ron::to_string(&s).unwrap()).unwrap();
    assert!(back.sanitized().prefs.middle_80);
}

#[test]
fn fft_defaults_to_automatic_and_keeps_manual_sizes() {
    assert!(Settings::default().prefs.fft_auto);
    for n in [2048, 32768, 65536] {
        let old: Settings = serde_json::from_str(&format!(r#"{{"fft_size":{n}}}"#)).unwrap();
        let s = old.sanitized();
        assert_eq!(s.prefs.fft_for_engine(s.fft_size), n);
    }
}

#[test]
fn sanitize() {
    let s = Settings { fft_size: 3000, volume: 7.0, spec_min_db: 0.0, spec_max_db: -10.0, ..Settings::default() }.sanitized();
    assert_eq!(s.fft_size, 2048);
    assert_eq!(s.volume, 1.0);
    let t = Settings { ppm: f64::NAN, zoom: 1e6, tune_step: 7.0, ui_scale: 0.0, ..Settings::default() }.sanitized();
    assert_eq!((t.ppm, t.zoom, t.tune_step, t.ui_scale), (0.0, MAX_ZOOM, 0.0, 0.5));
    assert!(t.dc_removal && t.show_left);
    assert_eq!(s.spec_min_db, -110.0);
    assert_eq!(Settings { gain_auto: false, gain_db: 12.0, ..Settings::default() }.gain(), Some(12.0));
    assert_eq!(Settings::default().gain(), None);
}

#[test]
fn antenna_power_is_kept_only_for_its_own_radio() {
    let hackrf = |args: &str| SourceKind::Device { driver: "hackrf".into(), args: args.into() };
    let mut s = Settings::default();
    (s.source.kind, s.source.device_driver, s.source.device_args) = (SourceType::Device, "hackrf".into(), "serial=925f".into());
    s.bias_tee = true;
    s.bias_tee_radio = Some(hackrf("serial=925f"));
    let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert!(back.sanitized().bias_tee);
    // saved for another radio, or by an older build that did not say which: off
    let mut other = s.clone();
    other.source.device_args = "serial=0001".into();
    assert!(!other.sanitized().bias_tee);
    let old: Settings = serde_json::from_str(r#"{"bias_tee":true}"#).unwrap();
    assert!(!old.sanitized().bias_tee);
    // a radio without a serial (an index, the first found) can be another one next time: off
    let mut index = Settings { bias_tee: true, ..Settings::default() };
    (index.source.kind, index.source.rtl_usb_index) = (SourceType::RtlUsb, 0);
    index.bias_tee_radio = Some(SourceKind::RtlUsb { index: 0 });
    assert!(!index.sanitized().bias_tee);
    let mut first = s.clone();
    (first.source.device_args, first.bias_tee_radio) = (String::new(), Some(hackrf("")));
    assert!(!first.sanitized().bias_tee);
    assert!(names_one_radio(&hackrf("rate=10e6, serial = 925f")));
    assert!(!names_one_radio(&hackrf("index=0")) && !names_one_radio(&hackrf("serial=")));
    assert!(!names_one_radio(&SourceKind::RtlTcp { host: "pi".into(), port: 1234 }));
}

#[test]
fn choosing_another_file_clears_its_rate_and_centre() {
    let mut f = SourceForm { file_path: "a.cu8".into(), file_rate: "2.4M".into(), file_center: "100.1".into(), ..SourceForm::default() };
    f.choose_file("a.cu8".into());
    assert_eq!((f.kind, f.file_rate.as_str()), (SourceType::File, "2.4M"));
    f.choose_file("b.sigmf-meta".into());
    assert_eq!((f.file_path.as_str(), f.file_rate.as_str(), f.file_center.as_str()), ("b.sigmf-meta", "", ""));
}

#[test]
fn network_servers_are_remembered_newest_first_and_favourites_are_kept() {
    use crate::settings_servers::RECENT_SERVERS;
    let net = |d: &str| matches!(d, "kiwisdr" | "openwebrx");
    let mut f = SourceForm { kind: SourceType::Device, device_driver: "kiwisdr".into(), ..SourceForm::default() };
    f.remember_server(net);
    assert!(f.servers.is_empty(), "no address, nothing saved");
    for i in 0..20 {
        f.device_args = format!("host=kiwi{i}.example.org:8073");
        f.remember_server(net);
        if i == 0 {
            f.set_favourite("kiwisdr", "host=kiwi0.example.org:8073", true);
        }
    }
    let list: Vec<_> = f.servers_of("kiwisdr").map(|v| v.args.as_str()).collect();
    assert_eq!(list.len(), 1 + RECENT_SERVERS, "the starred one plus the last {RECENT_SERVERS}");
    assert_eq!((list[0], list[1]), ("host=kiwi0.example.org:8073", "host=kiwi19.example.org:8073"));
    // used again: to the top, once; another driver keeps its own list
    f.device_args = " host=kiwi5.example.org:8073".into();
    f.remember_server(net);
    assert_eq!(f.servers_of("kiwisdr").nth(1).unwrap().args, "host=kiwi5.example.org:8073");
    assert_eq!(f.servers_of("kiwisdr").filter(|v| v.args.contains("kiwi5.")).count(), 1);
    (f.device_driver, f.device_args) = ("openwebrx".into(), "host=sdr.example.org:8073".into());
    f.remember_server(net);
    assert_eq!(f.servers_of("openwebrx").count(), 1);
    // USB radios are not servers
    (f.device_driver, f.device_args) = ("hackrf".into(), "serial=925f".into());
    f.remember_server(net);
    assert_eq!(f.servers_of("hackrf").count(), 0);
    f.forget_server("kiwisdr", "host=kiwi0.example.org:8073");
    assert!(f.servers_of("kiwisdr").all(|v| !v.favourite));
    // they survive a save
    let back: Settings = ron::from_str(&ron::to_string(&Settings { source: f.clone(), ..Settings::default() }).unwrap()).unwrap();
    assert_eq!(back.source.servers, f.servers);
}
