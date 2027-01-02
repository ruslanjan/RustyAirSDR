# Tuning, filter gestures and status costs

The [register](../../tools/gesture_bounds.py) covers 65 production bodies in eight app files. Two Windows function declarations have no Rust body. Bounds count one call, including work performed before it returns. Peak M is additional live memory including retained results. Existing input and application state count separately. Numeric formatting, the legacy alias list and mode IDs have fixed bounds. Assume linear numeric parsing, ordinary allocator bookkeeping, geometric vector growth and a warm registry. Include old and new capacities when reallocating. Wall time can also include scheduler, lock and I/O waits.

Use the [frame model](flow-bounds.md) for G registered modes, P panels, R receiver parameters, E pending edge updates, K maximum key or value bytes, U maximum ordered map entries and Z aggregate metadata elements and bytes including choices and pending replacements. Use its PollT, PollM, SyncT, SyncM for receiver polling and settings synchronization. Expand those four expressions with the frame model's own dimensions. A, B, Q, V and X below are local to this review. For example, Q here is command capacity while Q in PollT counts drained messages. I and J represent additional nested work and peak storage, including all invoked egui event handling, text shaping, painter commands, temporary state, panel callbacks, platform calls, command delivery and other unexpanded actions. Sum work over callbacks and include simultaneous retained allocations in J. Count each cost once across nested expressions.

| Symbol | Dimension |
| --- | --- |
| A | Input events this frame |
| B | Process statistics bytes |
| L | Maximum bytes in a relevant string or one combined mode description, including the query, previous contents and formatted labels |
| H, Q | Available sample rates and command vector capacity |
| N, D, F | Main bins, detail bins and faint marks |
| X | Maximum bin search radius corresponding to six screen points on either trace |
| W | Parameters offered as live width controls |
| V | Favourite entries, including removed rows still visible |

## Dragging and identifying

* EdgeT = 1 + G + Z + K(1+E)(1+R), EdgeM = 1 + Z. The [pending width overlay](../../crates/rusty-air-sdr-app/src/app/plot_mouse/edges.rs) checks the listening offset and scans the parameter slice for each pending override. The first write can clone the entire slice. A draw or hit test can build this overlay several times. The [width rules](../../crates/rusty-air-sdr-modes/src/channel_edges.rs) scan a bounded number of parameter lists and can visit every choice label to find the nearest width. Acknowledgement scans up to R parameters for each pending edit. The separate detector lookup for call following borrows the first matching value, scanning R parameters and E edits with constant auxiliary storage. Replacing an edit compacts the vector and can grow it.
* DragT = EdgeT + A + K log(2+U) + I, DragM = EdgeM + E + K + log(2+U) + J. Dragging or restoring an edge can send one changed parameter through the ordered maps. Include input consumption, editor invalidation and queue handling in I and J. The [geometry helpers](../../crates/rusty-air-sdr-app/src/app/plot_mouse/edges/place.rs) test two sides and at most four note positions. The width label tries at most three strings. Each of those counts is fixed even if the spectrum contains many bins.
* PickT = 1 + G + N + D + F + X, PickM = 1 + N + D. A [pointer selection](../../crates/rusty-air-sdr-app/src/app/plot_mouse.rs) can call [region selection](../../crates/rusty-air-sdr-app/src/widgets/region.rs). It visits faint marks first, then may estimate the inner band, compute floors and walk both traces. Floor selection can allocate scratch proportional to the trace. The nearest-bin loop can keep searching up to X after it passes the slice boundaries. X can exceed the number of displayed detail bins. This cost is conditional on identification. Wheel input itself scans A events. Include touch dispatch, user actions such as opening a panel and any triggered searches in I and J.

## Phone controls and tuner

* ControlT = 1 + G + Z + R K + (1+W)(Z + K(1+E+log(2+U))) + I, ControlM = 1 + Z + K + E + log(2+U) + J. [Phone width controls](../../crates/rusty-air-sdr-app/src/app/mobile/width.rs) clone selected parameters. A short view can search W keys and draw a selector, while a taller view can draw all W controls. Include all control edits and retained UI state in the callback terms. The header visibility check can also allocate the list. Typical built-in sideband controls offer two cuts.
* ListT = 1 + (1+G+V)(1+V+L^2), ListM = 1 + G + V + L. The [second tuner](../../crates/rusty-air-sdr-app/src/widgets/tuner.rs) can open the [mode picker](../../crates/rusty-air-sdr-app/src/widgets/mode_picker.rs), build grouped references, lowercase names and search terms, and draw matched rows. Allow naive substring matching for all terms whose total length is bounded by L. [Favourite rows](../../crates/rusty-air-sdr-app/src/widgets/fav_modes.rs) may scan G definitions per favourite and check a V-entry list per row. Drawing all labels and their retained text belongs in I and J. A closed popup avoids this list work.
* The rate menu formats up to H device rates or nine defaults. Manual input clones the edited text and replaces decimal separators. An individual command append can move Q entries. [RF tuning](../../crates/rusty-air-sdr-app/src/panels/tune_rf.rs) chooses an offset or a new centre with fixed arithmetic and stores two optional numbers. Hardware retuning happens elsewhere.

## Status and measurement priorities

The [status bar](../../crates/rusty-air-sdr-app/src/app/status.rs) can look up a mode in O(1+G) work and copy source and error labels. The receiver summary also checks up to P panels for transmission. Background receivers still poll, run panels and synchronize settings. Include their actual callbacks and payloads in I and J. Core-count detection is cached after first use. The CPU meter normally samples once per second but retries on subsequent frames after a failed read. [Windows](../../crates/rusty-air-sdr-app/src/cpu_windows.rs) uses fixed local records plus OS calls. Linux reads a file and collects whitespace fields in O(1+B) work and extra space.

For a drag profile, count full parameter clones and bytes in choice labels separately from repaint and device latency. Compare repeated hit testing with a borrowed overlay for a single event, preserving immediate feedback and the original width for Escape. For the second receiver, measure mode search and favourite scans independently of tuning. These are profiling candidates. The register gives no measured share of a frame.
