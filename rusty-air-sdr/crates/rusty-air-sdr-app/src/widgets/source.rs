// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The Source section of the left panel: one list of the radios found on
//! USB (RTL-SDR dongles and the other radios), then network radios, IQ
//! files and the test signal, and the fields of the chosen one. Choosing a
//! radio chooses its driver. The lists of radios come from a background
//! thread, because a USB scan can be slow.

use crate::settings::{Settings, SourceType};
use crate::widgets::mode_picker::mode_picker;
use crate::widgets::phone_bar::{is_touch, touch_sized};
use egui::{RichText, Ui};
use rusty_air_sdr_sdr::listed;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// What the Source section asks the app to do.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct SourceOut {
    /// Send the source form to the engine (a choice changed, Enter or Apply).
    pub apply_source: bool,
    /// The user asked for the file dialog.
    pub browse_file: bool,
}

type Lists = (Vec<(u32, String)>, Vec<rusty_air_sdr_sdr::DeviceInfo>);

/// The radios found (RTL-SDR dongles, other radios); None = not looked yet.
#[derive(Default)]
pub struct DeviceLists {
    pub rtl: Option<Vec<(u32, String)>>,
    pub sdr: Option<Vec<rusty_air_sdr_sdr::DeviceInfo>>,
    pending: Option<Receiver<Lists>>,
    /// The source failed when it was asked last, and a look must follow the one that runs.
    failed: bool,
    again: bool,
    /// The user pushed Refresh: show how many radios the search found.
    asked: bool,
}

impl DeviceLists {
    /// Look for radios on a background thread.
    pub fn refresh(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let ok = std::thread::Builder::new()
            .name("rusty-air-sdr-radio-list".into())
            .spawn(move || {
                let _ = tx.send((rusty_air_sdr_source::list_rtl_devices(), rusty_air_sdr_sdr::list_devices()));
            })
            .is_ok();
        if ok {
            self.pending = Some(rx);
        } else {
            self.rtl = Some(Vec::new());
            self.sdr = Some(Vec::new());
        }
    }

