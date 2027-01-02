# RustyAirSDR service and algorithm review

**Run the desktop app normally for the lowest overhead.** The optional [local services](services.md) isolate release lookup and whole-spectrum transponder detection. Even without separate processes, both requests execute away from the UI thread. No live samples cross these two interfaces. There is no change to the remote radio server's wire protocol.

## What was examined

| Review | Scope |
|---|---|
| [Tuning and bandwidth](channel.md) | Core tuning, drag bounds, sidebands, filter settings and registry costs |
| [Radio processing](radio.md) | Signal chain, audio, FEC, scans, channelization and bearing estimates |
| [Receiver stages](receiver-modes.md) | 67 mode packages, two named source anchors per package, plus built-ins and registry operations |
| [TETRA call audio](tetra.md) | Voice selection, codec output, whole-span routing, replay limits and verification |
| [Platform](platform.md) | Rendering, hardware adapters, network data paths, storage, plugins and CLI |
| [Media](media.md) | Codecs, voice, video generation, transmit, geography, propagation and amateur radio |
| [Protocol helpers](protocols.md) | 29 sibling packages, including four absent from the app lockfile |
| [Service contracts and measurements](services.md) | Framing, costs, limits, deployment, smoke timings and rollback |

The [package index](packages.tsv) covers all 40 main crates, 67 ported packages and 29 helper packages. The [mode index](modes.tsv) accounts for all 409 catalog IDs. There are 4,144 Rust files under package source directories, with 40,018 source lines matching function declarations. Those counts include tests and conditional code. A package link points to a review of selected algorithms within it. It does **not** certify every function, branch, generated mode, optional plugin or third-party library. The legacy C++ tree is outside the active application. A complete per-algorithm audit remains open.

Here **Big O** bounds work per operation. **Big M** means an asymptotic bound on peak live memory, also expressed using O notation. Each section defines its own input dimensions. Variable names are local to the table. Bounds count fixed-size elements unless bytes are specified. Include the maximum simultaneous capacity of buffers and queues when sizing a deployment. Constant-time operations on fixed-width fields can still have large constants. Bounds alone cannot diagnose the observed lag.

## Weighted decisions

Weights for these changes reflect the reported lag and the need for independent controls. Rate 1–5, higher is better. L is responsiveness or real-time safety (35%), M is memory efficiency (20%), S is separation or isolation (25%), and V is migration safety and ease of verification (20%). Score = 0.35 L + 0.20 M + 0.25 S + 0.20 V. These are engineering judgments. Measurements and byte counts are identified separately. Individual subject reports also rank future experiments within that subject using their stated weights.

| Decision | L | M | S | V | Score / 5 | Evidence and cost |
|---|---:|---:|---:|---:|---:|---|
| Keep sample processing local, separate tuning and passband decisions from egui | 5 | 4 | 5 | 4 | 4.60 | Avoids IPC in a pointer event and removes temporary labels from reach calculation. Core and mode APIs must stay consistent. |
| Move snapshot work to a single background job, draw 12 results per page | 5 | 4 | 5 | 4 | 4.60 | Bounds per-frame row work. One owned snapshot and worker start per request. The original RF centre stays with the result. |
| Sample bearing pairs by rank and mark refit indices directly | 4 | 5 | 3 | 5 | 4.15 | The robust solver sheds quadratic storage. Seeded draw parity is tested. Small inputs retain enumeration. |
| Remove the unused KAWS timing sort | 4 | 4 | 3 | 5 | 3.95 | Eliminates a temporary vector and sort, with fixed normalization unchanged. Compiler-dependent speed benefit. |
| Separate update policy and network code, keep user-triggered lookup | 3 | 4 | 5 | 5 | 4.10 | The former lookup was already threaded. No expected live-radio CPU saving. Version and release logic can be tested without the app. |
| Provide optional analysis and update processes with bounded loopback transport | 3 | 3 | 5 | 3 | 3.50 | Strong process isolation. Adds startup, serialized bytes, local trust assumptions and independent configuration. Direct detector was faster in the smoke test. |
| Keep wide TETRA replay on a bounded recorder queue | 5 | 3 | 5 | 4 | 4.40 | Separate route per channel, slot and transmission. Drops audio on overflow. See [replay limits](tetra.md). |
| Page the TETRA timeline and sample retained waveforms | 5 | 5 | 4 | 4 | 4.55 | At most eight lanes per page. Short transients can fall between sampled points. |
| Expose basic-link and short-data counters in the cell table | 4 | 5 | 4 | 5 | 4.40 | Fixed counters per receiver. More table updates when protocol units arrive. |
| Reuse equal history rows and binary-search monotone call IDs | 5 | 4 | 4 | 4 | 4.35 | Avoids repeated deep copies. Shifts need temporary storage. Filters and merging still scan the input. |
| Keep a running count of retained samples | 5 | 5 | 4 | 4 | 4.55 | Constant-time normal budget check. Over-limit eviction and replay publication still scan. |
| Separate stream selection and borrow route names until a change | 4 | 4 | 5 | 4 | 4.25 | No per-call key vector. The scratch route map still allocates. |
| Split the live DSP chain into network services per stage, deferred | 1 | 1 | 5 | 1 | 2.00 | Adds queue jitter and copies at every stage. At 1.475 MS/s each f32 complex stream alone is 11.8 MB/s. No measured benefit to justify deployment. |

