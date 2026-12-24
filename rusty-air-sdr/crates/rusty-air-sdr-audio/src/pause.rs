// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Finds the times in which the app did not run at all: Android stops the
//! process of an app that is not on the screen, and a computer can sleep.
//! Nothing is recorded in such a time, and no part of the app sees it happen.
//! A recorder's writer thread waits at most some milliseconds for the next
//! block, so a wait of a second or more was a pause.

use crossbeam_channel::{Receiver, RecvTimeoutError};
use std::time::Duration;

/// The shortest pause that is told, seconds.
const LEAST: f64 = 1.0;

/// A clock that goes on while the app is paused.
pub(crate) type Clock = fn() -> Duration;

/// The time since the start of the machine, with the time it slept.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) fn now() -> Duration {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Boottime);
    Duration::new(t.tv_sec.max(0) as u64, t.tv_nsec.max(0) as u32)
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub(crate) fn now() -> Duration {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed()
}

/// `rx.recv_timeout(wait)`, and the seconds that the app was paused in it (0: it was not).
pub(crate) fn recv<T>(rx: &Receiver<T>, wait: Duration, clock: Clock) -> (Result<T, RecvTimeoutError>, f64) {
    let t0 = clock();
    let r = rx.recv_timeout(wait);
    let over = clock().saturating_sub(t0).saturating_sub(wait).as_secs_f64();
    (r, if over >= LEAST { over } else { 0.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_wait_was_a_pause() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let wait = Duration::from_millis(5);
        assert_eq!(recv::<u8>(&rx, wait, now).1, 0.0);
        tx.send(7u8).unwrap();
        // each look at this clock is 49 s later
        fn jumps() -> Duration {
            use std::sync::atomic::{AtomicU64, Ordering};
            static T: AtomicU64 = AtomicU64::new(0);
            Duration::from_secs(T.fetch_add(49, Ordering::Relaxed))
        }
        let (got, paused) = recv(&rx, wait, jumps);
        assert_eq!(got, Ok(7));
        assert!((paused - 48.995).abs() < 1e-9, "{paused}");
    }
}
