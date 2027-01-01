// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Platform panels: the windows of the features that are not modes (the
//! history and memories, the scanner, the map, the radio drivers, the tools,
//! the ham log, transmit...). Each platform package owns one file here
//! (`<package>.rs`) with `pub fn panels() -> Vec<Box<dyn Panel>>`, and its
//! crates under `crates/`. The list in [`all`] is complete: a package edits
//! only its own file, never this one or `app.rs`.
//!
//! The app shows each registered panel in the menu of its [`PanelGroup`].
//! An open panel is a window. Each frame the app calls [`Panel::tick`] on every
//! panel (open or not) and [`Panel::ui`] on the open ones. A panel never waits
//! on the engine: it reads the snapshot and the new decodes in [`PanelCtx`],
//! and asks for changes through it.

#![allow(dead_code)]

mod job;
pub(crate) mod late;
mod tune_rf;
pub use tune_rf::tune_rf;
pub(crate) use job::spawn_job;
pub mod audio;
pub mod busy;
pub mod geo;
pub mod ham;
pub mod iq_request;
pub mod net;
pub mod scan;
pub mod sdr;
pub mod store;
pub mod swarm;
pub mod toolbox;
pub mod tools;
pub mod tx;
pub mod videogen;
pub mod wide;

use egui::Ui;
use rusty_air_sdr_core::{Decode, Hz, ModeId, SourceKind, Station, TextOut};
use rusty_air_sdr_engine::{Command, DecodeInjector, Snapshot, Tap, TapId};

/// Every panel, in menu order. One line per package.
pub fn all() -> Vec<Box<dyn Panel>> {
    let mut v = Vec::new();
    v.extend(sdr::panels());
    v.extend(audio::panels());
    v.extend(wide::panels());
    v.extend(tx::panels());
    v.extend(scan::panels());
    v.extend(store::panels());
    v.extend(geo::panels());
    v.extend(tools::panels());
    v.extend(toolbox::panels());
    v.extend(videogen::panels());
    v.extend(ham::panels());
    v.extend(net::panels());
    v.extend(swarm::panels());
    v
}

/// The menu that lists a panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PanelGroup {
    /// Radios, rig control, recording, wideband receivers, transmit.
    Radio,
    /// Scanner, sweeps, scheduler, watchlists, automations.
    Scan,
    /// History, sessions, memories, band plans, exports.
    Data,
    /// Map, passes, propagation, tracks.
    Map,
    /// Measurement and analysis tools.
    Tools,
    /// Amateur radio: log, spots, Winlink, EchoLink.
    Ham,
    /// Servers, feeds, MQTT, MCP.
    Network,
}

impl PanelGroup {
    pub const ALL: [PanelGroup; 7] =
        [PanelGroup::Radio, PanelGroup::Scan, PanelGroup::Data, PanelGroup::Map, PanelGroup::Tools, PanelGroup::Ham, PanelGroup::Network];

    /// The menu title.
    pub fn name(self) -> &'static str {
        match self {
            PanelGroup::Radio => "Radio",
            PanelGroup::Scan => "Scan",
            PanelGroup::Data => "Data",
            PanelGroup::Map => "Map",
            PanelGroup::Tools => "Tools",
            PanelGroup::Ham => "Ham",
            PanelGroup::Network => "Network",
        }
    }
}

/// Places of the main window for a few compact controls of a panel ([`Panel::slot_ui`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    /// The Record section of the left panel (record, rewind, clip).
    Record,
    /// The Presets section of the left panel.
    Presets,
    /// The Tuner section of the left panel: the known frequencies of the mode.
    KnownFrequencies,
    /// Under the Sound output picker (Listen section, the phone's More tab): the copy of the sound.
    SoundOutput,
}

