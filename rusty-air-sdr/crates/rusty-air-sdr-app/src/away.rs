// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The app while another app is on the screen (Android). Android stops the
//! process of such an app after some seconds, unless a foreground service
//! with a notification runs. [`Away`] asks for that service only while a
//! receiver receives, records or sends, and does what its notification asks
//! (`android::service` is the Java side). The window draws nothing then, so
//! [`Away::due`] tells the event loop to run the receivers without it.

use std::time::{Duration, Instant};

/// The window drew nothing for this long: the receivers run without it.
const NO_FRAME: Duration = Duration::from_millis(250);
/// The service is told again after this time (Android can refuse its start
/// once), and a new text waits for it.
const TELL_AGAIN: Duration = Duration::from_secs(1);
/// The service ends this long after the last work: a sweep of the HackRF
/// stops the receiver and starts it again, and that is not an end.
const LINGER: Duration = Duration::from_secs(2);

/// What the receivers do, for the notification.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Work {
    pub receiving: bool,
    /// Each receiver of `receiving` still opens its radio, and can fail.
    pub starting: bool,
    /// Each receiver of `receiving` lost its radio or did not get it, and tries again.
    pub waiting: bool,
    pub recording: bool,
    /// A transmission that the user started runs, or waits for its next slot.
    pub transmitting: bool,
    /// The samples come from a radio on USB or on the network, or go there.
    pub radio: bool,
    /// The mode and the frequency, or "Sweep".
    pub what: String,
}

impl Work {
    pub fn any(&self) -> bool {
        self.receiving || self.recording || self.transmitting
    }

    /// The first line of the notification.
    pub fn title(&self) -> &'static str {
        if self.transmitting {
            return "Transmitting";
        }
        if self.receiving && self.waiting {
            return "Waiting for the radio";
        }
        match (self.receiving, self.recording) {
            (true, true) => "Receiving and recording",
            (false, true) => "Recording",
            (true, false) if self.starting => "Starting",
            _ => "Receiving",
        }
    }

    /// The same but for the text: that changes many times per second while the user tunes.
    fn same_kind(&self, o: &Work) -> bool {
        self.title() == o.title() && self.radio == o.radio
    }
}

/// What Android asks of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// The Stop button of the notification.
    Stop,
    /// The user swiped the app away: the process ends when the files are closed.
    Finish,
}

/// The receivers of the app.
pub trait Workers {
    fn work(&self) -> Work;
    /// Stop the transmissions, the recordings, the sweeps and the receivers.
    fn stop_all(&mut self);
    /// The process ends: close every file.
    fn finish(&mut self);
}

/// The service.
pub trait Service {
    fn keep(&mut self, w: &Work);
    fn release(&mut self);
    fn asked(&mut self) -> Option<Ask>;
    /// The files are closed.
    fn finished(&mut self);
}

#[derive(Default)]
pub struct Away {
    frame: Option<Instant>,
    /// What the service was told, and when. None: it does not run.
    told: Option<(Work, Instant)>,
    /// When there was work last.
    worked: Option<Instant>,
}

impl Away {
    /// The window drew a frame.
    pub fn frame(&mut self, now: Instant) {
        self.frame = Some(now);
    }

    /// The receivers must run now without the window.
    pub fn due(&self, now: Instant) -> bool {
        self.busy() && self.frame.is_some_and(|t| now.saturating_duration_since(t) >= NO_FRAME)
    }

    /// The service runs, so the event loop must look again soon.
    pub fn busy(&self) -> bool {
        self.told.is_some()
    }

