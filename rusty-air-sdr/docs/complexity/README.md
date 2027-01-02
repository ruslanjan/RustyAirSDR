# RustyAirSDR service and algorithm review

**Run the desktop app normally for the lowest overhead.** The optional [local services](services.md) isolate release lookup, transponder detection and CSV generation. Run **rustyairsdr-stack.exe** with all five binaries together for managed startup and shutdown on a trusted single-user machine. These endpoints use unauthenticated loopback. Exported text can include private identifiers and notes. The default desktop app runs the same workers in process. The [call history model](../../crates/rusty-air-sdr-calls/src/lib.rs) and [live decode and text model](../../crates/rusty-air-sdr-decodes/src/lib.rs) are independent of egui. Live samples stay local to the engine. There is no change to the remote radio server's wire protocol.

## What was examined

| Review | Scope |
|---|---|
| [Function register](function-audit.md) and [coverage](coverage.tsv) | Manual bounds, conditional rules, unresolved dependencies and counts by package |
| [Lag measurements](responsiveness.md) | Decode search, live text, recording filters, detector, zoom, audio batches and shutdown |
| [Live decodes and text](decode-bounds.md) | Headless history, bounded incremental filter, output widgets, export and parameter handling |
| [Recording library](library-bounds.md) | Catalog, note changes, file discovery and desktop and phone rendering |
| [Input sources](source-bounds.md) and [storage](store-bounds.md) | File and network inputs, simulated sources, sessions, queries, background writes and shutdown |
| [Application flow](flow-bounds.md) | Desktop, phone, engine settings synchronization and RF geometry |
| [Engine](engine-bounds.md) and [audio](audio-bounds.md) | Source and receiver work, audio callbacks, storage, recording and queues |
| [Spectrum display](display-bounds.md) and [whole-span receivers](wide-bounds.md) | Resolution policy, histories, classifiers, channels and automatic scanning |
| [Core](core-bounds.md) and [DSP](dsp-bounds.md) | Data structures, tuning, filters, spectral analysis and demodulation |
| [FEC and TETRA signalling](voice-bounds.md) | Correction algorithms and the sibling protocol library |
| [Call history and IPC](service-bounds.md) and [reports](reports.md) | History, routes, CSV processing, launcher and transport |
| [Tuning and bandwidth](channel.md) | Core tuning, drag bounds, sidebands, filter settings and registry costs |
| [Radio processing](radio.md) | Signal chain, audio, FEC, scans, channelization and bearing estimates |
| [Built-in receivers](modes-bounds.md) and [ported stages](receiver-modes.md) | 67 mode packages, two named source anchors per package, plus built-ins and registry operations |
| [Live UI profile](responsiveness.md#live-ui-profile) | Speech program lookup, changing call lists and bandwidth drags |
| [Responsiveness tests](responsiveness.md#retuning-and-call-history-measurements) | Real radio retuning, timeline reuse and whole-span replay measurements |
| [Speech and caption costs](speech-bounds.md) | Transcription, segmentation, model management, transcripts and captions |
| [Recorder panels](recorder-bounds.md) | Recorder queues, speech program checks, caption controls and playback |
| [Voice monitor](monitor-bounds.md) | Audio tap, clip memory, conversations and callsign processing |
| [Scan channels and source controls](scan-panel-bounds.md) | Scanner, channel recording, radio settings and diagnostics |
| [Mode and gain controls](picker-bounds.md) | Mode search, favourites, inline lists and manual gain controls |
| [Wide receiver panels](wide-panel-bounds.md) | Status sampling, channel controls and identification |
| [Panel dispatch](panel-bounds.md) and [receiver controls](receiver-bounds.md) | Panel inputs, requests, storage, engine access, whole-span search and call following |
| [Tuning and gestures](gesture-bounds.md) | Bandwidth drags, parameter updates, tuner and CPU reporting |
| [Voice codecs](codec-bounds.md) | Loading, sample conversion, worker communication and blocking calls |
| [Airspy and HydraSDR](radio-bounds.md) | USB, native conversion, shared streaming, retuning and radio control |
| [TETRA receiver](tetra-bounds.md) and [Calls panel](call-panel.md) | Receiver work, shared call selection, rendering and replay |
| [TETRA call audio](tetra.md) | Voice selection, codec output, whole-span routing, replay limits and verification |
| [Platform](platform.md) | Rendering, hardware adapters, network data paths, storage, plugins and CLI |
| [Media](media.md) | Codecs, voice, video generation, transmit, geography, propagation and amateur radio |
| [Protocol helpers](protocols.md) | 29 sibling packages, including four absent from the app lockfile |
| [Service contracts and measurements](services.md) | Framing, costs, limits, deployment, smoke timings and rollback |

The [package index](packages.tsv) covers all 43 main crates, 67 ported packages and 29 helper packages. The [mode index](modes.tsv) accounts for all 409 catalog IDs. There are 4,172 Rust files under package source directories, with 40,164 source lines matching function declarations. Those counts include tests and conditional code. A package link points to a review of selected algorithms within it. It does **not** certify every function, branch, generated mode, optional plugin or third-party library. The legacy C++ tree is outside the active application. A complete per-algorithm audit remains open.

The token-based register finds 40,185 sites, including multiple declarations on one line. Of 32,401 production candidates, 255 are declarations without a body. The remaining 32,146 comprise 4,581 individually reviewed bodies, 187 conditional primitive cases and 27,378 open bodies. Reviews of algorithm families above can cover a subset of paths through those open bodies. Test code accounts for another 7,784 sites.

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
| Move call state, ingestion and replay routing into a headless crate | 4 | 4 | 5 | 4 | 4.25 | No UI dependency or IPC on live events. Requires a stable Rust API for the app. |
| Move CSV formatting and atomic writes to background jobs | 5 | 3 | 5 | 4 | 4.40 | Snapshot copies and final CSV coexist. At most one outstanding export per panel. |
| Offer the CSV formatter as a separate process | 3 | 3 | 5 | 3 | 3.50 | The destination stays private. Export contents cross loopback, subject to message limits. |
| Manage three optional services with one launcher | 3 | 3 | 5 | 4 | 3.70 | Startup and shutdown checks require extra processes. No background restarts. |
| Track reviewed function costs, reopen changed bodies and provide a searchable report | 3 | 4 | 5 | 4 | 3.90 | Offline only. A token change invalidates a local review. Callee changes still require inspection. |
| Index possible comb teeth in the detector | 5 | 3 | 4 | 4 | 4.15 | Extra table per dense search. Preserves centre and tolerance tests. |
| Separate live zoom policy and defer history expansion during motion | 5 | 4 | 5 | 4 | 4.60 | Lower texture traffic during motion. A settled view gets a final redraw after 120 ms. |
| Process recorder batches in place and finalize a full file without recursion | 4 | 5 | 4 | 5 | 4.40 | Pre-roll still owns queued blocks. Tests verify chunk boundaries and rollover. |
| Compute the FSK energy threshold once per candidate pair | 4 | 5 | 3 | 5 | 4.15 | Removes repeated allocation and selection with unchanged sample comparisons. |
| Wait for the whole-span stop request to enter a busy queue | 4 | 5 | 4 | 4 | 4.20 | Normal commands remain nonblocking. Shutdown waits for the worker to make progress. |
| Synchronize active engine settings and compare the current parameter map by reference | 5 | 5 | 4 | 4 | 4.55 | Unchanged frames avoid a deep copy of every saved mode. Changed parameters still require an owned update. |
| Separate RF view calculations, startup options and identifier tap handling | 3 | 4 | 5 | 5 | 4.10 | Keeps command-line, sample geometry and worker plumbing outside the rendering methods. No IPC or extra runtime buffers. |
| Move live decode history to a headless crate and scan newest rows first | 5 | 4 | 5 | 4 | 4.60 | Less work per arrival. A first text search builds keys on demand and older results arrive over multiple repaints. |
| Retain a sliding UTF-8 text window and move text to panels | 5 | 4 | 5 | 4 | 4.60 | Bounds repeated scans and avoids a copy per message. Holds up to 64 KiB of expired text per channel before compaction. |
| Cache recording matches and probe candidates newest first | 4 | 4 | 4 | 4 | 4.00 | Removes repeated row clones. The directory scan and note loading can still block. |
| Deliver the history stop request before joining | 4 | 5 | 4 | 4 | 4.20 | Avoids losing Stop during a slow write. Still waits for the writer to progress. |
| Clear stale Airspy and HydraSDR samples after a successful frequency change | 5 | 4 | 4 | 4 | 4.35 | Avoids decoding queued data as a new band. A read may wait for a new transfer. Already submitted USB transfers can span the change. |
| Move speech program lookup off the UI thread | 5 | 4 | 5 | 4 | 4.60 | Skips the disabled check. Two lazy workers allow independent program choices. Availability can lag installation by a refresh interval. |
| Retain text matches across new call events | 5 | 3 | 5 | 4 | 4.40 | Avoids rebuilding unrelated searchable strings. Holds a table per history for one query, with expected constant-time lookup per row. |
| Share reception evidence between timeline and details | 3 | 5 | 5 | 5 | 4.30 | Keeps one flag after release and explains a missing stream without labelling it as recorded voice. |
| Count accepted monitor blocks and guard clip resets | 4 | 5 | 4 | 5 | 4.40 | Corrects queue accounting. An overlapping restart can reject a clip snapshot to avoid returning a stale range. |
| Reuse filtered call order and separate timeline geometry | 5 | 4 | 5 | 4 | 4.60 | Shares one immutable ID slice across frames. The query is rebuilt on relevant edits and active transitions. Row counts and drawing still require work. |
| Poll speaker startup while receiving live IQ | 5 | 5 | 5 | 4 | 4.80 | The receiver keeps running during output changes. Live speaker sound starts when the driver is ready. |
| Dispatch one panel context and borrow the effective detector | 4 | 5 | 4 | 5 | 4.40 | Avoids repeated parameter copies. Panels that close have their open flag removed after dispatch. |
| Separate the wide search plan from panel edits | 4 | 5 | 5 | 4 | 4.45 | Unchanged frames skip known-channel copies. Only the latest rejected request retries. |
| Report IQ loss by cause and audio drops separately | 3 | 5 | 4 | 5 | 4.05 | Two bounded counters identify capacity and age losses. Drivers vary in which hardware losses they can report. |
| Check wide decoder capacity before reading file IQ | 5 | 5 | 5 | 4 | 4.80 | Keeps the default sample budget and lets commands through. Overload extends file playback time. Live IQ can still drop. |
| Keep recorder state and listener plans outside scan rendering | 4 | 5 | 5 | 4 | 4.45 | Avoids rebuilding unchanged writer lists and commands. Still scans configured channels. |
| Update quality once per published bank snapshot | 4 | 4 | 5 | 4 | 4.25 | Decouples smoothing from repaint frequency. A weak reference holds the old allocation header. |
| Split the live DSP chain into network services per stage, deferred | 1 | 1 | 5 | 1 | 2.00 | Adds queue jitter and copies at every stage. At 1.475 MS/s each f32 complex stream alone is 11.8 MB/s. No measured benefit to justify deployment. |

## Independent review

| Workstream | Worker | Supervisor | Outcome |
|---|---|---|---|
| Mode costs | modes | modes_review | Checked 134 package anchors, 409 unique IDs and costs including WSJT memory. |
| Receiver logic | receiver_logic | receiver_review | Restored the complete hint drawing block during integration, clamped a fractional viewport and tested it. |
| Protocol helpers | protocols | protocols_review | Corrected acquisition storage and documented the removed KAWS sort. |
| Media | media | media_review | Corrected spectral-mask memory and added ADIF duplicate work. |
| Platform | platform | platform_review | Checked waterfall, SpyServer, WebSocket and batch storage dimensions. |
| History optimisation | call_lookup | call_lookup_review | Checked ordered lookup and replay buffer accounting. |
| CSV reports | reports | reports_review | Checked empty exports, failure handling and atomic writes. |
| Managed launcher | stack | stack_review | Checked managed child lifetime, startup and failure paths. |
| Function register | algorithm_index | algorithm_review | Tested source parsing, conditional cost rules and review invalidation. |
| History, reports and IPC estimates | call_costs | call_costs_review | Verified 84 production bodies and review invalidation. |
| DSP and workers | dsp_audit | dsp_review | Verified 369 DSP bodies and reviewed 31 analysis and release operations. Accounted for SSB filter taps. |
| Core estimates | core_costs | core_review | Verified 145 bodies and invalidation after edits. Clarified callback and filesystem assumptions. |
| Signalling and FEC estimates | voice_bounds | voice_review | Covers the sibling TETRA package and FEC crate. |
| Engine costs | engine_costs | engine_supervisor | Checked callbacks, shared state, device discovery and queue lifetimes. |
| Zoom rendering | waterfall | waterfall_supervisor | Checked invalidation, frame measurements and detector equivalence. |
| Audio costs | audio_costs | audio_supervisor | Verified the recorder batch and full-file fixes, retention and backend costs. |
| Display costs | waterfall_bounds | display_supervisor | Checked whole-band and finer history storage and per-frame costs. |
| Whole-span costs | wide_bounds | wide_supervisor | Reviewed automatic identification, dispatch and worker shutdown. |
| Application flow | app_flow | app_flow_supervisor | Investigated per-frame settings clones and checked dispatch and geometry. |
| Live output model | integration | decode_supervisor | Verified search state, 32-bit ID gaps, text retention and 62 cost entries. |
| Recording library | recordings | recordings_supervisor | Checked directory timestamps, filter invalidation, row ordering and 30 costs. |
| Source costs | source_costs | source_supervisor | Checked 249 bodies, callback work and stalls on input changes. |
| Storage costs | store_costs | store_supervisor | Checked 403 bodies, the full-queue shutdown case and storage waits. |
| Built-in receivers | modes_costs | modes_supervisor | Checked registry and built-in receiver work, including multiple passes over retained messages and signals. |
| Recorder and program lookup | recorder_costs | recorder_supervisor | Verified 223 function bodies, reviewed queue risks and traced the signalling-only TETRA case. |
| Speech, captions and transcripts | speech_costs | speech_supervisor | Verified 159 function bodies and reviewed lookup lifecycle and call query invalidation. |
| Monitor and clip memory | monitor_costs | monitor_supervisor | Verified 134 function bodies, pending message counts and clip restart handling. |
| Scan channels and radio controls | scan_costs | scan_supervisor | Checked channel lookup, recording queues, shutdown and source diagnostics. |
| Scanner recorder state | scan_logic | scan_logic_supervisor | Checked 72 bodies including writer replacement and staged requests. |
| Mode choice and gain stages | picker_costs | picker_supervisor | Mode lookups, filtering and receiver controls. |
| Wide receivers and identification | wide_audit | wide_audit_supervisor | Checked 45 bodies, status lifetime and replay flow control. |
| Panel dispatch | panel_costs | panel_supervisor | Verified 127 bodies, deferred closure and shared input costs. |
| Receiver and search controls | receiver_costs | receiver_supervisor | Verified 37 bodies, worker retry logic and detector borrowing. |
| Gesture and tuning controls | gesture_costs | gesture_supervisor | Verified 64 function bodies and identified repeated parameter copies during drags. |
| Voice codecs | codec_costs | codec_supervisor | Verified 94 production functions and individually tested change detection. |
| Radio input | radio_costs | radio_supervisor | Checked 387 radio functions, shared driver behaviour and retuning. |
| Timeline and call selection | integration | call_supervisor | Checked invalidation, annotation edits, duration ordering and waveform boundaries. |
| TETRA receiver | tetra_costs | tetra_supervisor | Checked the receiver's processing stages, buffers and latency terms. |

**Standards review.** The receiver supervisor reviewed changes against the repository rules and UI guidance. Analysis and updates expose attribution through help. The transponder action explains disabled state, keeps errors local and uses a compact phone result. Service startup parsing is shared. A Windows phone test scrolls to the plugin checkbox before clicking it.

**Spec review.** The mode supervisor reviewed service boundaries, code coverage and responsiveness separately. Review led to paged results, an update wire fixture, and explicit source deployment instructions. Remaining coupling includes widget gesture state, application orchestration, scanner and receiver lifecycle, and presentation-specific transforms. The current design is a hybrid. The app can operate independently of all three services.

## Reproduction and next measurements

From `rusty-air-sdr`, Python 3.10+ with no third-party dependencies can regenerate the index.

```text
python tools/algorithm_inventory.py
python tools/algorithm_inventory.py --symbols functions.tsv
python tools/algorithm_inventory.py --write
python -B tools/test_function_audit.py
python -B tools/function_audit.py --check --coverage docs/complexity/coverage.tsv --output ../../RustyAirSDR-functions.tsv
python -B tools/cost_dashboard.py ../../RustyAirSDR-functions.tsv ../../RustyAirSDR-costs.html
```

Default checks the catalog and package index. Optional symbol output lists file, line and function name. Use --write to update the package index. The final two commands rebuild function coverage and a self-contained, searchable HTML report. Select the document beside a bound for the definitions and assumptions behind it. Columns count lines containing selected ordering, container movement, buffer growth and blocking calls. These are search aids. The lexical scan does not follow calls, expand macros, resolve traits, distinguish test configuration or infer runtime costs. Identical counts can conceal behavior changes. Check diffs alongside the index.

```text
cargo test --locked -p rusty-air-sdr-decodes -p rusty-air-sdr-source -p rusty-air-sdr-store --lib
cargo test --locked -p rusty-air-sdr-core -p rusty-air-sdr-calls -p rusty-air-sdr-reports -p rusty-air-sdr-analysis -p rusty-air-sdr-ipc -p rusty-air-sdr-updates
cargo test --locked -p rusty-air-sdr-modes -p rusty-air-sdr-sdr --lib -- channel_width:: channel_edges:: spyserver::
cargo test --locked -p rusty-air-sdr-tools --no-default-features --lib -- df::position
cargo test --locked --release --manifest-path ../rust/Cargo.toml -p rusty_air_sdr_kaws --lib --test lattice_smoke --test burst_smoke
cargo test --locked -p rusty-air-sdr-app --lib -- identifier_tests mouse_tests mobile_tests spyserver widgets::source_tests dense_spectrum --test-threads=4
```

For sustained lag, replay the same capture at the same rate, display size, FFT, mode set and zoom on optimized builds. Record frame p50/p95/p99, audio underruns, lost sample counts, radio block durations, waterfall texture upload bytes and peak working set. Separate idle, active dragging, retune, full-span scanning and concurrent decoding. Compare direct and process deployment during identical searches. A short request measurement cannot replace that profile.
