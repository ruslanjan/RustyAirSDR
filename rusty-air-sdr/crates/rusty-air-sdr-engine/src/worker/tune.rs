// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tuning by hand. A drag on the screen asks for a new centre many times a second, and each tune of a radio takes
//! time (about 95 ms for an RTL-SDR Blog V4) and starts the spectrum again: with one tune after the other the
//! waterfall stood still until the drag ended.
//!
//! * The next centre waits until the last one gave a frame of the spectrum (at most [`FRAME_WAIT`]); only the newest
//!   one waits, with the offset that came after it. The last centre of a drag is thus always applied.
//! * Between the starts of two tunes are one and a half times the time that a tune takes ([`period`]): a radio that is
//!   tuned without a pause gives more holes than sound, and a slow one hardly any rows.
//! * A source that can (`Source::start_tune`) tunes while the engine reads on. The samples keep the old centre until
//!   the tune ends; then the centre, the offset and the filters change together, before the next sample.
//! * The channel (moves.rs) and the sound (bridge.rs) go on over a tune that leaves it on its frequency.
//! * The hidden tune beside the DC spike (dc.rs) waits until the channel rests ([`moves::REST`]).
//!
//! The commands of the taps (scanner, sweep, trunking) and of the receivers do not come here: they tune at once and
//! wait for the end of it, as they count the frames after it.

use super::*;

/// A centre waits at most this long for a frame of the last one (a slow source with a long FFT gives none in time).
const FRAME_WAIT: Duration = Duration::from_millis(300);
/// One chance to retune per frame of the normal 30 Hz display.
const DRAG_PERIOD: Duration = Duration::from_nanos(1_000_000_000 / 30);
/// The time from the start of a tune by hand that took `took` to the start of the next one.
fn period(took: Duration) -> Duration {
    // The frame gate still waits for a picture of settled samples between changes.
    took.mul_f64(1.5).clamp(DRAG_PERIOD, Duration::from_millis(250))
}

/// The first samples after a tune that the source waited for can be of the time before its end: they give no picture.
const SETTLE_S: f64 = 0.01;
/// No tune takes this long: the user is told that the radio does not answer. The engine still waits for the end of the
/// tune (a phone can freeze the app in the middle of one), and the source gives samples again then.
const TUNE_MAX: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 10 });
const NO_ANSWER: &str = "tune: the radio does not answer";

/// A centre that the user asked for, and the offset that came after it.
struct Want {
    center: Hz,
    offset: Option<Hz>,
}

/// The tune that the source does now.
enum Going {
    Center(Want),
    /// Tune beside the DC spike: the new shift, and the centre that stays.
    Beside(Hz, Hz),
}

#[derive(Default)]
pub(crate) struct HandTune {
    waits: Option<Want>,
    going: Option<Going>,
    began: Option<Instant>,
    /// The tune that runs is late, and the user was told.
    late: bool,
    /// `spec_seq` at the last tune and its time: no frame came since while the number is the same.
    tuned: Option<(u64, Instant)>,
    /// Short transform for a queued drag. Its plan is reusable, its samples are not.
    preview: Option<Spectrum>,
    preview_samples: usize,
    /// When the last spectrum frame was made.
    frame_at: Option<Instant>,
    /// Not before this time does the next tune start ([`period`]).
    next: Option<Instant>,
    /// The centre that the user asked for last.
    asked: Option<Hz>,
    /// The last tuning came from the user, not from a tap or the start of the source.
    pub by_hand: bool,
    /// Samples that still give no picture (`SETTLE_S`).
    settle: usize,
}

impl HandTune {
    fn retuned(&mut self, seq: u64) {
        self.tuned = Some((seq, Instant::now()));
        self.preview_samples = 0;
        if let Some(preview) = &mut self.preview {
            preview.reset();
        }
    }

