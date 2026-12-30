// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Replay a completed call on the receiver's output. Only the live speaker is
//! muted for the duration. The decoder and recording taps keep running.

use super::{Call, CallsPanel, desk::Clip};
use crate::widgets::phone_bar::small_button;
use rusty_air_sdr_audio::{AudioOutput, OutputCtl, StereoRateChanger};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct Replay {
    shown: bool,
    request: Option<(u64, Clip)>,
    playing: Option<Playing>,
    error: Option<String>,
}

struct Playing {
    id: u64,
    device: String,
    ctl: Arc<OutputCtl>,
    done: Receiver<Result<(), String>>,
}

impl Drop for Playing {
    fn drop(&mut self) {
        // Silence already queued samples immediately, including when switching calls.
        self.ctl.set_muted(true);
    }
}

impl Replay {
    pub(crate) fn active(&self) -> bool {
        self.playing.is_some()
    }

    pub(crate) fn stop(&mut self) {
        self.request = None;
        self.playing = None;
    }

    fn start(&mut self, id: u64, clip: Clip, device: &str, volume: f32) {
        self.stop();
        self.error = None;
        let ctl = OutputCtl::new();
        ctl.set_volume(volume);
        let output = device.to_owned();
        let control = ctl.clone();
        let (tx, done) = sync_channel(1);
        let worker = std::thread::Builder::new().name("call-replay".into()).spawn(move || {
            let _ = tx.send(play(&clip, &output, control));
        });
        match worker {
            Ok(_) => self.playing = Some(Playing { id, device: device.to_owned(), ctl, done }),
            Err(e) => self.error = Some(format!("Could not start playback. {e}")),
        }
    }

    /// Called after drawing the window, including while the radio is stopped.
    pub(crate) fn update(&mut self, ctx: &egui::Context, device: &str, volume: f32, muted: bool) {
        if !std::mem::take(&mut self.shown) {
            self.stop();
            return;
        }
        if muted || volume <= 0.0 {
            if self.request.is_some() {
                self.error = Some("No sound. Select this receiver for sound, turn off Mute and raise the volume.".into());
                ctx.request_repaint();
            }
            self.stop();
            return;
        }
        if let Some((id, clip)) = self.request.take() {
            self.start(id, clip, device, volume);
            ctx.request_repaint();
        }
        if let Some(p) = &self.playing {
            p.ctl.set_volume(volume);
            if p.device != device {
                self.stop();
            } else {
                let result = match p.done.try_recv() {
                    Err(TryRecvError::Empty) => {
                        ctx.request_repaint_after(Duration::from_millis(40));
                        return;
                    }
                    Err(TryRecvError::Disconnected) => Err("Playback stopped unexpectedly".to_owned()),
                    Ok(result) => result,
                };
                self.stop();
                if let Err(e) = result {
                    self.error = Some(format!("Could not play the call. {e}. Check the sound output."));
                }
            }
            ctx.request_repaint();
        }
    }
}

impl CallsPanel {
    pub(super) fn clip(&self, c: &Call) -> Option<Clip> {
        if c.active || c.encrypted || c.elsewhere() || c.wide_freq_hz.is_some() {
            return None;
        }
        self.desk.as_ref()?.lock().tapes.get(&c.id)?.clip.clone()
    }

    pub(super) fn play_button(&mut self, ui: &mut egui::Ui, id: u64, clip: Clip) {
        let playing = self.replay.playing.as_ref().is_some_and(|p| p.id == id);
        let (label, tip) = if playing {
            ("Stop", "Stop replay and return to live sound")
        } else {
            ("Play", "Replay the buffered audio. Live reception and recording continue.")
        };
        if small_button(ui, label).on_hover_text(tip).clicked() {
            if playing {
                self.replay.stop();
            } else {
                self.selected = Some(id);
                self.replay.request = Some((id, clip));
            }
        }
    }

    pub(super) fn replay_status(&mut self, ui: &mut egui::Ui) {
        self.replay.shown = true;
        if let Some(p) = &self.replay.playing {
            let Some(c) = self.find(p.id).filter(|c| self.in_view(c) && !c.active && !c.encrypted) else {
                self.replay.stop();
                return;
            };
            let name = c.name();
            ui.horizontal_wrapped(|ui| {
                if small_button(ui, "Stop replay").clicked() {
                    self.replay.stop();
                }
                ui.strong(format!("Replaying {name}"));
            });
        }
        if let Some(e) = self.replay.error.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ui.visuals().error_fg_color, e);
                if small_button(ui, "Close").clicked() {
                    self.replay.error = None;
                }
            });
        }
    }
}

fn play(clip: &Clip, device: &str, ctl: Arc<OutputCtl>) -> Result<(), String> {
    let mut out = AudioOutput::open(device, ctl.clone(), 0.2)?;
    let mut progress = Instant::now();
    let wait = |progress: Instant| {
        if progress.elapsed() > Duration::from_secs(2) {
            return Err("The audio device stopped responding".to_owned());
        }
        std::thread::sleep(Duration::from_millis(5));
        Ok(())
    };
    render(clip, out.rate(), |mut frames| {
        while !frames.is_empty() && !ctl.muted() {
            let n = out.push(frames);
            if n == 0 {
                wait(progress)?;
            } else {
                progress = Instant::now();
                frames = &frames[n..];
            }
        }
        Ok(!ctl.muted())
    })?;
    while out.queued() > 0 && !ctl.muted() {
        wait(progress)?;
    }
    Ok(())
}

/// Resample in small pieces so Stop never has to wait for a long call.
fn render(clip: &Clip, rate: u32, mut write: impl FnMut(&[[f32; 2]]) -> Result<bool, String>) -> Result<(), String> {
    let mut resample = StereoRateChanger::new(clip.rate, rate);
    let (mut stereo, mut frames) = (Vec::new(), Vec::new());
    for chunk in clip.words().chunks(512) {
        stereo.clear();
        stereo.extend(chunk.iter().flat_map(|&s| [f32::from(s) / 32768.0; 2]));
        frames.clear();
        resample.run(&stereo, &mut frames);
        if !write(&frames)? {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_keeps_the_voice_rate_and_can_stop_mid_clip() {
        let clip = Clip { rate: 8000, pcm: Arc::new(vec![-8192; 8000]) };
        let mut samples = Vec::new();
        render(&clip, 48000, |frames| {
            samples.extend_from_slice(frames);
            Ok(true)
        }).unwrap();
        assert!(samples.len().abs_diff(48000) <= 1);
        assert!(samples[7..].iter().all(|s| *s == [-0.25; 2]));
        let mut blocks = 0;
        render(&clip, 44100, |_| {
            blocks += 1;
            Ok(false)
        }).unwrap();
        assert_eq!(blocks, 1);
    }

    #[test]
    fn live_output_returns_on_completion_failure_or_leaving_calls() {
        let ctx = egui::Context::default();
        for result in [Some(Ok(())), Some(Err("device".to_owned())), None] {
            let ctl = OutputCtl::new();
            let (tx, done) = sync_channel(1);
            let mut replay = Replay {
                playing: Some(Playing { id: 1, device: String::new(), ctl: ctl.clone(), done }),
                shown: true,
                ..Default::default()
            };
            replay.update(&ctx, "", 0.3, false);
            assert!(replay.active() && ctl.gain() == 0.3);
            let failed = matches!(result, Some(Err(_)));
            if let Some(result) = result {
                tx.send(result).unwrap();
                replay.shown = true;
            }
            replay.update(&ctx, "", 0.3, false);
            assert!(!replay.active() && ctl.muted());
            assert_eq!(replay.error.is_some(), failed);
        }
    }
}
