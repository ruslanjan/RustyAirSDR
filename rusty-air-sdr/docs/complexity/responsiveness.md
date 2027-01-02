# Responsiveness measurements

These measurements cover separate paths in an optimized Windows test environment. The original comparisons start at a6bdc19c. Later checks identify their own baseline. They cannot establish a sustained frame rate on a particular GPU or hardware receiver. Other builds were active. Treat the smaller differences as noise and rerun on a quiet machine before tuning thresholds.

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

## Live receiver output and recording library

The [decode benchmark](../../crates/rusty-air-sdr-app/src/widgets/decodes/tests.rs) uses the same 100 batches of 1,000 synthetic AIS rows with six fields each. The first 50 batches fill the log, the next 50 evict old rows. The timer covers inserting prepared rows and updating the unfiltered result IDs. The baseline was the code at d381f81c with the same test driver and a single call to the original visible method per query. For an edited query the new driver runs consecutive 2,048-row slices until the results are complete. These measurements exclude egui rendering, panel copies, receiver work and the delay between repaints.

| Work per batch | Before median / p95 ms | After median / p95 ms |
|---|---|---|
| Filling the log | 1.483 / 1.943 | 0.089 / 0.664 |
| Rolling 50,000-row log | 2.334 / 2.816 | 0.659 / 0.756 |

The tradeoff is the first search. The unfiltered log no longer builds search keys. The first query for “sea” took 21.898 ms of total processing across 25 slices, compared with 3.258 ms on previously built keys. Newest results arrived in the first 0.673 ms slice. The slowest slice was 1.127 ms cold and 0.400 ms across three subsequent query changes. The four result counts matched at 50,000, 50,000, 2,475 and 200. At one slice per repaint, full completion can take many frames. The [model](decode-bounds.md) bounds row visits, and export completes any pending search synchronously.

The [text benchmark](../../crates/rusty-air-sdr-decodes/src/text/tests.rs) compares the former trim method and the new window on identical input. Median time over 25 batches of 2,000 three-byte pieces on a full 200 KiB channel without newlines fell from 29.949 ms to 0.547 ms. This stresses repeated searches and prefix movement. Ordinary short logs trigger neither. The active text label can still require laying out the complete visible channel.

The [recording filter benchmark](../../crates/rusty-air-sdr-app/src/panels/audio/rec_library/catalog.rs) visits 500 matching synthetic recordings 200 times for the same “FM #port” query. Repeated filtering and cloning took 56.865 ms total. The cached index and borrowed iteration took 0.187 ms including the initial search. Directory I/O, note editing and row rendering are excluded.

A separate history shutdown regression holds a full queue past the former two-second timeout. The original worker missed the stop message. A blocking final send now delivers it before join, assuming the writer progresses. Normal data submission remains nonblocking.

## Reproduce the focused checks

Run from the Rust application workspace. Timing tests are opt-in. The standard suite tests behaviour without machine-specific time thresholds.

```text
cargo test --config profile.test.package.rusty-air-sdr-app.opt-level=2 --config profile.test.package.rusty-air-sdr-app.debug=0 --config profile.test.package.rusty-air-sdr-decodes.opt-level=2 --locked -p rusty-air-sdr-app -p rusty-air-sdr-decodes --lib -- measure_library_filter measure_decode_frames measure_full_text_window --ignored --nocapture --test-threads=1
cargo test --locked --config profile.test.package.rusty-air-sdr-app.opt-level=2 --config profile.test.package.rusty-air-sdr-app.debug=0 -p rusty-air-sdr-app --lib -- measure_spectrum_frames measure_setting_sync --ignored --nocapture --test-threads=1
cargo test --locked --release -p rusty-air-sdr-dsp --lib -- time_crowded_spectrum --ignored --nocapture --test-threads=1
cargo test --locked --config profile.test.package.rusty-air-sdr-audio.opt-level=2 -p rusty-air-sdr-audio --lib -- time_gate_batches --ignored --nocapture --test-threads=1
cargo test --locked --config profile.test.package.rusty-air-sdr-wide.opt-level=2 -p rusty-air-sdr-wide --lib -- time_steady_sum --ignored --nocapture --test-threads=1
```

## Retuning and call history measurements