/// A window of a platform package.
pub trait Panel {
    /// Stable unique key, `[a-z0-9_]`, prefixed with the package name
    /// ("store_history", "scan_lists"). The settings file uses it.
    fn id(&self) -> &'static str;
    /// The window title and the menu entry.
    fn title(&self) -> &str;
    fn group(&self) -> PanelGroup;
    /// False: no menu entry, no window and no palette entry; the panel
    /// only draws its slots (for example the copy of the sound, under the
    /// Sound output picker).
    fn in_menu(&self) -> bool {
        true
    }
    /// The selected volume and device, and whether the system default plays instead. Called before [`Panel::tick`].
    fn main_sound(&mut self, _ctx: &egui::Context, _volume: f32, _device: &str, _fallback: bool) {}
    /// The size of the window when it first opens.
    fn window_size(&self) -> [f32; 2] {
        [420.0, 320.0]
    }
    /// The smallest the window can be on a desktop (a window remembered smaller from an older version grows to it).
    fn window_min_size(&self) -> [f32; 2] {
        [0.0, 0.0]
    }
    /// The engine started (also after a restart): add taps and keep the
    /// decode injector if you need them. Taps of the old engine are gone.
    fn attach(&mut self, engine: &mut EngineHost<'_>) {
        let _ = engine;
    }
    /// Called each frame, open or not: take what is new (for example to raise an alert). Must be quick.
    fn tick(&mut self, cx: &mut PanelCtx<'_>) {
        let _ = cx;
    }
    /// Draw the window contents.
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>);
    /// The spectrum follows the Band plans panel, including imported plans.
    fn spectrum_plan(&mut self) -> Option<&rusty_air_sdr_store::bandplan::Plan> {
        None
    }
    /// Borrow the current bank without reopening the memories file.
    fn spectrum_memories(&self) -> &[rusty_air_sdr_store::memory::Memory] {
        &[]
    }
    /// Draw compact controls in a place of the main window. Return false
    /// (the default) when the panel has nothing for this slot.
    fn slot_ui(&mut self, _slot: Slot, _ui: &mut Ui, _cx: &mut PanelCtx<'_>) -> bool {
        false
    }
    /// Draw one named part of the panel on a page of a workspace tab
    /// (for example "awards" of the logbook). Return false (the default)
    /// when the panel has no such part: the page then draws [`Panel::ui`].
    fn section_ui(&mut self, _section: &str, _ui: &mut Ui, _cx: &mut PanelCtx<'_>) -> bool {
        false
    }
    /// The app hands its Calls tab's desk (one per receiver) to the panels that save or show calls.
    fn share_calls(&mut self, _desk: &crate::widgets::calls::desk::CallDesk) {}
    /// A follower of calls tuned the receiver to `freq` ([`PanelCtx::follow_tune`]).
    fn follower_moved(&mut self, _freq: Hz) {}
    /// Stop from outside the window (Android's notification): end the recordings, the sweep or the transmission.
    /// Nothing may start the receiver again.
    fn stop_all(&mut self) {}
    /// The app or this receiver closes: write what must not be lost, and tell the threads that write files to end
    /// ([`Panel::exit_wait`] waits for them). Can be called twice.
    fn exit(&mut self) {
        self.stop_all();
    }
    /// After [`Panel::exit`] of all panels: wait for the files that threads still write, at most until `end`.
    fn exit_wait(&mut self, _end: std::time::Instant) {}
    /// What is lost when the app closes now, in words for the user: the app then asks first.
    fn unsaved(&self) -> Option<String> {
        None
    }
    /// True while the panel uses the radio without the receiver.
    fn uses_radio(&self) -> bool {
        false
    }
    /// What the panel sends now, or again by itself in a later slot ("FT8  14.074 MHz").
    fn transmitting(&self) -> Option<String> {
        None
    }
    /// True while the panel records something (the "rec" light of the top bar).
    fn recording(&self) -> bool {
        false
    }
    /// Some while the password-protected player is running, even with no listeners.
    fn audio_listeners(&self) -> Option<usize> {
        None
    }
    /// What the panel has armed or sends now: every page then shows it with a button that calls [`Panel::transmit_halt`].
    fn transmit_state(&self) -> Option<String> {
        None
    }
    fn transmit_halt(&mut self) {}
    /// The panel's own settings as text (JSON), saved with the app settings.
    fn save(&self) -> Option<String> {
        None
    }
    /// Read the text that `save` gave. Bad text must not panic.
    fn load(&mut self, saved: &str) {
        let _ = saved;
    }
}

