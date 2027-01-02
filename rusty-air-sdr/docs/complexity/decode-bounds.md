# Live decode and receiver output costs

The [decode history](../../crates/rusty-air-sdr-decodes/src/lib.rs) and [text windows](../../crates/rusty-air-sdr-decodes/src/text.rs) depend only on the core crate. A client supplies the stable mode label resolver. The bounds assume the app's registry resolver. Substitute the callback's own costs when embedding another resolver. Neither model needs a UI, socket or worker thread. The [widget](../../crates/rusty-air-sdr-app/src/widgets/decodes/mod.rs) owns selection, the frame budget, UTC formatting and repaint policy. The [poller](../../crates/rusty-air-sdr-app/src/app/link.rs) still delivers the original sequence to panels. It partitions incoming decodes only on a mode change. The running text log borrows the incoming slice before the vector moves to panels. Decode payloads sent to panels are still cloned.

The [per-function register](../../tools/decode_bounds.py) uses the following dimensions. Time is local CPU work. Peak M counts additional live space, including retained output. Include high-water capacities when estimating the whole process. Assume fixed-length mode IDs, an initialized registry, expected hash-map access, geometric container growth and fixed-width numeric output. A pathological hash distribution may add a factor of the number of keys. I and J cover additional CPU and peak space in iterators, UI layout, drawing, native file dialogs and writers, with call multiplicities. Device waits are separate.

| Symbol | Meaning |
|---|---|
| R, N, V | Rows held or considered, batch size, displayed rows or controls |
| H | Relevant container capacities visited, freed or reallocated, including previous capacities. Count elements of fixed-size headers. |
| D, E | Rows, field counts, payloads and other elements released on eviction or reset. E sums these over a batch. |
| G, U | At least one plus the registry and group sizes, number of consecutive mode runs resolved in a batch |
| F | Bytes and tokens in current and replaced queries, including folded forms |
| K | At least one plus the largest involved row, including field count, text, raw bytes and folded search key |
| B | Rows actually inspected by this search slice |
| C, L | Number of channels including any new one, maximum length of a key, name or scalar input in bytes, each at least one |
| W, A | Per-channel visible byte limit and compaction threshold, 204,800 and 65,536 here |
| P | Bytes and elements of involved parameter state, options and labels, or table metadata and visible cells |

## Live rows

* InT = 1 + D + G + H and InM = 1 + H for a worst-case append. Charge H only for actual growth. With spare capacity, the same mode and no eviction, the log takes ownership in expected O(1) time and space. A changed mode may scan G definitions. Over N inserts charge all growth and U registry searches. A smaller cap can evict many rows at once. Clearing one mode visits all R rows and invalidates the search interval. Finding an ID uses direct indexing when IDs line up and O(log(R+2)) search across gaps. Lookup does not allocate.
* Search keeps a contiguous visited interval. It checks arrivals at the newest end, then expands toward older rows. More arrivals than the budget restart at the newest end. Eviction updates both offsets and removes any matching front ID. A new query or mode replaces the tokens and discards the previous results. Continuous arrivals at or above the budget can defer older results. Ordinary polling takes at most 1,000 decodes per frame. Search checks 2,048 rows with text and 32,768 with an empty filter. A stopped or switched radio may drain a larger batch.
* ScanT = 1 + F + H + B K (1 + F), ScanM = 1 + F + H + B K. This allows a conservative substring comparison per token and construction of each new lowercase key. Search keys are allocated only for a nonempty token list after the mode test. Each lives at most as long as its row. With no tokens the row work is O(B). An unchanged, caught-up query costs O(1 + F) time with O(1) additional space. An individual slice can still allocate and copy the ID deque on growth. The budget limits row visits, not elapsed time. FullT and FullM use B = R. A full log retains row headers and IDs up to capacity plus payloads and any keys already built.
* TableT = 1 + V (log(R+2) + G + K) + I and TableM = 1 + V K + J. Only visible rows need timestamps and clipped labels. Desktop text skips the phone line split. A selected detail can materialize the full byte string. The [hex view](../../crates/rusty-air-sdr-app/src/widgets/hexview.rs) displays up to 64 KiB, and copy can process the entire payload.
* The [JSON-lines export](../../crates/rusty-air-sdr-app/src/widgets/decodes/export.rs) completes pending matches before writing. ExportT = FullT + 1 + R (log(R+2) + G + K log(K+2)) + I and ExportM = FullM + K + J. This allows ordered field insertion with string comparisons and serialization of one row at a time. A cancelled file dialog skips this work. Export and the dialog remain synchronous. For the panel's general UI bound use zero for actions that did not run. The separate lookup and detail terms also cover phone selection, which can bypass the table.

## Text and controls

[TextLog](../../crates/rusty-air-sdr-decodes/src/text.rs) accepts up to 32 named channels in creation order. A channel holds a UTF-8 suffix plus less than A expired bytes. On overflow the boundary rounds up and only the next 4,096 bytes are inspected for a newline. A piece covering the entire window replaces the prior text with just the required suffix. Each ordinary compaction moves at most W bytes after at least A expired bytes. The previous implementation could search and shift W bytes for each new piece. Logical length excludes spare allocation capacity.

TextT = 1 + N (C L + W + A) and TextM = 1 + C (W + A + L) bound a batch even with growth, channel turnover and compaction. In a steady single channel, with X ordinary incoming bytes and enough capacity, charge O(1 + N (L + 4096) + X + W (1 + X/A)) across the batch. Newline trimming can skip extra bytes. For this amortized bound include those expired bytes in X. Clear in the text tab preserves channel order. A mode switch discards names too. Displaying the selected channel can still lay out W bytes.

[Receiver outputs](../../crates/rusty-air-sdr-app/src/widgets/outputs.rs) includes the parameter grid and table view. The [edit state](../../crates/rusty-air-sdr-app/src/widgets/param_edit.rs) compares numeric or textual values and retains owned strings while waiting for an engine answer. Assume linear numeric parsing. Include option lists, changes, held values and typed input in P. The table scans all R row lengths to find the maximum width even though only visible cells are rendered. [Mode colours](../../crates/rusty-air-sdr-app/src/widgets/decodes/colors.rs) can scan both registry and group lists.

See [timings and reproduction](responsiveness.md) and the [recording catalog review](library-bounds.md).