These are single Windows x64 runs on one host with d3047546 as the starting point. They isolate stale samples and repeated work in the UI. They do not measure frame rate, input latency, RF settling time or end-to-end audio latency.

### Radio backlog

The [hardware tests](../../crates/rusty-air-sdr-sdr/src/airspy/tests.rs) alternated 98 and 99 MHz. The Mini used 6 MS/s with bias power for the external LNA. After ten reads, the test paused the consumer for 80 ms before each of ten retunes. Each iteration read up to 65,536 samples at a time until a nonzero sample arrived. The HF+ used 768 kS/s without bias power, six retunes, no imposed stall and a 2 ms tune poll. Medians use the lower middle observation in each column.

| Device and run | Median queued before tune | Median queued after tune | Median time to first nonzero read | Overflow samples over run |
| --- | ---: | ---: | ---: | ---: |
| Mini, original | 1,245,184 | 1,245,184 | 2.747 ms | 3,080,192 |
| Mini, changed | 458,752 | 0 | 7.713 ms | 0 |
| HF+, original | unmeasured | unmeasured | 65.321 ms | unmeasured |
| HF+, unchanged driver | unmeasured | unmeasured | 67.688 ms | unmeasured |

The original Mini queue held 207.5 ms of old IQ after a tune. Repeated stalls accumulated across iterations. The [shared Airspy and HydraSDR driver](../../crates/rusty-air-sdr-sdr/src/airspy/mod.rs) now discards the software backlog on a successful change of the integer RF command. Failed tunes and requests rounding to the same command preserve it. The first read can take longer because it waits for data. USB transfers already in flight can still carry old samples. Intentional discards are excluded from the overflow counter. The HF+ exercises a separate driver. HydraSDR was tested with a simulated device only.

### Calls timeline

The [history benchmark](../../crates/rusty-air-sdr-calls/src/desk_tests.rs) filtered for `tetra ended`. Each run discarded ten warmup pairs and compared 100 pairs of ordered ID lists. The [whole-span test](../../crates/rusty-air-sdr-app/src/panels/audio/wide_call_tests.rs) filtered for `tetra` after calls appeared and compared every result during replay, including cache misses. It slept 16 ms between iterations. A fresh query always ran first, which can warm the processor caches for the second query.

| Workload | Pairs | Fresh p95 | With reuse p95 |
| --- | ---: | ---: | ---: |
| 100 static calls | 100 | 84.4 us | 0.1 us |
| 2,000 static calls | 100 | 1,556.2 us | 0.1 us |
| TETRA replay | 2,621 | 11.2 us | 0.3 us |

All ordered IDs matched. Static reuse times approach timer resolution. The [selection](call-panel.md) retains one shared list of IDs. Rendering, recording and DSP are outside these query timings.

The 391.447 MHz signed 16-bit IQ recording supplied 40.84 seconds at 6 MS/s. The release replay reported zero dropped whole-span blocks, three voice starts, three stream annotations and two merged wideband rows. One completed clear row had a clip with an absolute sample value over 100. The original run had the same counts. This threshold cannot establish speech intelligibility or explain the second row. See [TETRA event and audio semantics](tetra.md).

### Reproduction

Run from the Rust workspace with dependencies cached. Set `AIRSPY_TEST_BIAS` explicitly to `off` or, for the tested Mini antenna with its powered LNA, `on`. This option applies only to the Mini test. The two component benchmarks set optimization level 2 for the package under test.

```shell
cargo test --offline --locked --config profile.test.package.rusty-air-sdr-sdr.opt-level=2 -p rusty-air-sdr-sdr --lib -- measure_airspy --ignored --nocapture --test-threads=1
cargo test --locked --offline --config profile.test.package.rusty-air-sdr-calls.opt-level=2 -p rusty-air-sdr-calls --lib -- measure_timeline_filter --ignored --nocapture --test-threads=1
```

For the recording set `CALLREC_FILE` to the local CS16 path, `CALLREC_CENTER=391447000`, `CALLREC_RATE=6000000` and `CALLREC_OFFSET=0`. Set `CALLREC_CODECS` to the installed codec directory and `RUSTYAIRSDR_CODEC_HOST` to the release desktop executable. The ignored test expects at least one non-silent replay. Other recordings can yield different results.