/// What a panel may do with a new engine (see [`Panel::attach`]).
pub struct EngineHost<'a> {
    pub(crate) add: &'a mut dyn FnMut(Box<dyn Tap>) -> Option<TapId>,
    pub(crate) injector: Option<DecodeInjector>,
}

impl EngineHost<'_> {
    /// Add a tap to the engine (see `rusty_air_sdr_engine::tap` for the rules).
    pub fn add_tap(&mut self, tap: Box<dyn Tap>) -> Option<TapId> {
        (self.add)(tap)
    }

    /// A handle that puts decodes from other threads into the decode stream.
    pub fn decode_injector(&self) -> Option<DecodeInjector> {
        self.injector.clone()
    }
}

/// What the app asks for after the panels ran (see [`PanelCtx`]).
#[derive(Debug, Default)]
pub struct Requests {
    pub center: Option<Hz>,
    pub offset: Option<Hz>,
    /// The move is by a follower of calls, not by the user ([`PanelCtx::follow_tune`]).
    pub follow: bool,
    pub mode: Option<ModeId>,
    pub station: Option<Station>,
    pub commands: Vec<Command>,
    /// Panels to open (ids), for example from a button in a slot.
    pub open: Vec<&'static str>,
    /// Start the receiver (as the Start button does).
    pub start: bool,
    /// Frequencies to put in the memories (the Memories panel takes them
    /// in the next frame, see [`PanelCtx::new_memories`]).
    pub memories: Vec<NewMemory>,
    /// The Memories panel says each frame if the tuned frequency and mode
    /// are in the memories (the star of the top bar).
    pub starred: Option<bool>,
    /// Make this IQ file the source (the Recording library).
    pub open_file: Option<String>,
    /// Open the list or the dialog of IQ files, as File > Open IQ file.
    pub pick_file: bool,
    /// Start (`Some(true)`) or stop (`Some(false)`) the IQ recording of the
    /// recorder (Recorder panel, its format and folder). See `iq_request`.
    pub record_iq: Option<bool>,
    /// The search panel says each frame if it finds, identifies and decodes
    /// the carriers of the span (the switch above the spectrum shows it).
    pub search_on: Option<bool>,
    /// The signal that is selected in the identifier's results (low and
    /// high edge, RF Hz): the spectrum marks it. Said each frame.
    pub id_mark: Option<(Hz, Hz)>,
    /// The sweep retunes the radio: where it is now and the frequency it
    /// goes back to at Stop (RF Hz). Said each frame while it runs.
    pub sweep: Option<SweepState>,
    /// A new converter (up-converter / LNB) for the radio settings (the
    /// Panorama's LNB row): the app keeps it and sends the radio settings.
    pub converter: Option<rusty_air_sdr_core::Converter>,
}

/// What the spectrum's Identify and Scan buttons ask the identifier.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum IdentifyAsk {
    /// The signal in this region (low and high edge, radio frequencies in
    /// Hz: a right-click followed by a retune still asks about the clicked
    /// frequency).
    Region(Hz, Hz),
    /// The selected channel: the one the receiver is tuned to.
    Tuned,
    /// Every signal of the capture, once.
    Scan,
}

/// The sweep of the Scan page, for the status bar and the spectrum header.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SweepState {
    /// The centre of the step now.
    pub now_hz: Hz,
    /// The centre and offset the radio goes back to at Stop.
    pub back_center: Hz,
    pub back_offset: Hz,
}

/// A frequency that a panel asks to keep in the memories.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewMemory {
    pub freq_hz: f64,
    /// Mode id ("fm"); empty: none.
    pub mode: String,
    pub name: String,
    pub group: String,
    pub bandwidth_hz: f64,
    /// The star of the top bar: when this frequency and mode are in the
    /// memories already, remove them (one press stores, the next removes).
    pub toggle: bool,
}

/// Most commands the panels may ask for in one frame.
pub const MAX_PANEL_COMMANDS: usize = 64;

