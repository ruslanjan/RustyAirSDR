// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;

// Direct reference scan from before the index, including its floating point
// comparison at the one-bin boundary and half-spacing trials.
fn reference(finds: &mut [Faint], n: usize) {
    let narrow: Vec<(usize, f64)> = finds
        .iter()
        .enumerate()
        .filter(|(_, f)| f.bins() <= SPUR_MAX_BINS)
        .map(|(k, f)| (k, (f.lo + f.hi) as f64 / 2.0))
        .collect();
    if narrow.len() < SPUR_MIN_TEETH {
        return;
    }
    let mut spur = vec![false; finds.len()];
    for a in 0..narrow.len() {
        for b in a + 1..narrow.len() {
            let step = narrow[b].1 - narrow[a].1;
            if step < 8.0 || step > n as f64 / 3.0 {
                continue;
            }
            for div in [1.0, 2.0] {
                let step = step / div;
                if step < 8.0 {
                    continue;
                }
                let on: Vec<usize> = narrow
                    .iter()
                    .filter(|(_, c)| {
                        let k = (c - narrow[a].1) / step;
                        (k - k.round()).abs() * step <= 1.0
                    })
                    .map(|&(k, _)| k)
                    .collect();
                if on.len() >= SPUR_MIN_TEETH {
                    on.iter().for_each(|&k| spur[k] = true);
                }
            }
        }
    }
    for (f, s) in finds.iter_mut().zip(spur) {
        f.spur = s;
    }
}

#[test]
fn comb_index_agrees_with_full_scan() {
    let mut seed = 7u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed as usize
    };
    for n in [64, 127, 256, 511, 1024, 2048] {
        for _ in 0..80 {
            let mut rows = Vec::new();
            let mut lo = next() % 6;
            while lo + 7 < n {
                let hi = lo + 1 + next() % 7;
                rows.push(Faint { lo, hi, ..Default::default() });
                lo = hi + 2 + next() % 25;
            }
            let mut expected = rows.clone();
            reference(&mut expected, n);
            mark_spurs(&mut rows, n);
            assert_eq!(rows, expected, "FFT bins {n}");
        }
    }
}

#[test]
fn dense_spectrum_keeps_all_comb_teeth() {
    for pitch in [12, 16, 32, 64] {
        let rows = crowded(pitch);
        assert!(rows.len() >= 100);
        assert!(rows.iter().all(|r| r.spur));
    }
}

fn crowded(pitch: usize) -> Vec<Faint> {
    let mut seed = 1u32;
    let signal: Vec<_> = (0..8192).map(|i| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = 1.0 + seed as f32 / u32::MAX as f32 * 0.05;
        if pitch > 0 && i % pitch == 0 { noise + 1.0 } else { noise }
    }).collect();
    let mut detector = FaintDetector::new(8192, 7200.0);
    detector.add(&signal, 720);
    detector.detect(&FaintParams::default())
}

#[test]
#[ignore = "manual optimized timings"]
fn time_crowded_spectrum() {
    for pitch in [0, 64, 32, 16, 12] {
        let mut elapsed = Vec::new();
        let mut lines = 0;
        for _ in 0..11 {
            let start = std::time::Instant::now();
            lines = std::hint::black_box(crowded(pitch)).len();
            elapsed.push(start.elapsed().as_micros());
        }
        elapsed.sort_unstable();
        println!("{lines} lines, detector median {} us", elapsed[5]);
    }
}