```shell
cargo test --locked --offline --release -p rusty-air-sdr-app --lib -- replay_real_tetra_whole_span --ignored --nocapture --test-threads=1
```

## Live UI profile

Baseline 6ee9449f on Windows x64. The [frame harness](../../crates/rusty-air-sdr-app/src/app/frame_bench.rs) drives the app through a 1400 by 840 egui window with a changing spectrum sequence. The Calls tab filters for `tetra ended`. Each workload starts with 100 or 2,000 synthetic completed calls. The incoming case pushes a new event before each frame, including its merge work in the timing. Each scenario discards ten warmup frames and measures 100. The high arrival rate is a stress case. The static case holds the call list still.

The table reports the median of three release runs for each percentile. The sequence was baseline, changed, changed, baseline, baseline, changed. Both executables used the same benchmark source. A background build was running. Use the larger effects as leads and treat small differences as noise.

| Initial rows | Arrival per frame | Before p50 / p95 ms | After p50 / p95 ms |
| ---: | --- | ---: | ---: |
| 100 | None | 1.528 / 1.713 | 1.624 / 1.805 |
| 100 | One | 1.787 / 2.114 | 1.453 / 1.795 |
| 2,000 | None | 1.563 / 1.825 | 1.613 / 1.788 |
| 2,000 | One | 3.959 / 4.452 | 1.710 / 2.039 |

The changing 2,000-row workload used about 54% less CPU frame time at p95. The [live search benchmark](../../crates/rusty-air-sdr-calls/src/desk_tests.rs) isolates selection after each arrival, comparing every ID list with a fresh query. This separate package-optimized run measured p50 / p95 of 945.4 / 1,534.4 us before and 82.3 / 151.0 us after. Text matching now scales with changed rows for a stable query. Filtering and ordering still visit the history. See [bounds and invalidation](call-panel.md).

### Periodic speech program search

Before the change, applying the speech settings looked up a missing executable on the UI thread every second, even with transcription and captions disabled or pending consent. The settings panel could perform the same search every repaint. The [benchmark](../../crates/rusty-air-sdr-app/src/panels/audio/stt_tests.rs) times 100 consecutive calls to apply with a missing program on the host PATH. The first pair of runs measured these times.

| Speech settings | Before p50 / p95 ms | After p50 / p95 ms |
| --- | ---: | ---: |
| Disabled | 16.897 / 18.634 | 0.0016 / 0.0026 |
| Enabled | 17.496 / 19.393 | 0.0033 / 0.0039 |

A 60 Hz display has about 16.67 ms per frame. This periodic operation alone could consume that budget. The new measurements time UI submission and polling only. The [voice worker](../../crates/rusty-air-sdr-voice/src/program.rs) performs directory checks separately and retains one answer for three seconds per program. Measurements depend on the host and PATH contents. They exclude initial transcript loading and speech model discovery, which can still access disk synchronously.

### Bandwidth drag and live receivers

The [bandwidth test](../../crates/rusty-air-sdr-app/src/app/edge_mouse_tests.rs) moves the upper FM filter handle back and forth at 6x zoom. It checks every frame for a narrower filter and an unchanged view and tuned frequency. Receiver parameter acknowledgements occur outside the timer. One package-optimized run measured 2.304 / 2.718 ms p50 / p95 on the desktop and 0.512 / 0.701 ms in forced phone layout at the same window size. This measures the updated code only. The [gesture review](gesture-bounds.md) identifies repeated parameter copies worth checking under more complex modes.