/// What a panel sees and may change in one frame.
pub struct PanelCtx<'a> {
    /// The latest engine snapshot.
    pub snapshot: &'a Snapshot,
    /// The decodes that came since the last frame.
    pub new_decodes: &'a [Decode],
    /// The running text that came since the last frame.
    pub new_text: &'a [TextOut],
    /// The selected mode, the centre and the offset of the top bar.
    pub mode: ModeId,
    pub center: Hz,
    pub offset: Hz,
    pub station: &'a Station,
    /// The user asked on the spectrum to identify a signal, or to scan the
    /// signals of the capture once. The identifier panel takes it.
    pub identify: Option<IdentifyAsk>,
    /// The user asked on the spectrum to identify all the signals of the
    /// span (`Some(true)`), or to stop that (`Some(false)`, the switch above
    /// the spectrum). The search panel takes it.
    pub identify_all: Option<bool>,
    /// The "Whole span" and "Follow calls" switches above the spectrum.
    pub whole_span: bool,
    pub follow_calls: bool,
    /// The main audio is muted (the top bar's mute).
    pub muted: bool,
    /// The source the engine was told to open (None: not yet).
    pub source: Option<&'a SourceKind>,
    /// Frequencies that panels asked to keep in the last frame (the
    /// Memories panel stores them).
    pub new_memories: &'a [NewMemory],
    pub(crate) requests: &'a mut Requests,
}

impl PanelCtx<'_> {
    /// Tune: the top bar follows. None keeps the value.
    pub fn tune(&mut self, center: Option<Hz>, offset: Option<Hz>) {
        if let Some(c) = center.filter(|c| c.is_finite() && *c >= 0.0) {
            self.requests.center = Some(c);
        }
        if let Some(o) = offset.filter(|o| o.is_finite()) {
            self.requests.offset = Some(o);
        }
    }

    /// [`PanelCtx::tune`] of a follower of calls: it goes to a call, or back from it. The panels hear of it
    /// ([`Panel::follower_moved`]), so that it does not count as a change by the user.
    pub fn follow_tune(&mut self, center: Option<Hz>, offset: Option<Hz>) {
        self.tune(center, offset);
        self.requests.follow = true;
    }

    /// Change the mode, as the mode picker does.
    pub fn set_mode(&mut self, mode: ModeId) {
        self.requests.mode = Some(mode);
    }

    /// Change the user's station (it is saved, and sent to the engine).
    pub fn set_station(&mut self, station: Station) {
        self.requests.station = Some(station);
    }

    /// Start the receiver, as the Start button does.
    pub fn start_receiver(&mut self) {
        self.requests.start = true;
    }

    /// Keep a frequency in the memories.
    pub fn add_memory(&mut self, m: NewMemory) {
        if m.freq_hz.is_finite() && m.freq_hz > 0.0 && self.requests.memories.len() < MAX_PANEL_COMMANDS {
            self.requests.memories.push(m);
        }
    }

    /// Open the window of a panel (by id).
    pub fn open_panel(&mut self, id: &'static str) {
        if !self.requests.open.contains(&id) {
            self.requests.open.push(id);
        }
    }

    /// Use this converter (up-converter / LNB) from now on, as Settings >
    /// Radio does: the app's settings keep it.
    pub fn set_converter(&mut self, c: rusty_air_sdr_core::Converter) {
        self.requests.converter = Some(c);
    }

    /// Send another command to the engine (a receiver setting, the gain).
    /// The gain, a gain stage and the sample rate become the app's settings
    /// too, so its own controls show them.
    /// Use [`PanelCtx::tune`] and [`PanelCtx::set_mode`] for the frequency
    /// and the mode, so the top bar follows. False when too many this frame.
    pub fn send(&mut self, c: Command) -> bool {
        if self.requests.commands.len() >= MAX_PANEL_COMMANDS
            || matches!(c, Command::Shutdown | Command::SetCenter(_) | Command::SetOffset(_) | Command::SetTuning { .. } | Command::SetMode(_) | Command::SetStation(_))
        {
            return false;
        }
        self.requests.commands.push(c);
        true
    }
}

/// The settings key of a panel's saved text.
pub fn storage_key(id: &str) -> String {
    format!("panel.{id}")
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
