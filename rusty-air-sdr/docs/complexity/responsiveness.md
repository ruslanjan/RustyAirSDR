# Responsiveness measurements

These measurements cover separate paths in an optimized Windows test environment. The comparison starts at a6bdc19c. They cannot establish a sustained frame rate on a particular GPU or hardware receiver. Other builds were active. Treat the smaller differences as noise and rerun on a quiet machine before tuning thresholds.

## Waterfall zoom

The [frame benchmark](../../crates/rusty-air-sdr-app/src/app/frame_bench.rs) runs egui at 1400 by 840 with a synthetic FM receiver, a live middle-80% spectrum and no engine or GPU. After filling 200 history rows it samples 100 frames per action. Zoom oscillates between 1 and 3 in steps of 0.2. The texture figures sum the bytes of all egui texture updates during each frame. Input construction, egui layout, CPU painting and texture preparation are included. No GPU submission, display synchronization or radio processing occurs. The final settled redraw is outside the oscillating sequence.

| FFT bins | Action | Before p50 / p95 ms | After p50 / p95 ms | Before / after p95 texture bytes |
|---:|---|---:|---:|---:|
| 4,096 | Live | 1.064 / 1.157 | 1.105 / 1.576 | 4,096 / 4,096 |
| 4,096 | Tune | 1.154 / 1.407 | 1.204 / 1.787 | 6,120 / 6,120 |
| 4,096 | Pan | 1.155 / 1.319 | 1.276 / 1.987 | 4,320 / 4,320 |
| 4,096 | Zoom | 1.152 / 6.493 | 1.211 / 1.922 | 2,691,072 / 4,096 |
| 65,536 | Live | 1.510 / 1.650 | 1.572 / 2.040 | 4,096 / 4,096 |
| 65,536 | Tune | 1.620 / 1.985 | 1.656 / 2.112 | 6,120 / 6,120 |
| 65,536 | Pan | 1.579 / 1.753 | 1.778 / 2.510 | 4,320 / 4,320 |
| 65,536 | Zoom | 1.641 / 7.346 | 1.953 / 2.878 | 2,691,072 / 4,096 |

The [zoom policy](../../crates/rusty-air-sdr-app/src/widgets/waterfall/columns.rs) keeps a valid full-band texture while resolution demand increases during a gesture. It asks for a full repaint after the desired density stabilizes for 120 ms. Lower resolution can briefly broaden a peak. Shrinking is immediate so minification cannot discard a narrow signal. Changed colour, history dimensions or detail coverage still cause a full upload. The [test](../../crates/rusty-air-sdr-app/src/widgets/waterfall/retune_tests.rs) checks all 44 moving frames, a peak, the displayed frequency range and a single resolution upgrade after settling.

The improvement is concentrated at zoom thresholds. Median times rose slightly across these runs, and the 65,536-bin zoom p99 measured 10.294 ms before and 11.100 ms after. The evidence supports lower repeated upload volume and p95 zoom time. A claim of uniformly faster interaction would need matched GPU and live-input traces.

## Synchronizing receiver settings

The [link](../../crates/rusty-air-sdr-app/src/app/link.rs) runs with an initialized engine in this separate test. The source remains stopped. Each inactive mode has 24 synthetic saved string settings. The test takes 100 timings of unchanged settings after a warmup. It does not measure the whole frame. The small values after the change are near timer resolution.

| Inactive modes | Before median / p95 µs | After median / p95 µs |
|---:|---:|---:|
| 0 | 1.0 / 1.1 | 0.2 / 0.2 |
| 64 | 229.7 / 261.7 | 0.2 / 0.3 |
| 400 | 2,690.1 / 3,781.7 | 0.2 / 0.3 |

Previously every update deep-copied the entire settings tree. The app now borrows engine-facing values and compares the active parameter map in place. [Parameter changes](../../crates/rusty-air-sdr-app/src/app/sent.rs) computes the reset and update list separately from command dispatch. An unchanged map needs no cloned strings. Active parameters, registry lookups, station contents and cleanup settings can still affect cost. See [frame costs](flow-bounds.md).

