# Recorder, playback and speech panels

The [review register](../../tools/recorder_bounds.py) covers the [audio panels](../../crates/rusty-air-sdr-app/src/panels/audio). Five tape helpers already have bounds in the [function audit](function-audit.md). The recording browser and its catalog use the [library register](library-bounds.md).

## Reading the bounds

Time counts work in one call, including closures invoked during the call. Peak M counts additional simultaneously live storage, including new output and retained state. A borrowed slice, a channel move or another reference to shared audio does not duplicate the samples. Account for retained allocations separately when budgeting process memory. Use expected hash operations including string hashing, geometric vector growth, constant allocator bookkeeping for raw buffers, fixed-width numeric formatting and linear string case conversion and substring search. The mode registry is warm. Fixed program tables such as the four IQ formats, codec list and caption standards have bounded entries and key lengths.

All dimensions include a floor of one. Count old and new values where relevant, including dropped entries and spare capacity when a table is traversed.

| Symbol | Scope |
| --- | --- |
| W, S, G | Maximum bytes of one string, formatted field, path, row or diagnostic. S counts total settings bytes and elements including arrays, defaults, derived settings and strings. G counts mode definitions searched. |
| I, J | Aggregate work and simultaneous extra space at delegated boundaries. Include all calls to egui, native dialogs, device and recorder backends, channel operations and cleanup, file and platform services, external callbacks, codec and process handling and delegated voice operations beyond the steps expanded here. Include work of final releases. Exclude independent threads after dispatch. See [audio](audio-bounds.md) and [codec](codec-bounds.md). |
| R, Y, H | Recorder rows, aggregate metadata work units (elements plus bytes read, written, cloned, escaped or dropped including intermediate JSON), combined visited table capacities. R also bounds recording names. In the transcript toolbar R counts choices. |
| B, K | Tape buffer count including order entries, and route table capacity including incoming and replaced routes. H includes route, pre-roll, tape and snapshot capacities as applicable. |
| N, A | Scalar samples processed, including channels and pre-roll. A counts old samples subject to moves or copy-on-write across appends. In the notes table A instead counts added entries. |
| Q, L, F | Pending control messages plus capacity moved and nested route capacities released, extra delivery retries on shutdown, filename candidates attempted (at most 9,999). |
| C, D, U, V | C counts cue elements and bytes including rendered text. D counts notes or output devices. U counts UI list rows in the codec settings. V counts displayed rows. |
| T, X | Maximum of old and new transcript row counts, and total attached transcript file bytes plus decoded entries including rejected and expired input. |
| P, Z | Components searched on the executable search path, and directory entries visited while listing models. For the program lookup W includes the full PATH environment variable. |
| I/O | File operations and lock waits may block independently of the local CPU bounds. A timeout on one receive does not bound the whole operation. |

## Call recorder

The [audio buffers](../../crates/rusty-air-sdr-app/src/panels/audio/call_file.rs) convert interleaved input once and count loud samples on the accepted prefix only. A resumed buffer still referenced by a replay can copy its entire old vector on the next append. A full buffer returns before that copy. The append bound also allows a buffer table or order reallocation. For a route update N and A cover all its accepted pre-roll and moved samples.

* TapeT = H W + N + A + B (B + K). TapeM = H + N + A + B + W. The route update scans incoming names and removes fresh wide pre-roll. An unfamiliar wide stream may scan the pre-roll table. Trimming can test every buffer against every route and shift a deque on each removal. With room available, trim does constant work.
* SaveT = N + F W + Y + I. SaveM = N + W + Y + J. The first and last loud samples define a borrowed interval. The writer then materializes a byte vector for WAV or a float vector for MP3. Claiming a free path tests sidecars and attempts exclusive creation. Count all intermediate lengths for metadata replacement. A silent clip exits before file creation.
* WorkerT = sum over messages of (TapeT + SaveT + H + B K). WorkerM = peak retained worker storage + max over messages of (TapeM + SaveM + H + B + W). This is a conservative bound over a finite prefix of [work](../../crates/rusty-air-sdr-app/src/panels/audio/call_rec.rs). Charge I and J per message here. Publication happens once per drained batch, and can be delayed by continuous input. It scans tables and tests route membership for loud buffers. Held clips share PCM.
* DeskT = R (G + W) + H W + Y + Q + I. DeskM = R W + H + Y + Q + J. The UI tick checks every row to [select routes](../../crates/rusty-air-sdr-calls/src/routes.rs), checks recording decisions, prepares names and save requests, copies heard and held tables, merges results and retains IDs. Include cloned path and error bytes in Y. Closing can queue a save per row. Each pending message leaves the queue once, with up to L additional unsuccessful attempts while waiting. The deadline does not cover all file checks or thread completion.

A tap receives either mixed output or a named stream. The per-call limit is 16,777,216 signed 16-bit samples. The 33,554,432-sample total is a trim target. Active buffers can exceed it. Budget pre-roll, vector spare capacity, held snapshots, queues and a possible copy of a resumed clip separately. New wide pre-roll streams test a 128-entry threshold. Other streams do not apply that check. Pre-roll retains about a second per stream after draining excess samples.

The tap clones each block before attempting a nonblocking send into a 1,024-message channel. A full channel can lose recorder audio independently of upstream block counts. Save and route requests use a pending queue with retries. A missing clip can also follow a grant without a route, no loud samples, a mismatched sample rate or an unfinished tail. These possibilities need per-stage evidence for any particular recording.