    /// After each run of the receivers, with and without the window.
    pub fn step(&mut self, now: Instant, workers: &mut dyn Workers, service: &mut dyn Service) {
        if self.busy() {
            match service.asked() {
                Some(Ask::Stop) => workers.stop_all(),
                Some(Ask::Finish) => {
                    workers.finish();
                    service.finished();
                    return;
                }
                None => {}
            }
        }
        let w = workers.work();
        if w.any() {
            self.worked = Some(now);
            if self.told.as_ref().is_none_or(|(old, at)| !old.same_kind(&w) || now.saturating_duration_since(*at) >= TELL_AGAIN) {
                service.keep(&w);
                self.told = Some((w, now));
            }
        } else if self.busy() && self.worked.is_none_or(|t| now.saturating_duration_since(t) >= LINGER) {
            service.release();
            self.told = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        work: Work,
        ask: Option<Ask>,
        log: Vec<String>,
    }
    struct W<'a>(&'a mut Work, Vec<String>);
    impl Workers for W<'_> {
        fn work(&self) -> Work {
            self.0.clone()
        }
        fn stop_all(&mut self) {
            *self.0 = Work::default();
            self.1.push("stop".into());
        }
        fn finish(&mut self) {
            self.1.push("finish".into());
        }
    }
    struct S<'a>(&'a mut Option<Ask>, Vec<String>);
    impl Service for S<'_> {
        fn keep(&mut self, w: &Work) {
            self.1.push(w.title().into());
        }
        fn release(&mut self) {
            self.1.push("release".into());
        }
        fn asked(&mut self) -> Option<Ask> {
            self.0.take()
        }
        fn finished(&mut self) {
            self.1.push("finished".into());
        }
    }

    impl Fake {
        fn step(&mut self, a: &mut Away, now: Instant) {
            let (mut w, mut s) = (W(&mut self.work, Vec::new()), S(&mut self.ask, Vec::new()));
            a.step(now, &mut w, &mut s);
            let (w, s) = (w.1, s.1);
            self.log.extend(w);
            self.log.extend(s);
        }
        fn take(&mut self) -> Vec<String> {
            std::mem::take(&mut self.log)
        }
    }

    #[test]
    fn the_service_runs_only_while_there_is_work() {
        let (mut a, mut f) = (Away::default(), Fake::default());
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        a.frame(t);
        f.step(&mut a, t);
        assert!(f.take().is_empty() && !a.due(at(10_000)), "a stopped app rests");
        f.work = Work { receiving: true, starting: true, ..Work::default() };
        f.step(&mut a, at(5));
        assert_eq!(f.take(), ["Starting"], "the radio can fail to open");
        (f.work.starting, f.work.waiting) = (false, true);
        f.step(&mut a, at(7));
        assert_eq!(f.take(), ["Waiting for the radio"], "nothing answered, the engine tries again");
        f.work.waiting = false;
        f.step(&mut a, at(10));
        f.step(&mut a, at(20));
        f.work.what = "NFM  145.500 MHz".into();
        f.step(&mut a, at(30));
        assert_eq!(f.take(), ["Receiving"], "told once, a new frequency waits");
        // the window draws, then the user leaves
        assert!(!a.due(at(200)) && a.due(at(260)));
        f.work.recording = true;
        f.step(&mut a, at(300));
        f.step(&mut a, at(1400));
        assert_eq!(f.take(), ["Receiving and recording"; 2], "a change at once, and again after a second");
        f.work.transmitting = true;
        f.step(&mut a, at(1410));
        assert_eq!(f.take(), ["Transmitting"]);
        // a short stop is not the end
        f.work = Work::default();
        f.step(&mut a, at(2000));
        assert!(f.take().is_empty() && a.due(at(2000)));
        f.step(&mut a, at(3420));
        assert_eq!(f.take(), ["release"]);
        assert!(!a.busy());
    }

    #[test]
    fn the_notification_stops_and_a_swipe_closes_the_files() {
        let (mut a, mut f) = (Away::default(), Fake::default());
        let t = Instant::now();
        f.work.recording = true;
        f.step(&mut a, t);
        f.ask = Some(Ask::Stop);
        f.step(&mut a, t);
        assert_eq!(f.take(), ["Recording", "stop"]);
        f.work.receiving = true;
        f.step(&mut a, t);
        f.ask = Some(Ask::Finish);
        f.step(&mut a, t);
        assert_eq!(f.take(), ["Receiving", "finish", "finished"]);
    }
}
