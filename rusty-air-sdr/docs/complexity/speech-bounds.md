# Speech, transcript and caption costs

The [register](../../tools/speech_bounds.py) covers 159 production bodies under the speech, transcript, caption, model and segmentation modules of [voice](../../crates/rusty-air-sdr-voice/src). Two speech trait signatures have no body. [Recorder and speech panels](recorder-bounds.md) covers the program lookup and UI side. The bounds describe local code and its stated dependencies. No timing or memory measurements are implied.

## Dimensions

Time counts work per invocation. Peak M counts additional simultaneous storage including output, temporary copies and newly retained allocations. Count pre-existing state separately. Work for a persistent worker is per message, wake or job. Add costs over all iterations for a run and include simultaneous workers in a process memory budget. Use dimensions of at least one. Include both old and new data when a call replaces or grows a buffer.

| Symbol | Quantity |
| --- | --- |
| W, T | Maximum byte length of an involved row, text, query, path, setting, language, identifier or error, including formatted values. For repetition testing W includes the total normalized token bytes plus token count. T counts query or speech tokens. |
| R, V, C, Q | R counts relevant rows, routes or cues, including old vectors that can be moved or released and old caption cues on the last shared reference. V counts returned or emitted rows. C counts newly split sentences. Q counts queued or pending items, including storage that grows or is cleared. |
| N, B, K | Input audio scalars including stereo conversion, samples per block and number of complete blocks processed. For WAV output N includes padding to at least 16,000 samples. |
| P, S, E, Y | Maximum pre-roll samples, segment samples, envelope points and resampled samples for one segment. Include capacity involved in reallocation. |
| H, F | Maximum source map capacity and number of emitted segments including a possible flush on rate change. |
| D, X | Entries enumerated in a directory and total bytes of JSON, transcript file or downloaded data. Count invalid and discarded input. |
| A, O, L | Argument count and bytes across all substitution stages including per-argument path conversions, bytes read from stdout including by a detached reader after a timeout, and iterations of a wait or polling loop. |
| I, J | Total work and peak extra memory at delegated boundaries. Include file and system services, application callbacks, channel operations, dynamic engine calls, native conversions, thread and child process handling, callsign recognition and final releases of opaque objects. Count all invocations, including callbacks retaining audio. Separately scheduled work after dispatch is reported under the corresponding worker. |

Assume geometric buffer growth, expected hash operations, fixed-width numeric operations, constant allocator bookkeeping for raw buffers, linear text conversion and linear substring search. Stable sorting includes temporary storage. Lock acquisition and atomics use nominal constant local work. Contention, sleeps, scheduling, filesystems and subprocess waits can dominate elapsed time. No finite latency guarantee follows from these bounds.

| Register abbreviation | Time | Peak M |
| --- | --- | --- |
| StoreT, StoreM | (R + Q) W + I | R W + Q + J |
| ExportT, ExportM | R log(R + 2) + R W | R W |
| CutT, CutM | H + Q + N + (K + 1)(B + P + S + E + Y) + F + I | H + Q + B + P + S + E + F Y + J |
| ProcessT, ProcessM | W T + I | W + T + J |
| PublishT, PublishM | StoreT + W + I | StoreM + W + J |

## Costs that affect responsiveness

- [Segmentation](../../crates/rusty-air-sdr-voice/src/segmenter/mod.rs) takes blocks near 20 ms. The noise floor scans at most 100 values. During quiet input a front drain shifts the surviving pre-roll each block. A segment vector growth may copy S samples. The envelope evaluates 99 frequencies per point, from 0.5 to 25 Hz at 0.25 Hz spacing. The streaming path limits the envelope to 4,000 points. Resampling uses up to 24 taps per output. A segment callback can retain multiple results.
- [Audio taps](../../crates/rusty-air-sdr-voice/src/transcribe/tap.rs) can recheck routes and allocate converted audio before a nonblocking send. The [worker](../../crates/rusty-air-sdr-voice/src/transcribe/transcriber.rs) has 256 incoming message slots and a separate configurable job limit. Map scans include capacity. Crossing 64 sources triggers removal of inactive peers, so more than 64 active sources can survive. Per-source buffers and queued audio accumulate across messages. The cutter can hold F entire results before publishing. The cutter waits up to 50 ms per idle receive and the speech worker polls its condition every 100 ms while idle. A stop joins workers and can wait for external work.
- Processing calls the selected engine once and can call it again for translation. [Repetition filtering](../../crates/rusty-air-sdr-voice/src/transcribe/filter.rs) tests phrases one through eight tokens long. Repeated number words can rescan the remaining suffix at each starting index because a numeric run is exempt from deletion and advances just one token. This can take quadratic time for fixed-length tokens. The filter stores one flag per token. Publication may use a resolver per detected call sign and a final notification callback.
- [External commands](../../crates/rusty-air-sdr-voice/src/transcribe/engine.rs) can expand placeholders successively. Output is read into a string on a separate thread. A process timeout limits polling but cannot bound output size or force an inherited pipe to close. [Whisper](../../crates/rusty-air-sdr-voice/src/transcribe/whisper_cli.rs) can hold stdout and the entire JSON response together. JSON bounds allow logarithmic object insertion with comparison work charged to incoming key bytes, linear decoding of ordinary values and bounded parser nesting. Known fixed-schema objects have a constant number of fields.
- [Transcript storage](../../crates/rusty-air-sdr-voice/src/transcript/mod.rs) holds its mutex during search, attachment and file updates. Attaching reads the entire file and materializes decoded rows before trimming. Retention limits do not cap this peak. Adding a row can retry the waiting queue and rewrite all surviving entries after exceeding the limit by more than its integer tenth. A search can scan every row for every query term even with a small result limit. [Exports](../../crates/rusty-air-sdr-voice/src/transcript/export.rs) sort references by time and ID, then allocate output. JSON export can also keep all encoded lines during the final join.
- [Caption splitting](../../crates/rusty-air-sdr-voice/src/captions/mod.rs) advances through UTF-8 boundaries. Each long-line search consumes a comparable span and vector growth is amortized over the split. [The track](../../crates/rusty-air-sdr-voice/src/captions/track.rs) partitions translation fragments and clones the language per cue. Crossing 4,000 cues drains 1,000 only once per addition. A large input can exceed that threshold. Visible captions scan from the end. Full export holds the track mutex while formatting.
- [Model selection](../../crates/rusty-air-sdr-voice/src/models.rs) tests a fixed catalog of six. Fallback enumeration sorts local names with string comparisons. Metadata checks and fallback enumeration remain synchronous in the caller. The download worker streams through a 64 KiB buffer. External client buffers count in J. The partial file can occupy model-sized disk space.

For profiling, isolate transcript attachment from steady-state updates and measure the missing-model case separately from a selected installed model. A fast rendering benchmark with these paths inactive cannot rule out stalls when the speech panel checks availability.
