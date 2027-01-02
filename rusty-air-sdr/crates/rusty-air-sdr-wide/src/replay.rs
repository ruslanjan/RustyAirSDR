// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Admission for a replayable source. No samples are copied while waiting.

use super::*;

impl WideTap {
    pub(super) fn available(&self, requested: usize, starting: bool) -> usize {
        let c = &self.counters;
        // A dead worker cannot free slots. Never park playback on it.
        if c.closed.load(Ordering::Acquire) || self.max_samples == 0 {
            return requested;
        }
        let active = c.channels.load(Ordering::Relaxed) != 0 || c.auto.load(Ordering::Relaxed);
        let n = if active { requested.min(self.max_samples) } else { requested };
        let queued = c.queued_samples.load(Ordering::Acquire);
        // Even an EOF read needs one free slot for the final flush.
        let slots = 1 + usize::from(starting);
        if self.tx.len() + slots > self.tx.capacity().unwrap_or(usize::MAX)
            || (active && queued > self.max_samples - n)
        {
            c.replay_waits.fetch_add(1, Ordering::Relaxed);
            return 0;
        }
        n
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.counters.closed.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_accounts_for_reset_flush_and_sample_budget() {
        let (tap, rx, c) = WideTap::with_queue(WideConfig { queue_blocks: 2, queue_samples: 512 });
        assert_eq!(tap.replay_limit(1024, true), 512);
        assert!(tap.push(Msg::Started));
        assert_eq!(tap.replay_limit(512, true), 0);
        assert_eq!(tap.replay_limit(512, false), 512);
        c.queued_samples.store(12, Ordering::Relaxed);
        assert_eq!(tap.replay_limit(501, false), 0);
        assert_eq!(tap.replay_limit(500, false), 500);
        assert!(tap.push(Msg::End));
        assert_eq!(tap.replay_limit(500, false), 0);
        assert!(matches!(rx.recv().unwrap(), Msg::Started));
        assert!(matches!(rx.recv().unwrap(), Msg::End));
        assert_eq!(c.replay_waits.load(Ordering::Relaxed), 3);
        assert_eq!(c.dropped_blocks.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_stopped_worker_cannot_park_a_file() {
        let wide = Wide::spawn(WideConfig::default());
        let tap = wide.tap();
        drop(wide);
        tap.counters.auto.store(true, Ordering::Relaxed);
        tap.counters.queued_samples.store(tap.max_samples, Ordering::Relaxed);
        assert_eq!(tap.replay_limit(4096, false), 4096);
    }
}