## Detector stalls on crowded spectra

The engine calls the [faint detector](dsp-bounds.md) synchronously about once per second of spectrum input. At 30 Hz a 33.3 ms pass consumes a complete frame interval. On an optimized 8,192-bin synthetic spectrum with 614 lines, temporarily skipping only comb detection reduced a median pass from 351 ms to 2.4 ms. This isolated the repeated scans. The shipping detector still marks combs.

| Narrow lines | Original median ms | Indexed median ms |
|---:|---:|---:|
| 0 | 0.833 | 0.917 |
| 114 | 4.264 | 1.099 |
| 230 | 21.998 | 1.251 |
| 460 | 158.627 | 1.674 |
| 614 | 347.570 | 2.379 |

Five timed calls per row with an already populated detector, optimized using rustc -O. Strong evenly spaced peaks allow early exit after every peak has been marked. Irregular spectra need more trials. The [regression tests](../../crates/rusty-air-sdr-dsp/src/faint/comb_tests.rs) compare 480 irregular fixtures to the original direct scan. The included benchmark also times signal generation and detector setup.

A separate check on 40 one-second power summaries from a 6 MS/s TETRA recording found at most four narrow peaks. Each summary averaged 732 non-overlapping 8,192-sample Hann-windowed FFTs, followed by the detector's ten-second exponential average. All returned boundaries, powers, scores and classifications matched. Median CPU time was 1.450 ms before and 1.411 ms after. These summaries approximate the detector input. They do not reproduce the exact engine frame schedule. This recording provides no evidence of a crowded-comb stall.

## Recorder and whole-span worker

| Operation | Input | Before median | After median |
|---|---:|---:|---:|
| Gated audio batch | 1 s | 55 µs | 40 µs |
| Gated audio batch | 10 s | 1,477 µs | 247 µs |
| Gated audio batch | 30 s | 34,991 µs | 1,007 µs |
| FSK steady-sum test | 200 windows | 415 µs | 3 µs |
| FSK steady-sum test | 1,000 windows | 6,474.8 µs | 14.6 µs |
| FSK steady-sum test | 4,000 windows | 97,159.3 µs | 81.3 µs |

Eleven repetitions per size. The [recorder](audio-bounds.md) takes one silent interleaved 8 kHz stereo batch with gating on, excluding disk writes. A borrow of the complete blocks and one tail compaction replace repeated front removal. Old cost was O(K A) for K blocks and A accumulated samples. Splitting now costs O(A). Queued pre-roll owns its samples. A simulated full WAV exercised a recursive flush during rollover. The new path finishes the file once, and the test reads the next file.

The [whole-span FSK classifier](wide-bounds.md) uses complementary alternating energies. The 90th percentile of the summed series is invariant during the filter. Computing it once reduces local work from quadratic to linear with linear scratch. These stress inputs exceed many ordinary batches and clips.

An independent shutdown failure also reproduced with a saturated control queue. Ordinary controls still reject a full queue. Destruction now waits for delivery of the stop request or a disconnected reader before joining. The worker must still make progress, and a blocked driver or callback can delay teardown.

## Reproduce the focused checks

Run from the Rust application workspace. Timing tests are opt-in. The standard suite tests behaviour without machine-specific time thresholds.

```text
cargo test --locked --config profile.test.package.rusty-air-sdr-app.opt-level=2 --config profile.test.package.rusty-air-sdr-app.debug=0 -p rusty-air-sdr-app --lib -- measure_spectrum_frames measure_setting_sync --ignored --nocapture --test-threads=1
cargo test --locked --release -p rusty-air-sdr-dsp --lib -- time_crowded_spectrum --ignored --nocapture --test-threads=1
cargo test --locked --config profile.test.package.rusty-air-sdr-audio.opt-level=2 -p rusty-air-sdr-audio --lib -- time_gate_batches --ignored --nocapture --test-threads=1
cargo test --locked --config profile.test.package.rusty-air-sdr-wide.opt-level=2 -p rusty-air-sdr-wide --lib -- time_steady_sum --ignored --nocapture --test-threads=1
```
