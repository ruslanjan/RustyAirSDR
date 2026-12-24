// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What one panel tells the others each frame: an IQ recording runs (the
//! recorder) and a transmission runs (Transmit). The satellite pass runner
//! reads them, so it does not stop a recording the user started and never
//! starts a pass during a transmission. The UI runs on one thread, so the
//! flags are per thread (the tests do not see each other's).

use std::cell::Cell;

thread_local! {
    static IQ: Cell<bool> = const { Cell::new(false) };
    static REC: Cell<bool> = const { Cell::new(false) };
    static TX: Cell<bool> = const { Cell::new(false) };
}

pub fn set_iq_recording(on: bool) {
    IQ.with(|c| c.set(on));
}

pub fn iq_recording() -> bool {
    IQ.with(Cell::get)
}

/// An IQ or audio recording runs: the Recording library reads its folder again when that changes.
pub fn set_recording(on: bool) {
    REC.with(|c| c.set(on));
}

pub fn recording() -> bool {
    REC.with(Cell::get)
}

pub fn set_transmitting(on: bool) {
    TX.with(|c| c.set(on));
}

pub fn transmitting() -> bool {
    TX.with(Cell::get)
}