    /// A 65,536 point FFT takes 72 ms of input at 912 kS/s. When another centre is already
    /// waiting, give the display one shorter exposure instead of holding up the radio. The
    /// normal FFT receives all the same samples and always wins once complete.
    pub(super) fn drag_frame(&mut self, full: &Spectrum, seq: u64, samples: &[Complex32]) -> Option<(Vec<f32>, f64)> {
        let rate = full.sample_rate();
        if self.tuned?.0 != seq || full.size() as f64 <= rate * DRAG_PERIOD.as_secs_f64() {
            return None;
        }
        // 5-10 ms of settled samples (8192 at 912 kS/s). Leave time to
        // drain the radio's old USB transfers and discard the mixed one.
        let size = ((rate * 0.005) as usize).clamp(256, 16_384).next_power_of_two();
        if size >= full.size() {
            return None;
        }
        if self.preview.as_ref().is_none_or(|p| p.sample_rate() != rate) {
            self.preview = Some(Spectrum::new(size, rate, (rate / size as f64) as f32));
            self.preview_samples = 0;
        }
        let preview = self.preview.as_mut()?;
        // Keep the first settled window even if the next mouse event
        // arrives a block later. A single tune still only publishes the
        // full FFT. Never reprocess the rest of the samples for preview.
        let take = (size - self.preview_samples).min(samples.len());
        preview.push(&samples[..take]);
        self.preview_samples += take;
        self.waits.as_ref()?;
        let bins = preview.take()?;
        // Keep the waterfall's frequency grid fixed. Each measured bin lands at exactly
        // its original frequency. Don't interpolate the high edge back round to the low one.
        let stride = full.size() / size;
        let mut frame = Vec::with_capacity(full.size());
        for (i, &a) in bins.iter().enumerate() {
            let b = bins.get(i + 1).copied().unwrap_or(a);
            let step = (b - a) / stride as f32;
            frame.extend((0..stride).map(|j| a + step * j as f32));
        }
        Some((frame, preview.rbw_hz()))
    }

    /// A spectrum frame was made.
    pub fn frame(&mut self) {
        self.frame_at = Some(Instant::now());
    }

    /// How many of the next `n` samples give no picture.
    pub fn unsettled(&mut self, n: usize) -> usize {
        let k = self.settle.min(n);
        self.settle -= k;
        k
    }

    /// Seconds from the last frame to the first sample of the next one. The samples of a tune that give no picture are
    /// time of the frame rate too: without them each tune cost a third of a frame.
    fn since_frame(&self, rate: f64) -> f64 {
        self.frame_at.map_or(f64::INFINITY, |t| t.elapsed().as_secs_f64() + self.settle as f64 / rate.max(1.0))
    }

    /// True while a centre of the user waits or is tuned.
    pub fn moves(&self) -> bool {
        self.waits.is_some() || matches!(self.going, Some(Going::Center(_)))
    }

    /// True while the DC plan must not move the radio.
    pub fn holds_dc(&self) -> bool {
        self.going.is_some() || self.waits.is_some()
    }

    /// `Snapshot::center_done`.
    pub fn done(&self) -> Option<Hz> {
        self.asked.filter(|_| !self.moves())
    }
}

impl Worker {
    /// A command of the user (the queue of the handle).
    pub(super) fn user_command(&mut self, c: Command) -> Flow {
        if let Command::SetCenter(f) | Command::SetTuning { center: f, .. } = c {
            self.hand.asked = Some(f);
        }
        match c {
            Command::SetCenter(f) if f.is_finite() && self.source.is_some() => {
                let offset = self.hand.waits.take().and_then(|w| w.offset);
                self.want(Want { center: f, offset });
            }
            Command::SetTuning { center, offset } if center.is_finite() && offset.is_finite() && self.source.is_some() => {
                self.want(Want { center, offset: Some(offset) });
            }
            Command::SetOffset(o) if o.is_finite() => {
                self.dirty = true;
                self.search.hand_tune();
                self.hand.by_hand = true;
                match (&mut self.hand.waits, &mut self.hand.going) {
                    (Some(w), _) | (None, Some(Going::Center(w))) => w.offset = Some(o),
                    _ => self.hand_offset(o),
                }
            }
            // these tune the radio too, or open it again
            Command::SetMode(_) | Command::SetRadioSettings(_) | Command::SetDcMode(_) | Command::SetDcRemoval(_) | Command::SetPpm(_) | Command::SetSampleRate(_) => {
                self.finish_tune();
                return self.handle(c);
            }
            c => return self.handle(c),
        }
        Flow::Go
    }

    fn want(&mut self, w: Want) {
        self.dirty = true;
        self.search.hand_tune();
        self.hand.waits = Some(w);
        self.hand_tune();
    }

    /// Each turn of the loop: take the end of the tune that runs, and start the one that waits.
    pub(super) fn hand_tune(&mut self) {
        if self.hand.going.is_some() {
            let Some(r) = self.source.as_mut().and_then(|s| s.poll_tune()) else { return self.tune_late() };
            self.tune_ended(r);
        }
        let no_frame = |(seq, at): (u64, Instant)| seq == self.spec_seq && at.elapsed() < FRAME_WAIT;
        let early = self.hand.next.is_some_and(|t| Instant::now() < t);
        if self.source.is_none() || early || self.hand.tuned.is_some_and(no_frame) {
            return;
        }
        let Some(w) = self.hand.waits.take() else { return };
        self.hand.by_hand = true;
        self.center = Some(w.center); // the next open tunes there when this source is lost meanwhile
        self.begin(self.beside.shift, w.center, Going::Center(w));
    }

