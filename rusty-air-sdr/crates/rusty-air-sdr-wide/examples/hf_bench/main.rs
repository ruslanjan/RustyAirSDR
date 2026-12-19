// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! How often the signal identifier names HF signals right: real recordings
//! (the audio of an SSB receiver, from the Signal Identification Wiki and
//! WSJT-X) and the modes' own test signals, put into a radio's span among
//! other HF signals, at several levels and places, then identified the ways
//! the identifier panel does it: "Tuned channel" with the receiver on the
//! signal in USB (or CW / AM), a click on the signal, and "All signals".
//!
//! cargo run --profile ci -p rusty-air-sdr-wide --example hf_bench -- \
//!     [--audio DIR] [--only NAME] [--fs 192000] [--verbose]
//!
//! `--audio DIR` holds the recordings as raw f32 mono at 48 kHz
//! (`ffmpeg -i X.mp3 -ac 1 -ar 48000 -f f32le X.f32`); see
//! `docs/IDENTIFIER_HF.md` for where they come from. Without it only the
//! test signals are used. `--list` prints the HF modes that have a test
//! signal. The last lines are the top-1 counts per way of identifying.

use rustfft::FftPlanner;
use rusty_air_sdr_core::Complex32;
use rusty_air_sdr_dsp::{Mixer, Resampler};
use rusty_air_sdr_wide::sigid::{self, IdResult, Region};
use std::f64::consts::PI;

mod cases;
use cases::*;

/// The level of the signal over the noise in 2.5 kHz, dB.
const SNRS: &[f64] = &[25.0, 10.0, 0.0];

struct Args {
    audio: Option<String>,
    only: Option<String>,
    fs: f64,
    verbose: bool,
    list: bool,
}

fn args() -> Args {
    let mut a = Args {
        audio: None,
        only: None,
        fs: 192e3,
        verbose: false,
        list: false,
    };
    let v: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < v.len() {
        match v[i].as_str() {
            "--audio" => {
                i += 1;
                a.audio = Some(v[i].clone());
            }
            "--only" => {
                i += 1;
                a.only = Some(v[i].clone());
            }
            "--fs" => {
                i += 1;
                a.fs = v[i].parse().unwrap();
            }
            "--verbose" => a.verbose = true,
            "--list" => a.list = true,
            o => panic!("unknown argument {o}"),
        }
        i += 1;
    }
    a
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn gauss(&mut self) -> f64 {
        let (u, v) = (self.next().max(1e-12), self.next());
        (-2.0 * u.ln()).sqrt() * (2.0 * PI * v).cos()
    }
}

/// Real audio to its analytic signal, kept between 100 Hz and `hi`.
fn analytic(a: &[f32], fs: f64, hi: f64) -> Vec<Complex32> {
    let n = a.len().next_power_of_two();
    let mut b: Vec<Complex32> = a.iter().map(|&v| Complex32::new(v, 0.0)).collect();
    b.resize(n, Complex32::default());
    FftPlanner::new().plan_fft_forward(n).process(&mut b);
    for (k, v) in b.iter_mut().enumerate() {
        let f = k as f64 * fs / n as f64;
        if k >= n / 2 || f < 100.0 || f > hi {
            *v = Complex32::default();
        } else {
            *v *= 2.0;
        }
    }
    FftPlanner::new().plan_fft_inverse(n).process(&mut b);
    b.truncate(a.len());
    b.iter().map(|v| v / n as f32).collect()
}

fn power(x: &[Complex32]) -> f64 {
    x.iter().map(|v| v.norm_sqr() as f64).sum::<f64>() / x.len().max(1) as f64
}

