// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;

/// The engine tap of a [`Capture`]. (Not `rusty_air_sdr_tools::CaptureTap`: that tap sends blocks to a buffer; this one
/// collects a fixed length for the identifier and copies nothing while it is not armed.)
pub struct IdentifierTap {
    pub(super) inner: Arc<Mutex<Inner>>,
}

impl Tap for IdentifierTap {
    fn name(&self) -> &str {
        "wide identifier"
    }
    fn wants(&self) -> TapMask {
        TapMask::IQ | TapMask::STATE
    }
    fn event(&mut self, ev: &TapEvent<'_>, _ctx: &mut TapCtx) {
        match ev {
            TapEvent::Iq { samples, tuning } => Capture::feed(&self.inner, samples, tuning),
            _ => Capture::on_event(&self.inner, ev),
        }
    }
}