All these CPU frame timings exclude GPU presentation, USB and live DSP. The separate native [radio backlog test](#radio-backlog) again cleared the Mini queue from a median 458,752 samples to zero, with no overflow and a median first read of 7.105 ms at 6 MS/s. The HF+ returned its first nonzero read after a median 65.823 ms at 768 kS/s. Mini bias was on for the external LNA. HF+ bias was off.

The [recording replay](tetra.md#why-the-first-row-had-no-replay) reproduced the missing stream with zero dropped whole-span blocks. The revised classification reported Signalling for slot 2 and Replay for slot 3. All 2,600 selections matched fresh results. This is a test of this recording with the installed codec.

### Reproduce the profile

Run from the Rust workspace. To measure the earlier implementation, apply only the benchmark functions to the baseline. The additional ignored tests run one at a time.

```shell
cargo test --offline --locked --release -p rusty-air-sdr-app --lib -- measure_call_frames --ignored --nocapture --test-threads=1
cargo test --locked --offline --config profile.test.package.rusty-air-sdr-calls.opt-level=2 -p rusty-air-sdr-calls --lib -- measure_live_search --ignored --nocapture --test-threads=1
cargo test --config profile.test.package.rusty-air-sdr-app.opt-level=2 --config profile.test.package.rusty-air-sdr-app.debug=0 --config profile.test.package.rusty-air-sdr-decodes.opt-level=2 --config profile.test.package.rusty-air-sdr-calls.opt-level=2 --offline --locked -p rusty-air-sdr-app --lib -- measure_bandwidth_frames measure_program_lookup --ignored --nocapture --test-threads=1
```

## Airspy sample loss

The live worker formerly waited up to five seconds on the initial sound output or a device change. The [queue](source-bounds.md) expires IQ older than 200 ms relative to new arrivals. In a [gated audio driver test](../../crates/rusty-air-sdr-engine/src/tests/audio.rs) the old receiver failed to advance and acknowledge an offset change before the gate opened. The revised worker passed at startup and again with a replacement device. Live reception and audio taps continue while the driver opens. The speaker starts with the current audio when ready. Initial file playback still waits for the speaker.

A separate [receive-only hardware test](../../crates/rusty-air-sdr-sdr/src/airspy/tests.rs) at 98 MHz deliberately paused the reader for 300 ms after two seconds of regular reads. It uses the default queue and keeps no recording. The exact loss count varies with transfer boundaries, the last read and scheduling.

| Radio | Rate | Samples read in 2 s | Steady warning | Expired after pause | Capacity loss | Driver reported |
|---|---:|---:|---|---:|---:|---:|
| Mini with bias on | 6 MS/s | 11,993,088 | None | 458,752 | 0 | 0 |
| HF+ with bias off | 912 kS/s | 1,816,832 | None | 90,240 | 0 | 0 |

The pause reproduces one failure mechanism on both devices. Earlier reports aggregated causes and cannot be assigned retrospectively. The counters measure what the reader and driver expose. They exclude startup queue loss before the first read and intentional retune clears. A zero driver count cannot rule out unreported upstream loss. A separate Mini retune test cleared a median backlog of 458,752 samples with zero drops, with a median 7.14 ms to the next nonzero read. HF+ took 66.68 ms at 768 kS/s. These timings do not establish when every in-flight transfer belongs to the new frequency.

The status bar counts audio drop events, including mixer truncation, separately within the count of consumer drops. Their units differ from IQ samples. Source notices identify expired IQ, capacity loss and losses reported by the device. Neither queue limit was raised. On a phone open Radio and expand Source to read the two types of warnings without hovering. The consumer total excludes separate tap queues such as the wide decoder and individual channel recording writers.

## Panel dispatch and live frames

Starting from 63fc68b4, the [dispatch benchmark](../../crates/rusty-air-sdr-app/src/app/frame_bench.rs) times 200 calls after ten warmups with 73 panels and Follow calls enabled. The comparison uses the test profile with the app, decodes and calls packages optimized at level 2. With a pending USB detector change to CW, median and p95 dispatch time fell from 118.3 and 149.0 microseconds to 6.6 and 7.7 microseconds. With no pending change, the same runs measured 18.2 and 19.2 before, 10.5 and 48.4 after. The no-edit tail was noisy under concurrent compilation. Saving settings in memory took a median 298 microseconds after the change. These numbers cover a small part of a frame and exclude disk writes.

The panel dispatcher now computes [common inputs](panel-bounds.md) once and borrows panel IDs. A [detector lookup](gesture-bounds.md) borrows the effective setting even during a pending edit. The [search plan](receiver-bounds.md) retains the active configuration independently of uncommitted edits. An unchanged frame avoids a deep copy of every known channel. If the control queue rejects an update the next tick retries the latest request.

A separate release run gave p50 / p95 times of 4.2 / 5.3 microseconds without a pending edit and 4.3 / 5.0 with one. The synthetic 65,536-bin release frame test measured p95 of 2.97 ms live, 2.47 ms tuning, 2.39 ms panning and 2.53 ms zooming.

The eight-second radio probe drives a muted FM receiver on 98 MHz and measures CPU time in egui at 1024 by 700, using a 16 ms target interval. It excludes GPU presentation, sleep and input-device latency. Startup time runs from engine creation to the first nonempty spectrum. Picture gaps include engine scheduling and frame sampling. The following run overlapped compilation. Both receivers reported zero audio and other consumer drops and no source warnings.

| Radio | Rate | First picture | Frames | CPU p50 / p95 / max ms | Longest picture gap |
|---|---:|---:|---:|---:|---:|
| Mini | 3 MS/s | 129 ms | 485 | 1.27 / 2.32 / 7.40 | 49 ms |
| HF+ | 912 kS/s | 222 ms | 471 | 1.39 / 2.10 / 13.10 | 64 ms |

With compilation and other test suites finished, the same eight-second runs measured p95 of 1.78 ms for Mini (485 frames, 5.49 ms maximum) and 1.53 ms for HF+ (479 frames, 4.49 ms maximum). Neither showed source warnings or consumer drops. The separate desktop launch exercises the graphics backend. Longer sessions, other modes and other sound devices may behave differently.

### Wide TETRA replay

The [whole-span test](../../crates/rusty-air-sdr-app/src/panels/audio/wide_call_tests.rs) used the 40.84-second 6 MS/s CS16 file at 391.447 MHz and the installed local speech codec. One row received only signalling. The other supplied 2.33 seconds of voice with a nonzero peak of 10,758. In the final run, all 2,626 cached timeline matches agreed with a fresh search. The p95 lookup times were 0.5 and 10.6 microseconds respectively.

An earlier run during compilation and parallel test suites dropped 350 blocks on the bounded [wide decoder input](../../crates/rusty-air-sdr-wide/src/worker.rs). The next run during compilation alone and the final run after builds ended both dropped zero blocks. All three produced the same replay result. These are tap-queue counts from a file, independent of Airspy input. Timing and build state varied, so this is evidence of overload sensitivity and does not isolate the exact scheduling cause.

### Reproduction

Run these probes serially with the appropriate devices available. The Mini test requires an explicit antenna power choice. The example uses the unpowered setting. Only set it to `on` for a compatible antenna path requiring bias power. The HF+ probe disables bias.

```powershell
cargo test --offline --locked --config profile.test.package.rusty-air-sdr-app.opt-level=2 --config profile.test.package.rusty-air-sdr-app.debug=0 --config profile.test.package.rusty-air-sdr-decodes.opt-level=2 --config profile.test.package.rusty-air-sdr-calls.opt-level=2 -p rusty-air-sdr-app --lib -- measure_panel_dispatch --ignored --nocapture --test-threads=1
$env:AIRSPY_TEST_BIAS = 'off'
cargo test --offline --locked --config profile.test.package.rusty-air-sdr-sdr.opt-level=2 -p rusty-air-sdr-sdr --lib -- measure_airspy --ignored --nocapture --test-threads=1
foreach ($device in 'mini','hf') {
    $env:AIRSPY_UI_DEVICE = $device
    cargo test --offline --locked --release -p rusty-air-sdr-app --lib -- measure_airspy_ui --ignored --nocapture --test-threads=1
}
```

## File replay under decoder pressure

The earlier 350-block loss happened between the engine and the wide decoder. This queue has a separate budget from radio input. The [engine](engine-bounds.md) now asks interested IQ taps how many samples they can accept before consuming a non-realtime source. The [wide tap](wide-bounds.md) accounts for both the sample budget and message slots, including a reset before the first block and the flush at the end. If the next block will not fit, the engine services commands, accepts decoded output and retries. The existing default queue size remains unchanged. File playback can fall behind wall time while the consumer is busy. A tap that never recovers can pause playback until removed or stopped. Live sources bypass admission.

All three tests below used the same 40.84-second 6 MS/s TETRA recording and the local codec. Timing includes startup, shutdown and a three-second drain period. The stress test restricted the replay process to a single logical CPU during other builds and tests, removed real-time pacing and limited the decoder input to 60,000 queued samples (10 ms) in two message slots. Normal replay used the default queue during concurrent compilation, live radio profiling and test runs.

| Case | Blocks sent | Reads deferred | Blocks lost | Samples lost | Elapsed | Timeline queries checked |
|---|---:|---:|---:|---:|---:|---:|
| Unpaced, 10 ms budget | 4,084 | 1,942 | 0 | 0 | 29.23 s | 1,077 |
| Paced, default budget under load | 4,084 | 27 | 0 | 0 | 46.12 s | 2,579 |
| Paced after compilation, release codec host | 4,084 | 0 | 0 | 0 | 43.94 s | 2,626 |

A deferred read is one unsuccessful poll before reading the file. Repeated polls can refer to the same block. All three runs produced one signalling-only row and one 2.33-second voice replay with peak 10,758. The [test](../../crates/rusty-air-sdr-app/src/panels/audio/wide_call_tests.rs) checks the two loss counters and compares cached and fresh timeline results. Set `CALLREC_STRESS=1` in addition to the normal [recording parameters](tetra.md) for the reduced budget and unpaced mode. CPU affinity is external to the test. A previous paced baseline restricted to one CPU alone also had zero drops. Scheduling varies, so use the deferred-read count to check whether a run exercised the limit.

The engine regression test keeps a file gate closed while issuing an offset command, then passes 4,013 samples in reads of at most 500. It also verifies that a live source never calls the gate. The wide tests cover reset and flush slots, sample limits, worker shutdown and unchanged drop counting for nonblocking sends. These checks target one input producer per decoder as used by the desktop. Multiple simultaneous producers can still race for a shared queue.

## UI work per update

The [scanner plan](scan-panel-bounds.md) compares borrowed channel keys before creating a command. An unchanged listener list and recorder reconciliation use constant additional storage with warm collections. A writer generation distinguishes a rearmed recording from its predecessor when an earlier stop request was refused. Retries cover rejection by the panel request queue. There is no downstream engine acknowledgement.

The [wide receiver panel](wide-panel-bounds.md) observes a new worker snapshot at most once. Repeated draws take constant work for quality tracking. A new publication marks current channels and removes missing ones in a pass over the meter table. Expected work is proportional to the channels plus table capacity. The previous pruning step could scan every channel for each meter. Smoothing now advances once per observed publication, independent of redraw count.

## Three-minute reception checks

Set `AIRSPY_UI_SECONDS=180` for the [live probe](../../crates/rusty-air-sdr-app/src/app/frame_bench.rs) described above. These muted FM tests used 98 MHz at the default rate for each device. The Mini used bias power. HF+ had bias disabled. The first two runs were consecutive. The Mini run overlapped replay stress, release compilation and several test suites. HF+ overlapped the remaining builds and tests. Background workload differed, so compare each run against the frame budget and drop counters, not as a ranking of the radios. The audio device still consumes frames while muted.

| Device | UI frames | CPU p50 / p95 / p99 ms | Frames over 16 ms | Longest spectrum gap | Audio drops | IQ warnings |
|---|---:|---:|---:|---:|---:|---|
| Mini, 3 MS/s, loaded | 10,780 | 1.64 / 2.81 / 6.76 | 12 | 314 ms | 38 | None |
| HF+, 912 kS/s | 11,038 | 1.32 / 2.03 / 2.30 | 0 | 52 ms | 0 | None |
| Mini, 3 MS/s, builds and tests stopped | 11,052 | 1.30 / 1.68 / 1.89 | 0 | 50 ms | 0 | None |

No other consumer drops appeared. A frame duration measures egui CPU work. Spectrum gaps measure how long the UI went between new pictures. Neither is a count of failed radio reads. The Mini under heavy load showed a 314 ms picture gap and audio loss, with a maximum CPU frame of 34.19 ms. The [live audio path](../../crates/rusty-air-sdr-engine/src/worker/playback.rs) can discard audio when output gets too far behind. These counters do not prove that the picture gap and audio drops happened at the same time. The quiet run rules out continuous loss on that run only. The file replay change does not prevent live audio overruns.

The separate synthetic 65,536-bin UI run in the optimized test profile measured p95 of 3.38 ms live, 3.26 ms tuning, 3.24 ms panning and 3.23 ms zooming. Pending detector dispatch took a median 4.0 microseconds. Comparing these values to a full release build requires matching profiles, hardware and workload.
