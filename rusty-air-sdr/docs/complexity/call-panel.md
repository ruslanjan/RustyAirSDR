# Calls, timeline and replay

The [register](../../tools/call_panel_bounds.py) covers 38 production functions in the five presentation and playback files. [Call history](service-bounds.md) owns selection queries, merging and routing. [Time projection and waveform sampling](../../crates/rusty-air-sdr-calls/src/activity.rs) now use the same headless crate. The [timeline](../../crates/rusty-air-sdr-app/src/widgets/calls/timeline.rs) chooses its page size, positions and paints the selection and handles input. [Desktop](../../crates/rusty-air-sdr-app/src/widgets/calls/ui.rs) and [phone](../../crates/rusty-air-sdr-app/src/widgets/calls/phone.rs) share one immutable slice of ordered call IDs per current query.

## Dimensions

Work is synchronous CPU per invocation. Peak M counts extra simultaneous space including newly retained output. Count existing history, tapes and audio buffers separately. Use expected hash-table access, bounded numeric formatting, a warmed mode registry and geometric growth. I and J include aggregate work and peak extra memory in egui, formatting sinks, native dialogs, audio backends, external callbacks, channel cleanup and thread creation. Include all invocations in I and the peak of simultaneous allocations in J. Lock, queue and OS waits can extend wall time.

| Symbol | Definition |
|---|---|
| R, V, D, P | Rows retained, matches, visible list rows and visible timeline lanes (at most eight) |
| G, W, Z | Catalog size, maximum bytes per involved string including formatted fields and paths, query bytes and tokens. Each at least one |
| K, Y, H | Maximum metadata elements and bytes in a selected or projected row, aggregate released payload, hash capacities visited or grown |
| L | Peak length or capacity of the pending receiver parameter vector involved in listening updates |
| C, S | Waveform columns and sample probes per column, at most 96 and 32 |
| N, F, M | Full input sample count before trimming, total output frames and maximum frames in a resampled chunk |
| B, Q | Audio push, retry and drain polls, allocated output queue capacity |

## Queries and drawing

* FilterT = 1 + Z + R (1 + G + W) (1 + Z) + V log(V+2), FilterM = 1 + Z + R + W. These allow a registry scan for each name, lowercasing, plain substring matching for every token and stable sorting. They apply on a cache miss or explicit uncached query. Reusing the displayed IDs takes O(1 + Z) CPU and O(1) extra memory. A retained snapshot needs O(V) IDs. Display changes can temporarily keep both old and new snapshots alive.
* The cache compares the effective receiver mode, timeline restriction, active and kept filters, order and exact search text. New or merged rows, editing annotations, clearing and active transitions invalidate the result. A changed live or saved duration invalidates a cached longest-first result even if the panel changed sort while hidden. Playing indicators are read from the current call. The detail editor copies one note and tag string to detect changes before taking a mutable reference.
* ReportT = FilterT + V (log(R+2) + G + W), ReportM = FilterM + V W. The [panel adapter](../../crates/rusty-air-sdr-app/src/widgets/calls/mod.rs) builds current export rows synchronously. CSV serialization and writes run separately as described in [reports](reports.md). ToolT = 1 + R + Y + W + ReportT + I and ToolM = W + ReportM + J. Omit ReportT and ReportM without export, and Y without clearing.
* RowT = log(R+2) + G + W + I, RowM = W + J. Search for one ID, look up its tape, and resolve and format its labels. DetailT = RowT + R + K + H + L and DetailM = RowM + K + H + L allow listening decisions, annotation fields, playback controls and a save request. LaneT = 1 + P (RowT + K + C S) + I and LaneM = 1 + P (RowM + C) + J. Both empty states and drawing include UI costs. Samples stay shared even for long recordings.
* FrameT = ToolT + FilterT + (1 + R) W + D RowT + LaneT + DetailT + H + L + I. FrameM = ToolM + FilterM + D RowM + LaneM + DetailM + H + L + J. Use the cache-hit costs when applicable and omit hidden controls or alternate layouts. Counts, active-call checks, listen slot comparisons and membership tests may still scan the list. Each lane can inspect metadata to identify a grant. A save set can grow on a click. The view cache removes repeated filtering and sorting, with no claim of constant work for an entire frame.

## Replay worker

[Replay](../../crates/rusty-air-sdr-app/src/widgets/calls/replay.rs) retains a shared clip and polls a single completion channel. Opening a device and resampling run on a separate thread. Stop mutes output and releases the handle. A previous worker can still be exiting when another starts. A request does not copy PCM. Finding the first and last loud sample can scan the entire clip even if no audio plays. Rendering converts at most 512 mono samples per chunk to stereo and uses [linear resampling](../../crates/rusty-air-sdr-audio/src/listen.rs). For positive, progressing rates, total resampling and conversion are O(1 + N + F) work and O(1 + M) scratch before the writer. Charge callbacks to I and J, actual queue attempts to B and queue storage to Q. A full device can retry every 5 ms until two seconds without progress, so elapsed playback is not a bound on UI latency.
