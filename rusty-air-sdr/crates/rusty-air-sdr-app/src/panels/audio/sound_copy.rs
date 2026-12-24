// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The copy of the receiver's sound on a second output (what was the
//! "Audio output and clean-up" window, review B2 / UX map A1).

use super::*;

/// A copy of the receiver's sound on a second output. The main sound
/// output (the engine's, `Settings::audio_device`) is the one picker of
/// the app; this is only "Also play a copy on ..." under it, for a virtual
/// cable (VAC, VB-Cable) while the speakers keep playing. It has no
/// window: the Listen section draws it (`Slot::SoundOutput`). The copy
/// goes through the same clean-up as the main sound (the mode's Audio
/// cleanup). Saved under the id of the old "Audio output and clean-up"
/// window, whose device and on/off it keeps.
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(super) struct OutputSaved {
    /// The output of the copy: an id of the sound output list, or a
    /// device name (saved by the old window); "" is the system default.
    device: String,
    on: bool,
    volume: f32,
    /// False in an old file, where a volume of 0 was "not set".
    #[serde(default)]
    volume_set: bool,
}

impl Default for OutputSaved {
    fn default() -> Self {
        // full volume: 0 was "not set", and the window changed it when it opened
        OutputSaved { device: String::new(), on: false, volume: 1.0, volume_set: true }
    }
}

/// The output being opened on its own thread (opening waits for the
/// device, up to 5 s): the device asked for, and the result.
type Opening = (String, std::thread::JoinHandle<Result<rusty_air_sdr_audio::AudioOutput, String>>);

#[derive(Default)]
pub(super) struct OutputPanel {
    listen: Listener,
    saved: OutputSaved,
    /// The device the copy plays on now.
    playing: Option<String>,
    opening: Option<Opening>,
    /// The device that failed to open: not tried again until the choice changes.
    failed: Option<String>,
    error: String,
    /// The clean-up the copy has (the main sound's).
    cleanup: Option<CleanupSettings>,
}

impl OutputPanel {
    /// The device the copy should play on; None: off.
    fn wanted(&self) -> Option<&str> {
        self.saved.on.then_some(self.saved.device.as_str())
    }

    /// Opens, changes or closes the output of the copy as the settings
    /// say; the device opens on a thread of its own, never in the UI.
    fn follow(&mut self) {
        if let Some((dev, h)) = self.opening.take_if(|(_, h)| h.is_finished()) {
            let res = h.join().unwrap_or_else(|_| Err("the audio thread stopped".into()));
            if self.wanted() == Some(dev.as_str()) {
                match res.and_then(|out| self.listen.run_on(out)) {
                    Ok(()) => {
                        self.playing = Some(dev);
                        self.error.clear();
                    }
                    Err(e) => {
                        self.error = e;
                        self.failed = Some(dev);
                    }
                }
            }
        }
        if self.opening.is_some() {
            return;
        }
        let want = self.wanted().map(str::to_owned);
        if want == self.playing {
            return;
        }
        if self.playing.take().is_some() {
            self.listen.stop();
        }
        let Some(dev) = want else {
            self.failed = None;
            self.error.clear();
            return;
        };
        if self.failed.as_deref() == Some(dev.as_str()) {
            return;
        }
        self.failed = None;
        let ctl = self.listen.ctl().clone();
        let d = dev.clone();
        match std::thread::Builder::new()
            .name("sound-copy-open".into())
            .spawn(move || rusty_air_sdr_audio::AudioOutput::open_on(&d, true, ctl, 0.5))
        {
            Ok(h) => self.opening = Some((dev, h)),
            Err(e) => {
                self.error = format!("cannot start the audio thread: {e}");
                self.failed = Some(dev);
            }
        }
    }

    /// The controls of the copy, under the main sound output picker.
    fn copy_ui(&mut self, ui: &mut Ui, s: &rusty_air_sdr_engine::Snapshot) {
        if ui
            .checkbox(&mut self.saved.on, "Also play a copy on a second output")
            .on_hover_text(
                "The sound of the tuned channel on one more output, for example a virtual cable (VAC, VB-Cable) \
                 for a decoder program while the speakers keep playing. To send the sound only \
                 to the cable, pick the cable as the Sound output above.",
            )
            .changed()
        {
            self.failed = None;
        }
        if !self.saved.on {
            return;
        }
        // as wide as the main picker's row allows; the phone's More tab is wider
        let w = (ui.available_width() - 16.0).clamp(120.0, 300.0);
        if crate::widgets::sound_output::picker(ui, &mut self.saved.device, Some(w), "copy") {
            self.failed = None;
        }
        ui.horizontal(|ui| {
            ui.weak("Copy volume");
            if ui.add(egui::Slider::new(&mut self.saved.volume, 0.0..=2.0)).changed() {
                self.listen.ctl().set_volume(self.saved.volume);
            }
        });
        super::rec_scope::line(ui, s, super::rec_scope::COPY);
        if self.opening.is_some() {
            ui.weak("Opening the output\u{2026}");
        } else if !self.error.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, format!("The copy does not play: {}", self.error));
        } else {
            let st = self.listen.stats();
            if st.running && (st.dropped > 0 || st.overflow > 0) {
                ui.weak(format!("{}: lost blocks {}, ring full {}", st.device, st.dropped, st.overflow));
            }
        }
    }
}

impl Panel for OutputPanel {
    fn id(&self) -> &'static str {
        "audio_output"
    }
    fn title(&self) -> &str {
        "Copy of the sound"
    }
    fn group(&self) -> PanelGroup {
        PanelGroup::Radio
    }
    fn in_menu(&self) -> bool {
        false
    }
    fn attach(&mut self, engine: &mut EngineHost<'_>) {
        engine.add_tap(self.listen.tap());
    }
    fn tick(&mut self, cx: &mut PanelCtx<'_>) {
        // the copy sounds as the main sound: the mode's clean-up
        let c = &cx.snapshot.cleanup.settings;
        if self.cleanup.as_ref() != Some(c) {
            self.listen.set_cleanup(c.clone());
            self.cleanup = Some(c.clone());
        }
        self.follow();
    }
    fn slot_ui(&mut self, slot: Slot, ui: &mut Ui, cx: &mut PanelCtx<'_>) -> bool {
        if slot != Slot::SoundOutput {
            return false;
        }
        self.copy_ui(ui, cx.snapshot);
        true
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx<'_>) {
        self.copy_ui(ui, cx.snapshot);
    }
    fn save(&self) -> Option<String> {
        serde_json::to_string(&self.saved).ok()
    }
    fn load(&mut self, saved: &str) {
        if let Ok(s) = serde_json::from_str::<OutputSaved>(saved) {
            self.saved = s;
            if !self.saved.volume_set && self.saved.volume <= 0.0 {
                self.saved.volume = 1.0; // an old file: 0 was "not set"
            }
            self.saved.volume_set = true;
            self.listen.ctl().set_volume(self.saved.volume);
        }
    }
}
