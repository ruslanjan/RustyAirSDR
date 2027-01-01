// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The Radio list: the radios found come first, and choosing one chooses
//! its driver.

use crate::settings::{Settings, SourceType};
use crate::widgets::source::{DeviceLists, SourceOut, SourceUi, source_section};
use egui::accesskit::{Role, Toggled};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use rusty_air_sdr_sdr::DeviceInfo;

/// The last one: the app receives from the source.
type State = (Settings, SourceUi, SourceOut, bool);

fn harness(s: Settings) -> Harness<'static, State> {
    let mut ui = SourceUi::default();
    ui.lists.rtl = Some(vec![(0, "RTL-SDR Blog V4".into())]);
    ui.lists.sdr = Some(vec![
        DeviceInfo { driver: "hackrf".into(), args: "serial=abc925f".into(), name: "HackRF One 925f".into() },
        DeviceInfo { driver: "mirics".into(), args: String::new(), name: "SDRplay RSP1B".into() },
    ]);
    if s.source.device_driver == "soapy" {
        let lime = DeviceInfo { driver: "soapy".into(), args: "driver=lime,serial=1D3AC".into(), name: "LimeSDR Mini 1D3AC (SoapySDR)".into() };
        ui.lists.sdr.get_or_insert_default().push(lime);
    }
    Harness::builder().with_size(egui::vec2(420.0, 700.0)).build_ui_state(
        |ui, (s, t, out, open): &mut State| {
            let o = source_section(ui, s, t, *open, false, None);
            out.apply_source |= o.apply_source;
        },
        (s, ui, SourceOut::default(), false),
    )
}

fn combo<'a>(h: &'a Harness<'_, State>, text: &'a str) -> egui_kittest::Node<'a> {
    h.get_by(move |n| n.role() == Role::ComboBox && n.value().is_some_and(|v| v == text))
}

#[test]
fn found_radios_are_listed_and_pick_their_driver() {
    let mut h = harness(Settings::default());
    h.run();
    combo(&h, "Test signal").click();
    h.run();
    for l in ["RTL-SDR: RTL-SDR Blog V4", "HackRF One 925f", "SDRplay RSP1B", "SpyServer", "rtl_tcp", "IQ file"] {
        h.get_by_label(l);
    }
    h.get_by_label("SDRplay RSP1B").click();
    h.run();
    let (s, _, out, _) = h.state();
    assert_eq!((s.source.kind, s.source.device_driver.as_str()), (SourceType::Device, "mirics"));
    assert!(out.apply_source);
    // its options stay visible and editable
    h.get_by(|n| n.role() == Role::TextInput);
    combo(&h, "SDRplay RSP1B");
    // a dongle
    combo(&h, "SDRplay RSP1B").click();
    h.run();
    h.get_by_label("RTL-SDR: RTL-SDR Blog V4").click();
    h.run();
    assert_eq!(h.state().0.source.kind, SourceType::RtlUsb);
}

#[test]
fn saved_radio_with_options_and_one_not_plugged_in() {
    let mut s = Settings::default();
    s.source.kind = SourceType::Device;
    s.source.device_driver = "hackrf".into();
    s.source.device_args = "serial=abc925f,bias=on".into();
    let mut h = harness(s);
    h.run();
    combo(&h, "HackRF One 925f");
    h.state_mut().0.source.device_args = "serial=zzzz".into();
    h.run();
    combo(&h, "HackRF (not found)");
    // a network radio asks for its address
    combo(&h, "HackRF (not found)").click();
    h.run();
    h.get_by_label("KiwiSDR").click();
    h.run();
    assert_eq!(h.state().0.source.device_driver, "kiwisdr");
    assert_eq!(h.state().0.source.device_args, "");
    combo(&h, "KiwiSDR");
}

#[test]
fn soapy_radio_with_several_arguments_stays_chosen() {
    let mut s = Settings::default();
    s.source.kind = SourceType::Device;
    s.source.device_driver = "soapy".into();
    s.source.device_args = "driver=lime,serial=1D3AC,gain=30".into();
    let mut h = harness(s);
    h.run();
    combo(&h, "LimeSDR Mini 1D3AC (SoapySDR)");
    // another serial of the same driver is not this radio
    h.state_mut().0.source.device_args = "driver=lime,serial=FFFF".into();
    h.run();
    combo(&h, "SoapySDR (by its arguments)");
}

