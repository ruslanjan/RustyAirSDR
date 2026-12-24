// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The foreground service that keeps the app running while another app is on
//! the screen: the calls to `MainActivity` (`ReceiverService.java`), and the
//! event loop that runs the receivers while the window draws nothing.
//! `crate::away` decides when.

use super::usb::with_env;
use crate::away::{Ask, Service, Work};
use crate::receivers::Shared;
use eframe::UserEvent;
use jni::objects::JValue;
use jni::{jni_sig, jni_str};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::android::EventLoopBuilderExtAndroid as _;
use winit::window::WindowId;

/// The time between two runs of the receivers without the window.
const PERIOD: Duration = Duration::from_millis(100);

/// The service of `MainActivity`.
pub(crate) struct AndroidService;

fn told(what: &str, r: Result<(), String>) {
    if let Err(e) = r {
        log::warn!("{what} the background service: {e}");
    }
}

impl Service for AndroidService {
    fn keep(&mut self, w: &Work) {
        told("starting", with_env(|env, activity| {
            let (title, text) = (env.new_string(w.title())?, env.new_string(&*w.what)?);
            let args = [JValue::Object(&title), JValue::Object(&text), JValue::Bool(w.radio)];
            env.call_method(activity, jni_str!("keepRunning"), jni_sig!("(Ljava/lang/String;Ljava/lang/String;Z)V"), &args)?.v()
        }));
    }

    fn release(&mut self) {
        told("ending", with_env(|env, activity| env.call_method(activity, jni_str!("stopRunning"), jni_sig!("()V"), &[])?.v()));
    }

    fn asked(&mut self) -> Option<Ask> {
        match with_env(|env, activity| env.call_method(activity, jni_str!("takeAsk"), jni_sig!("()I"), &[])?.i()) {
            Ok(1) => Some(Ask::Stop),
            Ok(2) => Some(Ask::Finish),
            _ => None,
        }
    }

    fn finished(&mut self) {
        log::logger().flush();
        told("finishing", with_env(|env, activity| env.call_method(activity, jni_str!("filesClosed"), jni_sig!("()V"), &[])?.v()));
    }
}

/// eframe's window, and the receivers while it draws nothing. After Pause,
/// winit gives the app no frame and ignores its wakes; only a timeout runs it.
struct Loop<'a> {
    window: eframe::EframeWinitApplication<'a>,
    receivers: Shared,
}

impl ApplicationHandler<UserEvent> for Loop<'_> {
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.window.about_to_wait(el);
        if !self.receivers.run_hidden() {
            return;
        }
        let now = Instant::now();
        let next = now + PERIOD;
        if !matches!(el.control_flow(), ControlFlow::WaitUntil(t) if t > now && t < next) {
            el.set_control_flow(ControlFlow::WaitUntil(next));
        }
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        self.window.resumed(el);
    }
    fn suspended(&mut self, el: &ActiveEventLoop) {
        self.window.suspended(el);
    }
    fn exiting(&mut self, el: &ActiveEventLoop) {
        self.window.exiting(el);
    }
    fn memory_warning(&mut self, el: &ActiveEventLoop) {
        self.window.memory_warning(el);
    }
    fn new_events(&mut self, el: &ActiveEventLoop, cause: StartCause) {
        self.window.new_events(el, cause);
    }
    fn user_event(&mut self, el: &ActiveEventLoop, event: UserEvent) {
        self.window.user_event(el, event);
    }
    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.window.window_event(el, id, event);
    }
    fn device_event(&mut self, el: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        self.window.device_event(el, id, event);
    }
}

/// `eframe::run_native` with [`Loop`] around the window.
pub(super) fn run_window(mut native: eframe::NativeOptions, opts: crate::app::Options) -> Result<(), String> {
    let app = native.android_app.take().ok_or("no Android activity")?;
    let el = EventLoop::<UserEvent>::with_user_event().with_android_app(app).build().map_err(|e| e.to_string())?;
    let receivers = Shared::default();
    let r = receivers.clone();
    let window = eframe::create_native("rustyairsdr", native, Box::new(move |cc| Ok(Box::new(r.open(cc, opts)))), &el);
    el.run_app(&mut Loop { window, receivers }).map_err(|e| e.to_string())
}
