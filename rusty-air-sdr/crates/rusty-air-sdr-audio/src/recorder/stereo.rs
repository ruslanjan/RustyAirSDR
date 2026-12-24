// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use rusty_air_sdr_core::AudioBlock;

/// An audio block as interleaved stereo; NaN becomes 0.
pub fn to_stereo(a: &AudioBlock) -> Vec<f32> {
    let clean = |x: f32| if x.is_finite() { x } else { 0.0 };
    match a.channels {
        1 => a
            .samples
            .iter()
            .flat_map(|&x| [clean(x), clean(x)])
            .collect(),
        2 => a.samples.iter().map(|&x| clean(x)).collect(),
        n => {
            let n = usize::from(n.max(1));
            a.samples
                .chunks_exact(n)
                .flat_map(|f| [clean(f[0]), clean(f[1])])
                .collect()
        }
    }
}