    /// Tune beside the DC spike by `shift`; the centre stays (dc.rs).
    pub(super) fn begin_beside(&mut self, shift: Hz, center: Hz) {
        self.begin(shift, center, Going::Beside(shift, center));
    }

    fn begin(&mut self, shift: Hz, center: Hz, what: Going) {
        let radio = self.radio.converter.rf_to_if(center - shift);
        let Some(s) = self.source.as_mut() else { return };
        self.hand.going = Some(what);
        (self.hand.began, self.hand.late, self.hand.settle) = (Some(Instant::now()), false, 0);
        match s.start_tune(radio) {
            Ok(None) => {}
            Ok(Some(used)) => {
                self.hand.settle = if s.is_realtime() { (self.rate * SETTLE_S) as usize } else { 0 };
                self.tune_ended(Ok(used));
            }
            Err(e) => self.tune_ended(Err(e)),
        }
    }

    /// The source is at the new frequency (or not): from the next sample on all is of that one.
    fn tune_ended(&mut self, r: Result<Hz>) {
        self.dirty = true;
        if std::mem::take(&mut self.hand.late) && self.error.as_deref() == Some(NO_ANSWER) {
            self.error = None;
        }
        match (self.hand.going.take(), r) {
            (Some(Going::Center(w)), Ok(used)) => {
                self.hand.next = self.hand.began.map(|t| t + period(t.elapsed()));
                let center = self.radio.converter.if_to_rf(used) + self.beside.shift;
                let offset = w.offset.map_or(self.offset, |o| self.pair_offset(w.center, o).unwrap_or(o));
                self.end_calls_before(center + offset);
                self.center = Some(center);
                self.picture_retuned();
                self.bridge.tuned(self.hand.settle as f64 / self.rate.max(1.0));
                self.place_offset(offset);
            }
            (Some(Going::Center(w)), Err(e)) => {
                self.error = Some(format!("tune: {e}"));
                // Keep the actual centre for a reopen too: the offset below is relative to it.
                self.center = Some(self.tuned_center());
                match w.offset.and_then(|o| self.pair_offset(w.center, o)) {
                    Some(o) => self.hand_offset(o),
                    // a move that it asked for meanwhile was not made (`apply_retune`)
                    None => self.tune_receiver(),
                }
            }
            (Some(Going::Beside(shift, _)), Ok(_)) => {
                self.beside_done(shift);
                self.picture_retuned();
            }
            (Some(Going::Beside(_, center)), Err(e)) => self.beside_failed(&e, center),
            (None, _) => {}
        }
    }

    /// The average holds the old frequency: a new one, and its first frame soon.
    fn picture_retuned(&mut self) {
        self.dc.restart();
        self.spectrum.retuned(self.hand.since_frame(self.rate));
        self.hand.retuned(self.spec_seq);
        self.detail.retuned();
    }

    /// Wait for the tune that runs: the caller tunes the radio in another way. A radio that does not answer is opened
    /// again, as after a failure of its samples.
    fn finish_tune(&mut self) {
        // the sleeps are counted, not the clock: the app can be frozen meanwhile
        let mut left = if self.hand.late { 1_000 } else { TUNE_MAX.as_millis() };
        while self.hand.going.is_some() {
            match self.source.as_mut().and_then(|s| s.poll_tune()) {
                Some(r) => self.tune_ended(r),
                None if left == 0 || self.source.is_none() => {
                    self.error = Some("source: the radio does not answer".into());
                    self.source_failed = true;
                    self.close_source();
                    self.schedule_retry();
                    self.dirty = true;
                }
                None => std::thread::sleep(Duration::from_millis(1)),
            }
            left = left.saturating_sub(1);
        }
    }

    /// The tune still runs.
    fn tune_late(&mut self) {
        if !self.hand.late && self.hand.began.is_some_and(|t| t.elapsed() > TUNE_MAX) {
            self.hand.late = true;
            self.error = Some(NO_ANSWER.into());
            self.dirty = true;
        }
    }

    /// A tap or a receiver takes over. Finish the tune already in the radio, but discard any queued pan:
    /// a scanner's offset alone refers to the current band. A centre alone keeps the user's last offset.
    pub(super) fn end_hand_tune(&mut self, center: bool) {
        self.finish_tune();
        self.hand.tuned = None;
        let offset = self.hand.waits.take().and_then(|w| w.offset);
        if center && let Some(o) = offset {
            self.set_offset(o);
        }
        self.hand.by_hand = false;
        self.hand.settle = 0;
    }