/// The source at its own rate, complex, as the receiver's mode puts it
/// (dial at 0 Hz), and that rate.
fn source(c: &Case, dir: Option<&str>, secs: f64, start: f64) -> Option<(Vec<Complex32>, f64)> {
    if matches!(c.kind, Gen | Cw) {
        let d = rusty_air_sdr_modes::registry::lookup(c.src)?;
        let fs = d.info.sample_rate;
        // the slot modes start where the system clock is in their slot:
        // from the start of the slot, as every run reads the same
        let slot = match c.src {
            "ft8" => 15.0,
            "ft4" => 7.5,
            "jt65" => 60.0,
            "wspr" => 120.0,
            _ => 0.0,
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |d| d.as_secs_f64());
        let mut g = rusty_air_sdr_modes::registry::generator(d.info.id)?;
        let n = (slot * fs) as usize;
        let mut x = vec![Complex32::default(); n + (fs * (secs + start)) as usize];
        g.generate(&mut x);
        let s0 = if n > 0 {
            (n - ((now % slot) * fs) as usize % n) % n
        } else {
            0
        };
        let a = s0 + (fs * start) as usize;
        return Some((x[a..(a + (fs * secs) as usize).min(x.len())].to_vec(), fs));
    }
    let b = std::fs::read(format!("{}/{}.f32", dir?, c.src)).ok()?;
    let a: Vec<f32> = b
        .chunks_exact(4)
        .map(|q| f32::from_le_bytes([q[0], q[1], q[2], q[3]]))
        .collect();
    let fs = 48e3;
    let len = (secs * fs) as usize;
    // a stretch where the signal is: from `start` of the way in
    let s0 = ((a.len().saturating_sub(len)) as f64 * start) as usize;
    let a = &a[s0..(s0 + len).min(a.len())];
    let x = match c.kind {
        Am => {
            let z = analytic(a, fs, c.audio_max);
            let pk = z.iter().map(|v| v.re.abs()).fold(1e-9, f32::max);
            z.iter()
                .map(|v| Complex32::new(1.0 + 0.8 * v.re / pk, 0.0))
                .collect()
        }
        Lsb => analytic(a, fs, c.audio_max)
            .iter()
            .map(|v| v.conj())
            .collect(),
        _ => analytic(a, fs, c.audio_max),
    };
    Some((x, fs))
}

/// Other HF signals across the span (none within `keep` of `at`): keyed
/// carriers, speech-like noise bands, FSK pairs, steady carriers.
fn crowd(x: &mut [Complex32], fs: f64, at: (f64, f64), level: f64, rng: &mut Rng) {
    let n = x.len();
    for k in 0..24 {
        let mut f;
        // the speech band reaches 2.7 kHz above its place
        let top = if k % 4 == 1 { 2700.0 } else { 100.0 };
        loop {
            f = (rng.next() - 0.5) * 0.9 * fs;
            if f + top < at.0 - 1500.0 || f > at.1 + 1500.0 {
                break;
            }
        }
        let a = level * 10f64.powf((rng.next() * 30.0 - 10.0) / 20.0);
        let kind = k % 4;
        let wpm = 15.0 + 20.0 * rng.next();
        let dot = 1.2 / wpm;
        let mut ph = rng.next() * 2.0 * PI;
        let mut env = 0.0f64;
        let mut state = 0usize;
        let mut left = 0.0f64;
        let mut lp = [0.0f64; 2];
        for (i, v) in x.iter_mut().enumerate() {
            let t = i as f64 / fs;
            let (amp, df) = match kind {
                0 => {
                    // CW: random dots, dashes and gaps
                    if left <= 0.0 {
                        state += 1;
                        left = dot
                            * if state % 2 == 1 {
                                1.0 + 2.0 * (rng.next() < 0.4) as u8 as f64
                            } else {
                                1.0 + 2.0 * (rng.next() < 0.3) as u8 as f64
                            };
                    }
                    left -= 1.0 / fs;
                    let on = state % 2 == 1;
                    env += ((on as u8 as f64) - env) * (1.0 / (0.004 * fs));
                    (env, 0.0)
                }
                1 => {
                    // a speech band of 2.4 kHz: noise with a syllable envelope
                    let g = Complex32::new(rng.gauss() as f32, rng.gauss() as f32);
                    let s = (0.6 + 0.4 * (2.0 * PI * 3.0 * t + k as f64).sin()).max(0.0);
                    lp[0] += (g.re as f64 - lp[0]) * 0.5 * 2400.0 / fs * 2.0;
                    lp[1] += (g.im as f64 - lp[1]) * 0.5 * 2400.0 / fs * 2.0;
                    let z = Complex32::new(lp[0] as f32, lp[1] as f32) * (s * 3.0) as f32;
                    let r = Complex32::from_polar(1.0, (2.0 * PI * (f + 1300.0) * t) as f32);
                    *v += z * r * a as f32;
                    continue;
                }
                2 => {
                    // FSK: 170 Hz shift, 45.45 Bd
                    let sym = ((t * 45.45) as u64).wrapping_mul(2654435761) >> 7 & 1;
                    (1.0, if sym == 1 { 85.0 } else { -85.0 })
                }
                _ => (1.0, 0.0),
            };
            ph += 2.0 * PI * (f + df) / fs;
            if i % 4096 == 0 {
                ph %= 2.0 * PI;
            }
            *v += Complex32::from_polar((a * amp) as f32, ph as f32);
        }
        let _ = n;
    }
}