    /// Take the result of the background thread, if it is there.
    pub fn poll(&mut self) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok((r, d)) => {
                    self.rtl = Some(r);
                    self.sdr = Some(d);
                    self.pending = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.rtl.get_or_insert_with(Vec::new);
                    self.sdr.get_or_insert_with(Vec::new);
                    self.pending = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    /// The source fails now or not: when that changes, look for radios again (it may be unplugged, or plugged in again,
    /// and the list would show what was there before).
    pub fn source_failed(&mut self, failed: bool) {
        if failed != self.failed {
            // a look that runs may have seen the radio before it went
            self.again = self.busy();
            self.refresh();
        } else if self.again && !self.busy() {
            self.again = false;
            self.refresh();
        }
        self.failed = failed;
    }

    /// A look after Refresh that ends when the test says so.
    #[cfg(test)]
    pub fn look_with(&mut self, rx: Receiver<Lists>) {
        (self.asked, self.pending) = (true, Some(rx));
    }

    /// Refresh from the button: the result shows beside the button.
    pub fn refresh_asked(&mut self) {
        self.asked = true;
        self.refresh();
    }

    /// The line under the Refresh button once it was used. The search at the start has none: it went away when the
    /// search ended, and a tap in that moment missed what moved up.
    pub fn note(&self) -> Option<String> {
        if !self.asked {
            return None;
        }
        if self.busy() {
            return Some("looking…".to_owned());
        }
        match self.rtl.as_ref().map_or(0, Vec::len) + self.sdr.as_ref().map_or(0, Vec::len) {
            0 => Some("No radio found".to_owned()),
            n => Some(format!("{n} found")),
        }
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
}

/// State of the Source section between frames.
#[derive(Default)]
pub struct SourceUi {
    test_search: String,
    pub lists: DeviceLists,
    /// The arguments were typed this frame: they apply on Enter or Apply.
    typed: bool,
}

/// Radios reached over the network, or not found by a USB search: driver
/// key, name in the list, hint for the arguments.
const NETWORK: [(&str, &str, &str); 10] = [
    ("spyserver", "SpyServer", "host=name:5555"),
    ("kiwisdr", "KiwiSDR", "host=name:8073"),
    ("openwebrx", "OpenWebRX", "host=name:8073"),
    ("sdrpp", "SDR++ server", "host=127.0.0.1:5259"),
    ("tci", "TCI (ExpertSDR, SunSDR)", "host=127.0.0.1:40001"),
    ("hermeslite2", "Hermes Lite 2 / HPSDR", "host=name"),
    ("iqstream", "IQ stream", "host=name:port"),
    ("usrp", "USRP by address (UHD)", "addr=192.168.10.2"),
    ("pluto", "PlutoSDR (network)", "host=192.168.2.1"),
    ("simtx", "SimTX (game world)", "host=argon.simtx.net:5556"),
];
const OTHER: [(&str, &str, &str); 4] = [
    ("audio", "Sound card (IQ)", "device=part of its name"),
    ("soapy", "SoapySDR (by its arguments)", "driver=lime or driver=remote,remote=host"),
    ("bluefile", "BLUE file (Midas)", "path=file"),
    ("bandsim", "Simulated band", "signals=MHz:dBFS/..."),
];

/// True for a radio reached over the network by an address (KiwiSDR,
/// OpenWebRX ...): the ones whose servers the Source section remembers.
pub fn is_network(driver: &str) -> bool {
    NETWORK.iter().any(|n| n.0 == driver)
}

/// The name of a USB radio's driver, for one that is not plugged in now.
fn usb_name(driver: &str) -> &str {
    match driver {
        "hackrf" => "HackRF",
        "rtlsdr" => "RTL-SDR",
        "airspy" => "Airspy",
        "hydrasdr" => "HydraSDR RFOne",
        "airspyhf" => "Airspy HF+",
        "rx888" => "RX888",
        "limesdr" => "LimeSDR",
        "mirics" => "SDRplay / Mirics",
        "sdrplay" => "SDRplay",
        "funcube" => "FUNcube Dongle",
        "pluto" => "PlutoSDR",
        "bladerf" => "bladeRF",
        "perseus" => "Perseus",
        "rsa" => "Tektronix RSA",
        "signalhound-bb" | "signalhound-sp" | "signalhound-sm" => "Signal Hound",
        "g33ddc" => "WiNRADiO G33DDC",
        "usrp" => "USRP",
        "fobos" => "Fobos SDR",
        "soapy" => "SoapySDR radio",
        d => d,
    }
}

/// The driver's entry in the network and other lists.
fn fixed_entry(driver: &str) -> Option<(&'static str, &'static str, &'static str)> {
    NETWORK.iter().chain(OTHER.iter()).find(|n| n.0 == driver).copied()
}

/// What the Radio list shows as chosen. `open`: the app receives from it now, so it is there even when its library does
/// not list a radio in use.
fn chosen_name(s: &Settings, lists: &DeviceLists, open: bool) -> String {
    let f = &s.source;
    let missing = |name: &str, looked: bool| if looked && !open { format!("{name} (not found)") } else { name.to_owned() };
    match f.kind {
        SourceType::TestSignal | SourceType::File => f.kind.name().to_owned(),
        SourceType::RtlTcp => "rtl_tcp (network)".to_owned(),
        SourceType::RtlUsb => match lists.rtl.as_ref().and_then(|v| v.iter().find(|d| d.0 == f.rtl_usb_index)) {
            Some(d) => format!("RTL-SDR: {}", d.1),
            None if lists.rtl.is_none() => "RTL-SDR".to_owned(),
            None => missing(&format!("RTL-SDR #{}", f.rtl_usb_index), true),
        },
        SourceType::Device => {
            if let Some(d) = lists.sdr.as_ref().and_then(|v| listed::chosen(v, &f.device_driver, &f.device_args)) {
                return d.name.clone();
            }
            if let Some(n) = fixed_entry(&f.device_driver) {
                return n.1.to_owned();
            }
            if f.device_driver.is_empty() {
                return "(choose a radio)".to_owned();
            }
            missing(usb_name(&f.device_driver), lists.sdr.is_some())
        }
    }
}

/// The source picker: the radios found on USB at once, then network radios
/// and the other sources. Choosing one picks its driver; the fields of the
/// chosen source follow. `open`: the app receives from the chosen source now.
pub fn source_section(ui: &mut Ui, s: &mut Settings, text: &mut SourceUi, open: bool, pending: bool, error: Option<&str>) -> SourceOut {
    let mut out = SourceOut::default();
    text.lists.poll();
    if text.lists.rtl.is_none() || text.lists.sdr.is_none() {
        text.lists.refresh();
    }
    let before = (s.source.kind, s.source.test_mode, s.source.test_follows_mode, s.source.rtl_usb_index, s.source.device_driver.clone(), s.source.device_args.clone());
    ui.horizontal(|ui| {
        let name = ui.weak("Radio").id;
        let current = chosen_name(s, &text.lists, open);
        // the rest of the row is for Refresh: a long radio name is cut instead of pushing it off a small phone
        let refresh = 46.0 + 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x;
        let width = (ui.available_width() - refresh).max(60.0);
        ui.scope(|ui| {
            ui.set_max_width(width);
            egui::ComboBox::from_id_salt("source-picker")
                .selected_text(&current)
                .width(width)
                .truncate()
                .show_ui(ui, |ui| radio_list(ui, s, &text.lists))
                .response
                .labelled_by(name)
                .on_hover_text(&current);
        });
        if ui.add_enabled(!text.lists.busy(), egui::Button::new("Refresh")).on_hover_text("Look for radios again").clicked() {
            text.lists.refresh_asked();
        }
    });
    match text.lists.note() {
        Some(n) => {
            ui.weak(n);
        }
        // the controls below keep their ids when the look ends, else a press at that moment is lost
        None => ui.skip_ahead_auto_ids(1),
    }
    if s.source.kind != SourceType::RtlUsb {
        ui.horizontal_wrapped(|ui| source_fields(ui, s, &mut out, text));
    }
    out.apply_source |= driver_row(ui, s);
    saved_servers(ui, s, &mut out);
    let after = (s.source.kind, s.source.test_mode, s.source.test_follows_mode, s.source.rtl_usb_index, s.source.device_driver.clone(), s.source.device_args.clone());
    if after != before && !text.typed {
        out.apply_source = true;
    }
    text.typed = false;
    if text.lists.busy() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
    }
    if pending && ui.button("Apply").on_hover_text("Use this source now").clicked() {
        out.apply_source = true;
    }
    if let Some(e) = error {
        ui.colored_label(ui.visuals().error_fg_color, e);
    }
    out
}

/// The entries of the Radio list.
fn radio_list(ui: &mut Ui, s: &mut Settings, lists: &DeviceLists) {
    let f = &mut s.source;
    ui.weak(if lists.busy() { "Radios found (looking…)" } else { "Radios found" });
    let rtl = lists.rtl.as_deref().unwrap_or_default();
    let sdr = lists.sdr.as_deref().unwrap_or_default();
    for (i, name) in rtl {
        let on = f.kind == SourceType::RtlUsb && f.rtl_usb_index == *i;
        if ui.selectable_label(on, format!("RTL-SDR: {name}")).clicked() {
            (f.kind, f.rtl_usb_index) = (SourceType::RtlUsb, *i);
        }
    }
    let now = listed::chosen(sdr, &f.device_driver, &f.device_args).filter(|_| f.kind == SourceType::Device);
    for d in sdr {
        let on = now.is_some_and(|n| std::ptr::eq(n, d));
        if ui.selectable_label(on, &d.name).clicked() && !on {
            (f.kind, f.device_driver, f.device_args) = (SourceType::Device, d.driver.clone(), d.args.clone());
        }
    }
    if rtl.is_empty() && sdr.is_empty() && !lists.busy() {
        ui.weak("none found").on_hover_text(if cfg!(windows) {
            "Plug the radio in. On Windows, install the WinUSB driver for it with Zadig."
        } else {
            "Plug the radio in. On Linux, install the udev rules (legacy/packaging/linux/60-onair-sdr.rules)."
        });
    }
    ui.separator();
    ui.weak("Network");
    if ui.selectable_label(f.kind == SourceType::RtlTcp, "rtl_tcp").clicked() {
        f.kind = SourceType::RtlTcp;
    }
    let mut pick = |ui: &mut Ui, (key, name, _): (&str, &str, &str)| {
        let on = f.kind == SourceType::Device && f.device_driver == key;
        // a network radio opens at the server used last (starred or not)
        let saved = f.servers.iter().find(|v| v.driver == key).map(|v| v.args.clone());
        let mut item = ui.selectable_label(on, name);
        if let Some(server) = saved.as_deref().filter(|_| is_network(key)) {
            item = item.on_hover_text(format!("Connects over the network to {server}, the server used last. Pick another below."));
        }
        if item.clicked() && !on {
            (f.kind, f.device_driver, f.device_args) = (SourceType::Device, key.to_owned(), saved.unwrap_or_default());
        }
    };
    // the Android app has no SimTX (rusty_air_sdr_sdr::ANDROID_LEFT_OUT)
    for n in NETWORK.into_iter().filter(|n| !rusty_air_sdr_sdr::left_out(n.0)) {
        pick(ui, n);
    }
    ui.separator();
    ui.weak("Other");
    for n in OTHER {
        pick(ui, n);
    }
    for k in [SourceType::File, SourceType::TestSignal] {
        if ui.selectable_label(f.kind == k, k.name()).clicked() {
            f.kind = k;
        }
    }
}

/// The servers of the chosen network radio used before, and the starred
/// ones: a tap opens one, Fav keeps it at the top, Forget removes it. Under the
/// address field, as buttons that a finger can hit (also in the phone layout).
fn saved_servers(ui: &mut Ui, s: &mut Settings, out: &mut SourceOut) {
    let f = &mut s.source;
    if f.kind != SourceType::Device || !is_network(&f.device_driver) {
        return;
    }
    let driver = f.device_driver.clone();
    let now = f.device_args.trim().to_owned();
    let starred = f.servers.iter().any(|v| v.driver == driver && v.favourite && v.args.trim() == now);
    let list: Vec<_> = f.servers_of(&driver).cloned().collect();
    let size = egui::vec2(36.0, 32.0);
    ui.horizontal(|ui| {
        ui.weak(if list.is_empty() { "No saved servers yet" } else { "Saved servers" });
        if !now.is_empty() {
            let (text, tip) = if starred { ("Favourite (remove)", "Remove this server from the favourites") } else { ("Add to favourites", "Keep this server at the top of the list") };
            if ui.add(egui::Button::new(text).min_size(size)).on_hover_text(tip).clicked() {
                f.set_favourite(&driver, &now, !starred);
            }
        }
    });
    let mut open = None;
    let mut star = None;
    let mut forget = None;
    for v in &list {
        ui.horizontal(|ui| {
            let tip = if v.favourite { "A favourite: tap to remove it from the favourites" } else { "Make it a favourite: kept at the top" };
            if ui.add(egui::Button::selectable(v.favourite, "Fav").min_size(size)).on_hover_text(tip).clicked() {
                star = Some((v.args.clone(), !v.favourite));
            }
            if ui.add(egui::Button::new("Forget").min_size(size)).on_hover_text("Forget this server").clicked() {
                forget = Some(v.args.clone());
            }
            let on = v.args.trim() == now;
            let pick = egui::Button::selectable(on, RichText::new(&v.args).monospace()).min_size(egui::vec2(ui.available_width(), size.y)).truncate();
            if ui.add(pick).on_hover_text("Open this server").clicked() {
                open = Some(v.args.clone());
            }
        });
    }
    if let Some((args, fav)) = star {
        f.set_favourite(&driver, &args, fav);
    }
    if let Some(args) = forget {
        f.forget_server(&driver, &args);
    }
    if let Some(args) = open {
        f.device_args = args;
        out.apply_source = true;
    }
}

/// A driver or wire format change restarts the source.
fn driver_row(ui: &mut Ui, s: &mut Settings) -> bool {
    let f = &mut s.source;
    match f.kind {
        SourceType::Device if f.device_driver == "spyserver" => super::radio_settings::spyserver_format(ui, &mut f.device_args),
        SourceType::Device => driver_choice(ui, &f.device_driver, &mut f.device_args),
        SourceType::RtlUsb => {
            // our own driver (the default) or the installed librtlsdr
            let mut args = if f.rtl_vendor() { "use=vendor".to_owned() } else { String::new() };
            let picked = driver_choice(ui, "rtlsdr", &mut args);
            if picked {
                f.rtl_driver = rusty_air_sdr_sdr::choice::chosen_in(&args).to_owned();
            }
            picked
        }
        _ => false,
    }
}

/// The Driver list of a radio that has our Rust driver and the maker's
/// library (`use=rust|vendor` in its arguments), on a row of its own. True
/// when the user picked another driver: the source restarts with it.
fn driver_choice(ui: &mut Ui, driver: &str, args: &mut String) -> bool {
    let choices = rusty_air_sdr_sdr::driver_choices(driver);
    if choices.len() < 2 {
        return false;
    }
    let now = rusty_air_sdr_sdr::choice::chosen_in(args);
    let shown = choices.iter().find(|c| c.key == now).map_or(now.to_owned(), |c| c.label.clone());
    let mut picked = None;
    let touch = is_touch(ui);
    ui.horizontal(|ui| {
        let name = ui.weak("Driver").id;
        let width = ui.available_width();
        egui::ComboBox::from_id_salt("sdr-driver-choice")
            .selected_text(shown)
            .width(width)
            .truncate()
            .show_ui(ui, |ui| {
                if touch {
                    touch_sized(ui);
                }
                for c in &choices {
                    let label = if c.available { c.label.clone() } else { format!("{} (not available)", c.label) };
                    let r = ui.add_enabled(c.available, egui::Button::selectable(c.key == now, label));
                    if r.on_hover_text(&c.note).on_disabled_hover_text(&c.note).clicked() && c.key != now {
                        picked = Some(c.key);
                    }
                    // a finger cannot hover: the reason is a line of text
                    if touch && !c.available {
                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| ui.add(egui::Label::new(RichText::new(&c.note).weak()).wrap()));
                    }
                }
            })
            .response
            .labelled_by(name)
            .on_hover_text("Which driver runs this radio: our own, or the radio maker's library if ours does not work with it");
    });
    match picked {
        Some(k) => {
            *args = rusty_air_sdr_sdr::choice::with_use(args, k);
            true
        }
        None => false,
    }
}