    /// The source goes: the next one opens at the frequency that the user asked for last.
    pub(super) fn keep_hand_tune(&mut self) {
        let h = std::mem::take(&mut self.hand);
        self.hand.asked = h.asked;
        let going = h.going.and_then(|g| match g {
            Going::Center(w) => Some(w),
            Going::Beside(..) => None,
        });
        for w in going.into_iter().chain(h.waits) {
            self.center = Some(w.center);
            if let Some(o) = w.offset {
                self.restart_at(o);
            }
        }
    }

    /// `Command::SetCenter` of a tap, or with no source: tune and wait.
    pub(super) fn set_center(&mut self, f: Hz) {
        if !f.is_finite() {
            return;
        }
        self.end_hand_tune(true);
        self.end_calls();
        let old = self.center.replace(f);
        if self.source.is_none() && old.is_some_and(|c| (c - f).abs() > 0.5) {
            self.forget_picture();
        }
        self.search.hand_tune();
        let conv = &self.radio.converter;
        if let Some(s) = self.source.as_mut() {
            match dc::tune(s.as_mut(), conv, self.beside.shift, f) {
                Ok(used) => {
                    self.center = Some(used);
                    // the average holds the old frequency: start again
                    self.spectrum.reset();
                    self.detail.reset();
                    self.dc.restart();
                    self.restart_at(self.offset);
                }
                Err(e) => self.error = Some(format!("tune: {e}")),
            }
        }
    }

    /// The channel goes to `o` Hz from the centre. The calls of before end while their frequency is still known.
    pub(super) fn set_offset(&mut self, o: Hz) {
        if o.is_finite() {
            self.end_calls();
            self.restart_at(o);
        }
    }

    /// The channel is at `o` Hz from the centre, with no samples of the channel of before (band.rs).
    pub(super) fn restart_at(&mut self, o: Hz) {
        self.offset = o;
        if let Some(p) = self.pipeline.as_mut() {
            p.channel.set_shift(-o);
            p.channel.reset();
            p.rx.reset();
        }
        self.retuned_by_hand();
        self.moves.fresh(self.tuned_center() + o);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_queued_pan_at_912ksps_can_show_a_frame_after_8192_new_samples() {
        let mut full = Spectrum::new(65_536, 912e3, 25.0);
        full.retuned(f64::INFINITY);
        let mut h = HandTune { tuned: Some((7, Instant::now())), ..Default::default() };
        let samples = vec![Complex32::new(1.0, 0.0); 8192];
        // The next command arrives part way through a settled window.
        assert!(h.drag_frame(&full, 7, &samples[..4096]).is_none());
        h.waits = Some(Want { center: 8e6, offset: None });
        full.push(&samples);
        assert!(full.take().is_none());
        assert!(h.drag_frame(&full, 7, &samples[4096..8191]).is_none());
        let (db, rbw) = h.drag_frame(&full, 7, &samples[8191..]).unwrap();
        assert_eq!(db.len(), full.size());
        assert!(db[full.size() / 2].abs() < 0.01);
        assert_eq!(rbw, 8.0 * full.rbw_hz());
        assert!(h.drag_frame(&full, 8, &samples).is_none()); // only one per centre
    }

    #[test]
    fn an_idle_preview_never_mixes_across_centres() {
        let full = Spectrum::new(65_536, 912e3, 30.0);
        let mut h = HandTune::default();
        h.retuned(7);
        let old = vec![Complex32::new(1.0, 0.0); 8192];
        let new = vec![Complex32::new(0.5, 0.0); 8192];
        assert!(h.drag_frame(&full, 7, &old).is_none()); // no new command
        h.retuned(8);
        assert!(h.drag_frame(&full, 8, &new).is_none());
        h.waits = Some(Want { center: 8e6, offset: None });
        let (db, _) = h.drag_frame(&full, 8, &new[..1]).unwrap();
        assert!((db[full.size() / 2] + 6.021).abs() < 0.01);
    }

    #[test]
    fn a_slow_radio_is_tuned_less_often() {
        let ms = Duration::from_millis;
        assert_eq!([0, 40, 95, 160, 900].map(|t| period(ms(t))), [Duration::from_secs_f64(1.0 / 30.0), ms(60), Duration::from_micros(142_500), ms(240), ms(250)]);
    }

    #[test]
    fn the_samples_without_a_picture_count_for_the_frame_rate() {
        let mut h = HandTune::default();
        assert_eq!(h.since_frame(240e3), f64::INFINITY);
        h.frame();
        h.settle = 2_400_000;
        assert!((10.0..70.0).contains(&h.since_frame(240e3)));
    }
}