#[test]
fn a_dongle_offers_the_maker_library_but_starts_on_ours() {
    let mut s = Settings::default();
    s.source.kind = SourceType::RtlUsb;
    let mut h = harness(s);
    h.run();
    // our own driver is the default
    combo(&h, "Built-in (Rust)").click();
    h.run();
    let lib = rusty_air_sdr_sdr::driver_choices("rtlsdr").remove(1);
    if lib.available {
        h.get_by_label(&lib.label).click();
        h.run();
        let (s, _, out, _) = h.state();
        assert_eq!(s.source.rtl_driver, "vendor");
        assert!(out.apply_source);
        combo(&h, &lib.label);
    } else {
        // not here: shown, but cannot be picked
        h.get_by_label(&format!("{} (not available)", lib.label));
        assert_eq!(h.state().0.source.rtl_driver, "");
    }
}

#[test]
fn hackrf_airspy_and_hf_plus_have_the_driver_list() {
    for (driver, args) in [("hackrf", "serial=abc925f"), ("airspy", ""), ("airspyhf", "")] {
        let mut s = Settings::default();
        s.source.kind = SourceType::Device;
        s.source.device_driver = driver.into();
        s.source.device_args = args.into();
        let mut h = harness(s);
        h.run();
        combo(&h, "Built-in (Rust)");
    }
}

#[test]
fn sdrplay_api_radio_not_plugged_in_has_a_readable_name() {
    let mut s = Settings::default();
    s.source.kind = SourceType::Device;
    s.source.device_driver = "sdrplay".into();
    s.source.device_args = "serial=2405210760".into();
    let mut h = harness(s);
    h.run();
    combo(&h, "SDRplay (not found)");
}

#[test]
fn spyserver_format_follows_saved_options_and_reapplies_only_on_change() {
    let mut s = Settings::default();
    s.source.kind = SourceType::Device;
    s.source.device_driver = "spyserver".into();
    s.source.device_args = "host=pi;Format=8;port=5555, FORMAT = 16,rate=1475k".into();
    let mut h = harness(s);
    h.run();
    assert_eq!(h.get_by_label("16-bit").accesskit_node().toggled(), Some(Toggled::True));
    h.get_by_label("16-bit").click();
    h.run();
    assert!(!h.state().2.apply_source);
    h.get_by_label("8-bit").click();
    h.run();
    assert!(h.state().2.apply_source);
    assert_eq!(h.state().0.source.device_args, "host=pi,port=5555,rate=1475k");
    assert_eq!(h.get_by_label("8-bit").accesskit_node().toggled(), Some(Toggled::True));
    h.state_mut().0.source.device_driver = "kiwisdr".into();
    h.run();
    assert!(h.query_by_label("Wire format").is_none());
}

#[test]
fn kiwisdr_and_openwebrx_list_their_saved_servers() {
    use crate::settings::SavedServer;
    let saved = |d: &str, a: &str, fav| SavedServer { driver: d.into(), args: a.into(), favourite: fav };
    let mut s = Settings::default();
    s.source.servers = vec![
        saved("kiwisdr", "host=last.example.org:8073", false),
        saved("openwebrx", "host=owrx.example.org:8073", false),
        saved("kiwisdr", "host=fav.example.org:8073", true),
    ];
    let mut h = harness(s);
    h.run();
    combo(&h, "Test signal").click();
    h.run();
    h.get_by_label("KiwiSDR").click();
    h.run();
    // picking KiwiSDR opens the server used last
    assert_eq!(h.state().0.source.device_args, "host=last.example.org:8073");
    let fav = h.get_by_label("host=fav.example.org:8073").rect();
    let last = h.get_by_label("host=last.example.org:8073").rect();
    assert!(fav.top() < last.top(), "starred first");
    assert!(h.query_by_label("host=owrx.example.org:8073").is_none(), "only this driver's servers");
    h.state_mut().2 = SourceOut::default();
    h.get_by_label("host=fav.example.org:8073").click();
    h.run();
    assert_eq!(h.state().0.source.device_args, "host=fav.example.org:8073");
    assert!(h.state().2.apply_source);
    // the favourite button of the server in the field, and forgetting one
    h.get_by_label("Favourite (remove)").click();
    h.run();
    assert!(h.state().0.source.servers.iter().all(|v| !v.favourite));
    h.get_by_label("Add to favourites").click();
    h.run();
    assert!(h.state().0.source.servers.iter().any(|v| v.favourite && v.args.contains("fav.")));
    let n = h.state().0.source.servers.len();
    h.get_all_by_label("Forget").next().unwrap().click();
    h.run();
    assert_eq!(h.state().0.source.servers.len(), n - 1);
}