fn source_fields(ui: &mut Ui, s: &mut Settings, out: &mut SourceOut, text: &mut SourceUi) {
    let f = &mut s.source;
    let enter = |r: &egui::Response| r.lost_focus() && r.ctx.input(|i| i.key_pressed(egui::Key::Enter));
    match f.kind {
        SourceType::Device => {
            // always shown: a network radio's address, a USB radio's options
            // (amp=, bias=, firmware= ...), which apply at every start
            let hint = fixed_entry(&f.device_driver).map_or("options", |n| n.2);
            let width = if f.device_driver == "spyserver" { ui.available_width() } else { 180.0 };
            let r = ui
                .add(egui::TextEdit::singleline(&mut f.device_args).id_salt("sdr-device-args").hint_text(hint).desired_width(width))
                .on_hover_text("Options of the radio, comma separated (serial=..., amp=on, bias=on ...)");
            text.typed |= r.changed();
            out.apply_source |= enter(&r);
        }
        SourceType::TestSignal => {
            ui.checkbox(&mut f.test_follows_mode, "of the mode").on_hover_text("The test signal follows the selected mode");
            if f.test_follows_mode {
                f.test_mode = s.mode;
            } else {
                mode_picker(ui, "test-mode-picker", &mut f.test_mode, &mut text.test_search, true);
            }
        }
        SourceType::File => {
            let name = std::path::Path::new(&f.file_path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "(no file)".to_owned());
            ui.label(RichText::new(name).monospace()).on_hover_text(&f.file_path);
            if ui.button("Open…").clicked() {
                out.browse_file = true;
            }
            ui.label("rate");
            let r = ui.add(egui::TextEdit::singleline(&mut f.file_rate).id_salt("file-rate").hint_text("auto").desired_width(70.0));
            out.apply_source |= enter(&r);
            ui.label("centre MHz");
            let r = ui.add(egui::TextEdit::singleline(&mut f.file_center).id_salt("file-center").hint_text("auto").desired_width(80.0));
            out.apply_source |= enter(&r);
            if ui.checkbox(&mut f.file_loop, "loop").changed() {
                out.apply_source = true;
            }
        }
        SourceType::RtlTcp => {
            let r = ui.add(egui::TextEdit::singleline(&mut f.rtl_host).id_salt("rtl-host").desired_width(110.0));
            out.apply_source |= enter(&r);
            let name_lbl = ui.label(":");
            ui.add(egui::DragValue::new(&mut f.rtl_port).range(1..=65535)).labelled_by(name_lbl.id);
        }
        // only its Driver list
        SourceType::RtlUsb => {}
    }
}