/// A span at `fs` with the case's signal, its dial at `dial` Hz from the
/// centre, `snr` dB over the noise in 2.5 kHz, among other HF signals.
fn scene(
    src: &[Complex32],
    sfs: f64,
    fs: f64,
    dial: f64,
    snr: f64,
    seed: u64,
    keep: (f64, f64),
) -> Vec<Complex32> {
    let mut y = Vec::new();
    Resampler::new(sfs, fs).process(src, &mut y);
    let mut x = Vec::new();
    Mixer::new(fs, dial).process(&y, &mut x);
    let p = power(&x);
    // noise power per Hz for `snr` in 2.5 kHz
    // a recording has the noise of its own receiver under the audio, a
    // raised band that an SDR would not show: the noise added covers it
    let n0 = (p / 10f64.powf(snr / 10.0) / 2500.0).max(4.0 * own_floor(src, sfs));
    let sd = (n0 * fs / 2.0).sqrt();
    let mut rng = Rng(seed | 1);
    for v in x.iter_mut() {
        *v += Complex32::new((sd * rng.gauss()) as f32, (sd * rng.gauss()) as f32);
    }
    let lvl = (n0 * 2500.0).sqrt() * 10f64.powf(15.0 / 20.0);
    crowd(&mut x, fs, keep, lvl, &mut rng);
    x
}

/// The noise of a recording under its audio, power per Hz: the 20th
/// percentile of its spectrum between 200 and 2800 Hz (0 for a test signal).
fn own_floor(src: &[Complex32], sfs: f64) -> f64 {
    if (sfs - 48e3).abs() > 1.0 {
        return 0.0;
    }
    let n = 4800;
    let mut acc = vec![0.0f64; n];
    let mut k = 0;
    for blk in src.chunks_exact(n) {
        let mut b = blk.to_vec();
        FftPlanner::new().plan_fft_forward(n).process(&mut b);
        for (a, v) in acc.iter_mut().zip(&b) {
            *a += v.norm_sqr() as f64;
        }
        k += 1;
    }
    let mut v: Vec<f64> = acc[20..280].to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    // per bin of 10 Hz, a block of n samples: power per Hz of the samples
    v[v.len() / 5] / k.max(1) as f64 / (n as f64 * n as f64) / 10.0
}

/// Where a user would click on the signal, Hz from the dial: the
/// strongest 10 Hz bin of its spectrum (0.5 s blocks).
fn centroid(src: &[Complex32], fs: f64) -> f64 {
    let n = 8192.min(src.len()).next_power_of_two() / 2;
    let mut acc = vec![0.0f64; n];
    for blk in src.chunks_exact(n) {
        let mut b = blk.to_vec();
        FftPlanner::new().plan_fft_forward(n).process(&mut b);
        for (a, v) in acc.iter_mut().zip(&b) {
            *a += v.norm_sqr() as f64;
        }
    }
    let k = (0..n)
        .max_by(|&a, &b| acc[a].total_cmp(&acc[b]))
        .unwrap_or(0);
    (if k < n / 2 {
        k as f64
    } else {
        k as f64 - n as f64
    }) * fs
        / n as f64
}

fn top(r: &IdResult) -> String {
    r.cands.first().map_or("-".into(), |c| c.name.clone())
}