#[test]
fn a_radio_opened_without_a_serial_has_the_name_of_the_listed_one() {
    let mut s = Settings::default();
    (s.source.kind, s.source.device_driver, s.source.device_args) = (SourceType::Device, "airspyhf".into(), "bias=off".into());
    let mut h = harness(s);
    // not on USB
    h.run();
    combo(&h, "Airspy HF+ (not found)");
    let hf = |serial: &str| DeviceInfo { driver: "airspyhf".into(), args: format!("serial={serial}"), name: format!("AIRSPY HF+ {serial}") };
    h.state_mut().1.lists.sdr.get_or_insert_default().extend([hf("AB01"), hf("AB02")]);
    h.run();
    combo(&h, "AIRSPY HF+ AB01").click();
    h.run();
    // the list marks the same one, and the other can be picked
    let on: Vec<_> = h.get_all_by_label_contains("AIRSPY HF+ AB").map(|n| n.accesskit_node().toggled()).collect();
    assert_eq!(on, [Some(Toggled::True), Some(Toggled::False)]);
    h.get_by_label("AIRSPY HF+ AB02").click();
    h.run();
    assert_eq!(h.state().0.source.device_args, "serial=AB02");
    combo(&h, "AIRSPY HF+ AB02");
}

#[test]
fn a_radio_in_use_that_its_library_does_not_list_is_not_called_missing() {
    let mut s = Settings::default();
    (s.source.kind, s.source.device_driver) = (SourceType::Device, "limesdr".into());
    let mut h = harness(s);
    h.state_mut().3 = true;
    h.run();
    combo(&h, "LimeSDR");
    h.state_mut().3 = false;
    h.run();
    combo(&h, "LimeSDR (not found)");
}

#[test]
fn the_driver_label_stands_beside_its_list_and_under_the_options() {
    let mut s = Settings::default();
    (s.source.kind, s.source.device_driver) = (SourceType::Device, "airspyhf".into());
    for width in [240.0, 300.0, 420.0] {
        let mut h = harness(s.clone());
        h.set_size(egui::vec2(width, 700.0));
        h.run();
        let options = h.get_by(|n| n.role() == Role::TextInput).rect();
        let (label, list) = (h.get_by(|n| n.role() == Role::Label && n.value().is_some_and(|v| v == "Driver")).rect(), combo(&h, "Built-in (Rust)").rect());
        assert!(label.top() >= options.bottom(), "{width}: {label:?} {options:?}");
        assert!(list.left() >= label.right() && list.y_range().contains(label.center().y), "{width}: {label:?} {list:?}");
        assert!(list.right() <= width + 0.5, "{width}: {list:?}");
    }
}

#[test]
fn a_source_that_fails_makes_one_look_for_radios() {
    let mut l = DeviceLists::default();
    l.source_failed(false);
    assert!(!l.busy());
    // it fails while a look runs, which may have seen the radio before it went: another look follows, and only one
    let (tx, rx) = std::sync::mpsc::channel();
    l.look_with(rx);
    l.source_failed(true);
    tx.send((Vec::new(), Vec::new())).unwrap();
    l.poll();
    assert!(!l.busy());
    l.source_failed(true);
    assert!(l.busy());
    let (tx, rx) = std::sync::mpsc::channel();
    l.look_with(rx);
    tx.send((Vec::new(), Vec::new())).unwrap();
    l.poll();
    l.source_failed(true);
    assert!(!l.busy(), "it still fails: no look for each frame");
    // it is plugged in again and runs: the list must have it again
    l.source_failed(false);
    assert!(l.busy());
}
