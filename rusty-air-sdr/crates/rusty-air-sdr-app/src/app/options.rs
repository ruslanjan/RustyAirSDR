// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The command-line options that change the app at its start (for
//! screenshots), and the helpers that only the tests use.

use super::*;

/// Options from the command line.
#[derive(Debug, Default, Clone)]
pub struct Options {
    pub screenshot: Option<std::path::PathBuf>,
    pub screenshot_frames: u64,
    pub autostart: bool,
    /// Do not start the engine thread (tests).
    pub no_engine: bool,
    /// The workspace tab and sub-tab to open ("scan/sweep").
    pub tab: Option<String>,
    /// Another radio: "driver" or "driver:args".
    pub device: Option<String>,
    /// Start the sweep of these bands (MHz) once the receiver runs.
    pub sweep: Option<String>,
    /// Open a part for a screenshot: "radio" (Radio settings of the left
    /// panel) or "tuner" (the Tuner section).
    pub show: Option<String>,
    /// The size of the window in points (a screenshot of the phone layout).
    pub size: Option<(f32, f32)>,
    /// The zoom of the spectrum (a screenshot of a zoomed view).
    pub zoom: Option<f32>,
    /// The saved settings (None: a screenshot or a test).
    pub store: Option<crate::settings_file::SettingsFile>,
}

impl RustyAirSdrApp {
    /// The options for screenshots: the tab, the radio and a sweep.
    pub(super) fn apply_options(&mut self, opts: &Options) {
        if let Some(t) = &opts.tab {
            let (w, sub) = t.split_once('/').unwrap_or((t.as_str(), ""));
            if let Some(w) = Workspace::ALL.into_iter().find(|x| x.name().eq_ignore_ascii_case(w)) {
                self.s.workspace = w;
            }
            // a tab of the phone layout: --tab phone/radio
            if w.eq_ignore_ascii_case("phone")
                && let Some(t) = crate::widgets::phone_bar::PhoneTab::ALL.into_iter().find(|x| x.name().eq_ignore_ascii_case(if sub.eq_ignore_ascii_case("decodes") { "results" } else { sub }))
            {
                self.mobile.tab = t;
            }
            // the first word is enough: --tab scan/sweep is "Sweep range"
            let pick = |tabs: &[pages::SubTab]| tabs.iter().find(|x| x.0.eq_ignore_ascii_case(sub) || x.0.split(' ').next().is_some_and(|w| w.eq_ignore_ascii_case(sub))).map(|x| x.0.to_owned());
            // both pages have a Log
            match self.s.workspace {
                Workspace::Ham => self.s.ham_tab = pick(pages::HAM_TABS).unwrap_or_default(),
                Workspace::Scan => self.s.scan_tab = pick(pages::SCAN_TABS).unwrap_or_default(),
                _ => {}
            }
        }
        if opts.device.as_deref() == Some("rtlusb") {
            // the RTL-SDR on USB (screenshots of its Radio settings)
            self.s.source.kind = SourceType::RtlUsb;
        } else if let Some(d) = &opts.device {
            let (driver, args) = d.split_once(':').unwrap_or((d.as_str(), ""));
            self.s.source.kind = SourceType::Device;
            self.s.source.device_driver = driver.to_owned();
            self.s.source.device_args = args.to_owned();
        }
        // set once the spectrum has bins (an empty one holds the zoom at 1)
        self.zoom_option = opts.zoom;
        self.more.show = opts.show.clone();
        // a panel window for a screenshot: --show panel:store_frequencies
        if let Some(id) = opts.show.as_deref().and_then(|s| s.strip_prefix("panel:"))
            && self.panels.iter().any(|p| p.id() == id)
        {
            // the desktop window, or the sheet of the phone layout (--size 390x800)
            self.s.open_panels.insert(id.to_owned());
            self.mobile.sheets.insert(id.to_owned());
        }
        self.apply_show(opts.show.as_deref().unwrap_or(""));
        let phone_tab = self.mobile.tab;
        self.show_tab(opts.show.as_deref());
        // --tab phone/spectrum wins over the Results tab of --show receiver:<mode> (a mode on another phone tab)
        if opts.tab.as_deref().is_some_and(|t| t.to_ascii_lowercase().starts_with("phone/")) {
            self.mobile.tab = phone_tab;
        }
        if let Some(bands) = &opts.sweep
            && let Some(p) = self.panels.iter_mut().find(|p| p.id() == "scan_fastscan")
        {
            let text = serde_json::json!({ "profile": { "name": "Custom", "bands": bands, "min_dur_s": 0.0 }, "start_on_load": true });
            p.load(&text.to_string());
        }
    }
}

#[cfg(test)]
impl RustyAirSdrApp {
    pub(super) fn waterfall_width(&self) -> usize {
        self.waterfall.width()
    }

    pub(crate) fn test_add_panel(&mut self, p: Box<dyn PlatformPanel>, open: bool) {
        if open {
            self.s.open_panels.insert(p.id().to_owned());
        }
        self.panels.push(p);
    }

    /// Decodes as if the engine gave them this frame (no engine in tests).
    pub(crate) fn test_push_decodes(&mut self, d: Vec<Decode>) {
        self.frame_decodes = d;
    }

    pub(crate) fn test_panel_state(&self) -> (Hz, Option<String>) {
        (self.s.offset, self.panels.last().and_then(|p| p.save()))
    }
}