## Ordinary audio, IQ and notes

SlotT = G + R W + C + I. SlotM = R W + C + J. The [record controls](../../crates/rusty-air-sdr-app/src/panels/audio/record_slot.rs) can display all recording names and stop audio with caption export. Fixed controls, second-receiver transitions and numeric labels have bounded local work. An IQ rate lookup may scan G definitions. Status snapshots can copy paths and errors. The [rewind controls](../../crates/rusty-air-sdr-app/src/panels/audio/time_machine.rs) delegate ring allocation and saving to the audio backend. Comparing copy destinations scans D devices, and opening a new output runs on a separate thread.

NotesT = D W log(D + 2) + I. NotesM = D W + J. Use D including duplicate input entries and W including whitespace or malformed input spans. A sorted map may compare filename strings at every tree level. Merging A entries can split nodes along each insertion path. Saving filters blank notes and truncates each retained note to 200 characters before serialization. Tags take constant work to construct as a lazy iterator and linear time to exhaust. [Loading](../../crates/rusty-air-sdr-app/src/panels/audio/rec_notes.rs) waits up to two seconds on pending saves before reading. The result helper can wait five seconds for an individual acknowledgement.

## Transcripts and captions

* FilterT = W + T (log(T + 2) + (1 + E) W). FilterM = T W. E counts query words. The [transcript view](../../crates/rusty-air-sdr-app/src/panels/audio/stt_panel.rs) copies and compares the query even on a hit. A miss clones all retained records, sorts and deduplicates frequencies, then builds and lowercases searchable text for matching rows. Each word can search the entire row. Both layouts virtualize at most 600 rows after filtering.
* ExportT = T (W + log(T + 2)) + I. ExportM = T W + J. The [exporter](../../crates/rusty-air-sdr-voice/src/transcript/export.rs) sorts references by timestamp and ID and materializes the result, including on copy. The rendered range does not constrain export size.
* ModelT = S + Z W log(Z + 2) + I. ModelM = S + Z W + J. A directory refresh can filter names and sort matching files. The settings view refreshes this list at most once per three seconds. Include old cached model rows in Z.
* SpeechT = ModelT + T W + C. SpeechM = ModelM + T W + C. The [speech hub](../../crates/rusty-air-sdr-app/src/panels/audio/stt_hub.rs) rate limits normal updates to once per second. Include fallback model discovery, routing configuration, possible caption reset and transcript pruning every 600 updates. First panel attachment can read the whole transcript file before applying the retention limit. Account for X in addition to retained rows. For arbitrary JSON objects include variable map decoding in I and J. Caption export traverses stored cues once per format.
* SheetT = FilterT + ExportT + ModelT + R + V W. SheetM = FilterM + ExportM + ModelM + W. This upper bound includes a settings change and export. I and J cover all render calls, including text retained by egui.

### Speech program lookup

The [program probe](../../crates/rusty-air-sdr-voice/src/program.rs) separates the per-frame poll from the worker. A poll trims and compares one name, consumes at most one reply and may enqueue one owned name. Its O(W + I) time and O(W + J) space include worker startup if needed. Here W covers the current, cached and queued names. A changed name cannot reuse a result for a different name. A matching answer remains usable during refresh. Its three-second age starts when the worker completes the lookup, so a delayed poll can immediately schedule a new search. Failed thread creation delays the next startup attempt by at least three seconds per probe. The poll skips an empty name.

Each worker request tests a direct path or walks up to P PATH components. Include the full PATH string, one candidate and an optional executable suffix in the worker's W. Over repeated requests, add O(P W + I) per search and take peak O(W + J) space. Each probe holds at most one outstanding request and one cached answer. The hub keeps separate probes for Whisper and the custom engine. Dropping the probe closes channels without waiting for a blocked file operation to return. Thread creation and synchronous model file checks remain potential latency sources.

## Voice monitor

Let M be the maximum combined count of live and historical monitor calls and H include live table capacity. HistoryT = H + M (W + log(M + 2)) + S + I. HistoryM = M W + S + J. The [monitor](../../crates/rusty-air-sdr-voice/src/monitor/offer.rs) clones and sorts live entries before filtering. A 200-row display limit can still require searching every retained entry. The target token is already trimmed when the comparison starts. Testing mute entries then costs a scan of the mute string plus the token bytes.

Let D now count directory entries visited, B the maximum combined number of clips, pins and removal markers, and A the number of pins loaded. The [clip history](../../crates/rusty-air-sdr-voice/src/clips/mod.rs) checks paths linearly per candidate and can shift the remaining clips on deletion.

* ClipT = (D + B) B W + S + I. ClipM = (D + B) W + S + J. A folder rescan or prune can dominate. Even a steady repaint clones and sorts the clip list in O(B W + B log(B + 2)) work and O(B W) additional storage before drawing every entry.
* LoadT = (D + A) B W + S W log(S + 2) + I. LoadM = (D + B) W + S + J. Account for the full settings value tree, ordered object insertion and each pin lookup. Include malformed settings and the current settings being replaced.

## Follow-up measurements

Measure recorder queue saturation separately from whole-span drops. For large histories, profile desk table copies under the lock, the full transcript refresh on a query edit and the clip sort during an unchanged frame. Compare an immutable published snapshot against the cost of retaining another version while audio appends resume. Keep the replay and save tail tests in that comparison.
