// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The sound card (cpal). The stream lives on its own thread `rusty-air-sdr-audio`
//! (a cpal stream is not `Send` on every platform). The device callback
//! takes slices of frames from the ring, plays silence for what the ring
//! does not have, and applies volume and mute.

use super::{AudioCtl, OutputDevice};
use super::ring::{RingReader, RingWriter, ring};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use crossbeam_channel::{RecvTimeoutError, Sender, bounded};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

/// Ring length in seconds of audio.
const RING_SECONDS: f64 = 0.5;

/// How often the output the user chose is looked for while the default one plays in its place.
const LOOK_EVERY: Duration = Duration::from_secs(5);

/// The open device: dropped, it stops the stream and its thread.
pub(crate) struct Device {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Device {
    /// Open the output `want` (an id of [`output_devices`], or a device
    /// name; "" or a device that is gone: the default output); gives the
    /// device and what is open. `gone` becomes true when the device is not
    /// there any more, `back` when `want` is there again while the default
    /// output plays in its place. Waits as long as the driver takes.
    pub(crate) fn open(want: &str, ctl: Arc<AudioCtl>, gone: Arc<AtomicBool>, back: Arc<AtomicBool>) -> Result<(Device, Opened), String> {
        let want = want.to_owned();
        let (ready_tx, ready_rx) = bounded::<Result<Opened, String>>(1);
        let (stop_tx, stop_rx) = bounded::<()>(1);
        let thread = std::thread::Builder::new()
            .name("rusty-air-sdr-audio".into())
            .spawn(move || match build(&want, ctl, gone) {
                Ok((stream, opened)) => {
                    let _watch = opened.fallback.then(|| look_for(want, back));
                    let _ = ready_tx.send(Ok(opened));
                    let _ = stop_rx.recv(); // until the engine drops the Device
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| format!("cannot start the audio thread: {e}"))?;
        match ready_rx.recv() {
            Ok(Ok(opened)) => {
                let dev = Device {
                    stop: Some(stop_tx),
                    thread: Some(thread),
                };
                Ok((dev, opened))
            }
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => Err("the audio thread stopped".into()),
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn device_name(d: &cpal::Device) -> String {
    d.description()
        .map(|d| d.name().to_owned())
        .unwrap_or_default()
}

/// The id kept in the settings: the host and the host's own id of the
/// device (`wasapi:{...}`), or the name when the host gives no id.
fn device_id(d: &cpal::Device) -> String {
    d.id().map(|i| i.to_string()).unwrap_or_else(|_| device_name(d))
}

/// The hosts of this build, the default one first.
fn hosts(default: cpal::HostId) -> Vec<cpal::HostId> {
    let mut v = vec![default];
    v.extend(cpal::available_hosts().into_iter().filter(|h| *h != default));
    v
}

/// The output that Android plays media on, from the kind and the connection of each output; None: not known. cpal gives
/// Android's default as a device of its own that is not in the list. Android plays on what was connected last, else on
/// the speaker, so two connected outputs leave a doubt, and so does a headset for calls only.
#[cfg(any(test, target_os = "android"))]
fn media_output(outputs: &[(cpal::DeviceType, cpal::InterfaceType)]) -> Option<usize> {
    use cpal::{DeviceType as D, InterfaceType as I};
    // a Bluetooth headset is there twice: for music (no kind) and for calls (a headset)
    let bluetooth = |calls| outputs.iter().any(|o| o.1 == I::Bluetooth && (o.0 == D::Headset) == calls);
    if bluetooth(true) && !bluetooth(false) {
        return None; // for calls only: the phone plays media on it or on the speaker
    }
    let connected = |&(kind, by): &(D, I)| match by {
        I::Bluetooth => kind != D::Headset,
        I::Usb | I::Hdmi | I::Line => true,
        _ => matches!(kind, D::Headset | D::Headphones | D::HearingAid),
    };
    let mut plugged = outputs.iter().enumerate().filter(|(_, o)| connected(o)).map(|(i, _)| i);
    match (plugged.next(), plugged.next()) {
        (None, _) => outputs.iter().position(|o| *o == (D::Speaker, I::BuiltIn)),
        (one, None) => one,
        _ => None,
    }
}

/// The id of the default output of the system.
#[cfg(not(target_os = "android"))]
fn default_id(host: &cpal::Host) -> Option<String> {
    host.default_output_device().map(|d| device_id(&d))
}

#[cfg(target_os = "android")]
fn default_id(host: &cpal::Host) -> Option<String> {
    let devs: Vec<_> = host.output_devices().ok()?.collect();
    let kinds: Vec<_> = devs.iter().map(|d| d.description().map(|d| (d.device_type(), d.interface_type())).unwrap_or_default()).collect();
    media_output(&kinds).map(|i| device_id(&devs[i]))
}

/// The sound outputs of every host API that this build has (Windows:
/// WASAPI; Linux: ALSA; macOS: CoreAudio; Android: AAudio), the default
/// output of the default host first. Never fails: a host that cannot list
/// its devices adds none.
pub fn output_devices() -> Vec<OutputDevice> {
    let default_host = cpal::default_host();
    let default_id = default_id(&default_host);
    let mut v: Vec<OutputDevice> = Vec::new();
    for hid in hosts(default_host.id()) {
        let Ok(host) = cpal::host_from_id(hid) else {
            continue;
        };
        let Ok(devs) = host.output_devices() else {
            continue;
        };
        for d in devs {
            let name = device_name(&d);
            if name.is_empty() {
                continue;
            }
            let id = device_id(&d);
            if v.iter().any(|o| o.id == id) {
                continue;
            }
            v.push(OutputDevice {
                default: default_id.as_deref() == Some(id.as_str()),
                id,
                name,
                host: hid.name().to_owned(),
            });
        }
    }
    // the default first, the order of the hosts kept
    v.sort_by_key(|d| !d.default);
    v
}

/// The device `want`: by its id, then by its name on any host (an id from
/// another computer, or a name typed by hand); None when it is gone.
fn find(want: &str) -> Option<cpal::Device> {
    if want.is_empty() {
        return None;
    }
    if let Ok(id) = want.parse::<cpal::DeviceId>()
        && let Ok(host) = cpal::host_from_id(id.host())
        && let Some(d) = host.device_by_id(&id)
    {
        return Some(d);
    }
    hosts(cpal::default_host().id()).into_iter().find_map(|hid| {
        let host = cpal::host_from_id(hid).ok()?;
        let mut devs = host.output_devices().ok()?;
        devs.find(|d| device_id(d) == want || device_name(d) == want)
    })
}

/// Looks for the output `want`, on a thread of its own because listing the outputs can take long, and sets `back` once
/// it is there and answers. It ends when the sender this gives is dropped.
fn look_for(want: String, back: Arc<AtomicBool>) -> Sender<()> {
    let (tx, rx) = bounded::<()>(0);
    let look = move || {
        while rx.recv_timeout(LOOK_EVERY) == Err(RecvTimeoutError::Timeout) {
            if find(&want).is_some_and(|d| d.default_output_config().is_ok()) {
                back.store(true, Ordering::Relaxed);
                return;
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("rusty-air-sdr-audio-look".into()).spawn(look) {
        log::warn!("audio: cannot look for the chosen output: {e}");
    }
    tx
}

/// What [`Device::open`] opened.
pub(crate) struct Opened {
    pub rate: u32,
    pub ring: RingWriter,
    /// The default output, because the chosen one is not there.
    pub fallback: bool,
}

fn build(want: &str, ctl: Arc<AudioCtl>, gone: Arc<AtomicBool>) -> Result<(cpal::Stream, Opened), String> {
    let found = find(want);
    let fallback = found.is_none() && !want.is_empty();
    let dev = match found {
        Some(d) => d,
        None => {
            if fallback {
                log::warn!("audio: the output {want} is not there, playing on the default output");
            }
            cpal::default_host()
                .default_output_device()
                .ok_or("no audio output device")?
        }
    };
    let sup = dev
        .default_output_config()
        .map_err(|e| format!("audio device: {e}"))?;
    let config = sup.config();
    let rate = config.sample_rate;
    let channels = config.channels.max(1) as usize;
    let (tx, rx) = ring(((rate as f64 * RING_SECONDS) as usize).max(1024));
    let stream = match sup.sample_format() {
        SampleFormat::F32 => stream::<f32>(&dev, config, channels, rx, ctl, gone),
        SampleFormat::I16 => stream::<i16>(&dev, config, channels, rx, ctl, gone),
        SampleFormat::U16 => stream::<u16>(&dev, config, channels, rx, ctl, gone),
        SampleFormat::I32 => stream::<i32>(&dev, config, channels, rx, ctl, gone),
        f => return Err(format!("audio sample format {f:?} is not supported")),
    }?;
    stream.play().map_err(|e| format!("audio play: {e}"))?;
    Ok((stream, Opened { rate, ring: tx, fallback }))
}

/// True when the stream must be opened again: its device is gone, or (Windows) the default output is another one now.
/// After the other errors the stream plays on; a failed thread priority on Windows can come as a `BackendError`.
fn lost(e: cpal::ErrorKind) -> bool {
    use cpal::ErrorKind as K;
    matches!(e, K::DeviceNotAvailable | K::StreamInvalidated | K::HostUnavailable)
}

/// A mix or a resampled peak can exceed full scale. Keep its headroom
/// until after the volume control and any stereo-to-mono conversion.
fn output_sample(v: f32, gain: f32) -> f32 {
    if v.is_finite() {
        (v * gain).clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

fn stream<T: SizedSample + FromSample<f32>>(
    dev: &cpal::Device,
    config: cpal::StreamConfig,
    channels: usize,
    mut rx: RingReader,
    ctl: Arc<AudioCtl>,
    gone: Arc<AtomicBool>,
) -> Result<cpal::Stream, String> {
    dev.build_output_stream::<T, _, _>(
        config,
        move |data: &mut [T], _| {
            let g = ctl.gain();
            let mut out = data.chunks_mut(channels);
            for ([l, r], frame) in rx.take(out.len()).zip(&mut out) {
                for (i, s) in frame.iter_mut().enumerate() {
                    let v = match (channels, i) {
                        (1, _) => 0.5 * (l + r),
                        (_, 0) => l,
                        (_, 1) => r,
                        _ => 0.0,
                    };
                    *s = T::from_sample(output_sample(v, g));
                }
            }
            // underrun: silence
            for s in out.flatten() {
                *s = T::from_sample(0.0f32);
            }
        },
        move |e| {
            log::warn!("audio stream: {e}");
            if lost(e.kind()) {
                gone.store(true, Ordering::Relaxed);
            }
        },
        None,
    )
    .map_err(|e| format!("audio stream: {e}"))
}

#[cfg(test)]
mod tests {
    use super::{lost, media_output, output_sample};
    use cpal::{DeviceType as D, InterfaceType as I};

    #[test]
    fn output_limits_peaks_after_volume() {
        assert_eq!(output_sample(1.5, 0.5), 0.75);
        assert_eq!(output_sample(-1.5, 0.5), -0.75);
        assert_eq!(output_sample(1.5, 1.0), 1.0);
        assert_eq!(output_sample(-1.5, 1.0), -1.0);
        assert_eq!(output_sample(f32::NAN, 1.0), 0.0);
    }

    #[test]
    fn only_an_output_that_is_gone_opens_again() {
        use cpal::ErrorKind as K;
        for k in [K::DeviceNotAvailable, K::StreamInvalidated, K::HostUnavailable] {
            assert!(lost(k), "{k:?}");
        }
        // the sound goes on after these
        for k in [K::Xrun, K::RealtimeDenied, K::DeviceChanged, K::DeviceBusy, K::BackendError] {
            assert!(!lost(k), "{k:?}");
        }
    }

    #[test]
    fn the_output_of_android_is_the_connected_one_or_the_speaker() {
        let (ear, speaker) = ((D::Earpiece, I::BuiltIn), (D::Speaker, I::BuiltIn));
        let (music, calls) = ((D::Unknown, I::Bluetooth), (D::Headset, I::Bluetooth));
        let (usb, wired, phone) = ((D::Headset, I::Usb), (D::Headphones, I::Unknown), (D::Unknown, I::Unknown));
        for (outputs, want) in [
            (vec![ear, speaker, phone], Some(1)),
            (vec![speaker, calls, music], Some(2)),
            // music on a headset for calls only: the phone decides
            (vec![speaker, calls], None),
            (vec![ear, speaker, usb], Some(2)),
            (vec![wired, speaker], Some(0)),
            (vec![speaker, usb, music], None),
            (vec![ear], None),
            (vec![], None),
        ] {
            assert_eq!(media_output(&outputs), want, "{outputs:?}");
        }
    }
}