fn main() {
    let a = args();
    if a.list {
        for d in rusty_air_sdr_modes::registry::all() {
            let i = &d.info;
            if i.default_frequency < 30e6 && i.default_frequency > 0.0 {
                println!(
                    "{:20} {:28} {:8.0} Hz wide, centre {:+6.0}, rate {:8.0}, {:.4} MHz gen {}",
                    i.id.0,
                    i.name,
                    i.bandwidth,
                    i.band_center,
                    i.sample_rate,
                    i.default_frequency / 1e6,
                    rusty_air_sdr_modes::registry::generator(i.id).is_some()
                );
            }
        }
        return;
    }
    let fs = a.fs;
    let secs = sigid::capture_seconds(fs);
    let mut tot = [0usize; 3];
    let mut n = 0usize;
    let mut fam: std::collections::BTreeMap<String, [usize; 4]> = Default::default();
    for (ci, c) in CASES.iter().enumerate() {
        if a.only.as_deref().is_some_and(|o| !c.src.contains(o)) {
            continue;
        }
        let Some(rx) = rusty_air_sdr_modes::registry::lookup(c.rx).map(|d| &d.info) else {
            println!("{}: no mode {}", c.src, c.rx);
            continue;
        };
        for (si, &snr) in SNRS.iter().enumerate() {
            let start = [0.3, 0.55, 0.8][si];
            let Some((src, sfs)) = source(c, a.audio.as_deref(), secs, start) else {
                if si == 0 {
                    println!("{}: no source", c.src);
                }
                break;
            };
            let cen = centroid(&src, sfs);
            // the dial somewhere in the span, not at its centre
            let dial = [-0.31, 0.17, 0.39][si] * fs + ci as f64 * 37.0;
            // "Tuned channel": the receiver's passband
            let (hz, w) = (dial + rx.band_center, rx.bandwidth.abs().max(1e3));
            // the others stay out of the passband and 1.5 kHz beside it
            let keep = (
                (hz - w / 2.0).min(dial + cen - 1500.0),
                (hz + w / 2.0).max(dial + cen + 1500.0),
            );
            let x = scene(
                &src,
                sfs,
                fs,
                dial,
                snr,
                1000 + ci as u64 * 7 + si as u64,
                keep,
            );
            let rf = c.mhz * 1e6 - dial;
            // a generated scene: no radio's clock or DC spike in it
            let radio = sigid::RadioInfo::default();
            let (_, tuned) = sigid::identify_at(&x, fs, rf, hz, w, &radio);
            // a click on the signal
            let (_, click) = sigid::identify_at(&x, fs, rf, dial + cen, 200.0, &radio);
            // "All signals": the one found where the signal is
            // more than the panel's 12: the crowd is stronger, and the naming is measured here
            let all = sigid::identify_all(&x, fs, rf, 40, &radio, |_| true);
            let near: Option<&(Region, IdResult)> = all
                .iter()
                .filter(|(r, _)| r.lo_hz - 200.0 <= dial + cen && r.hi_hz + 200.0 >= dial + cen)
                .min_by(|p, q| p.0.bw_hz.total_cmp(&q.0.bw_hz));
            let got = [
                top(&tuned),
                top(&click),
                near.map_or("(not found)".into(), |p| top(&p.1)),
            ];
            let hit: Vec<bool> = got.iter().map(|g| c.ok.contains(&g.as_str())).collect();
            n += 1;
            let e = fam.entry(c.ok[0].to_string()).or_default();
            e[3] += 1;
            for k in 0..3 {
                tot[k] += hit[k] as usize;
                e[k] += hit[k] as usize;
            }
            println!(
                "{:40} {:?} {:5.1} dB | tuned {} {} | click {} {} | all {} {}",
                c.src,
                c.kind,
                snr,
                if hit[0] { "OK " } else { "BAD" },
                got[0],
                if hit[1] { "OK " } else { "BAD" },
                got[1],
                if hit[2] { "OK " } else { "BAD" },
                got[2],
            );
            if a.verbose {
                for (lbl, r) in [("tuned", &tuned), ("click", &click)] {
                    println!(
                        "    {lbl}: {} | {} | {}",
                        r.summary,
                        r.headline,
                        r.cands
                            .iter()
                            .take(4)
                            .map(|c| format!("{} {:.0}", c.name, c.score))
                            .collect::<Vec<_>>()
                            .join(", ")
                    );
                }
                if let Some((reg, _)) = near {
                    println!(
                        "    all: region {:.0} .. {:.0} Hz ({} found)",
                        reg.lo_hz - dial,
                        reg.hi_hz - dial,
                        all.len()
                    );
                }
            }
        }
    }
    println!("\nper signal (tuned / click / all of n):");
    for (k, v) in &fam {
        println!("  {k:16} {} / {} / {} of {}", v[0], v[1], v[2], v[3]);
    }
    println!(
        "top1 at {:.0} kS/s: tuned {} click {} all {} of {n}",
        fs / 1e3,
        tot[0],
        tot[1],
        tot[2]
    );
}