## Independent review

| Workstream | Worker | Supervisor | Outcome |
|---|---|---|---|
| Mode costs | modes | modes_review | Checked 134 package anchors, 409 unique IDs and costs including WSJT memory. |
| Receiver logic | receiver_logic | receiver_review | Restored the complete hint drawing block during integration, clamped a fractional viewport and tested it. |
| Protocol helpers | protocols | protocols_review | Corrected acquisition storage and documented the removed KAWS sort. |
| Media | media | media_review | Corrected spectral-mask memory and added ADIF duplicate work. |
| Platform | platform | platform_review | Checked waterfall, SpyServer, WebSocket and batch storage dimensions. |

**Standards review.** The receiver supervisor reviewed changes against the repository rules and UI guidance. Both services expose attribution through help. The transponder action explains disabled state, keeps errors local and uses a compact phone result. Service startup parsing is shared. A Windows phone test scrolls to the plugin checkbox before clicking it.

**Spec review.** The mode supervisor reviewed service boundaries, code coverage and responsiveness separately. Review led to paged results, an update wire fixture, and explicit source deployment instructions. Remaining coupling includes widget gesture state, application orchestration, scanner and receiver lifecycle, and presentation-specific transforms. The current design is a hybrid. The app can operate independently of both services.

## Reproduction and next measurements

From `rusty-air-sdr`, Python 3.10+ with no third-party dependencies can regenerate the index.

```text
python tools/algorithm_inventory.py
python tools/algorithm_inventory.py --symbols functions.tsv
python tools/algorithm_inventory.py --write
```

Default checks the catalog and package index. Optional symbol output lists file, line and function name. The last command updates the tracked counts after a review. Columns count lines containing selected ordering, container movement, buffer growth and blocking calls. These are search aids. The lexical scan does not follow calls, expand macros, resolve traits, distinguish test configuration or infer runtime costs. Identical counts can conceal behavior changes. Check diffs alongside the index.

```text
cargo test --locked -p rusty-air-sdr-core -p rusty-air-sdr-analysis -p rusty-air-sdr-ipc -p rusty-air-sdr-updates
cargo test --locked -p rusty-air-sdr-modes -p rusty-air-sdr-sdr --lib -- channel_width:: channel_edges:: spyserver::
cargo test --locked -p rusty-air-sdr-tools --no-default-features --lib -- df::position
cargo test --locked --release --manifest-path ../rust/Cargo.toml -p rusty_air_sdr_kaws --lib --test lattice_smoke --test burst_smoke
cargo test --locked -p rusty-air-sdr-app --lib -- identifier_tests mouse_tests mobile_tests spyserver widgets::source_tests dense_spectrum --test-threads=4
```

For sustained lag, replay the same capture at the same rate, display size, FFT, mode set and zoom on optimized builds. Record frame p50/p95/p99, audio underruns, lost sample counts, radio block durations, waterfall texture upload bytes and peak working set. Separate idle, active dragging, retune, full-span scanning and concurrent decoding. Compare direct and process deployment during identical searches. A short request measurement cannot replace that profile.
