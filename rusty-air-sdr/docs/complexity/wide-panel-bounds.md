# Wide receiver and signal identification panels

The [register](../../tools/wide_panel_bounds.py) covers 45 production functions in five files. The [search plan and automatic call following](receiver-bounds.md) have separate bounds.

## Scope

Time covers the work performed during one invocation. Peak additional memory M includes new retained results, temporary copies and storage during growth. Existing inputs and buffers reused in place are excluded. Count at least one per dimension, geometric growth, fixed-width arithmetic and formatting, a warm mode catalog and constant-cost release of a raw buffer. Count destruction of nested objects separately. Add cold startup using the [registry bounds](modes-bounds.md). I and J account for aggregate work and peak additional storage of delegated operations such as egui layout, text shaping, painting, platform callbacks, synchronization, engine failure cleanup and final release of shared data. Waits for a lock, thread startup or scheduling can extend latency independently.

| Term | Meaning |
|---|---|
| Q | Total reserved slots in the [wide worker](../../crates/rusty-air-sdr-wide/src/worker.rs) queues. Count worker startup in I and J. |
| C, H | Channels in the current bank and maximum quality map capacity before, during and after processing it. |
| B | Relevant records and bytes including owned strings, parameters, old and new settings, JSON input or output, display text, table cells, and pending vector capacity if growing. Scope to the data actually visited by each function. |
| W | Maximum relevant string length, including mode metadata, IDs, search, error and status strings. |
| G, F | Registered modes and favourite entries, including removed rows retained in an open picker. |
| A | Number of saved channels considered for installation, limited by MAX_CHANNELS. |
| P | Panel identifiers in the open requests, including capacity if the vector grows. |
| R, E | Signals in the identification result and total selected-row candidate records, names, evidence and headline bytes including any generated report. |
| N | Spectrum bins copied for a new transponder request, one for the bound on a frame without a new request. |

## Wide receiver updates

The [constructor](../../crates/rusty-air-sdr-app/src/panels/wide/mod.rs) shares one worker across three panels. Queue submissions move requests. Worker-side setup, channelization and decoding accrue separately under [wide processing](wide-bounds.md). Attaching a tap and obtaining the injector use the [engine slot](receiver-bounds.md), including error cleanup in I and J.

* HistoryT = C H + H², HistoryM = H. In [QualityHistory](../../crates/rusty-air-sdr-app/src/panels/wide/receivers.rs) the same immutable publication costs O(1) time and M(1). A weak reference prevents address reuse without retaining the channel vectors after their last strong reference disappears. A fresh publication normally costs O(C + H) with ordinary hashing. Each channel updates its meter and marks it seen. One capacity scan clears the marks and removes absent channels. The [meter](../../crates/rusty-air-sdr-wide/src/quality.rs) folds at most 40 intervals. The register also allows long collision chains and quadratic rehashing during growth. With sufficient reusable capacity, updates need constant scratch.
* MeterT = HistoryT + B + I, MeterM = HistoryM + B + J. The tick still compares station data, sends two copies of changed station data to local and worker state and can drop pending specifications when channels first appear. It takes a short lock to clone the status handle. Smoothing advances once per observed publication, even with the panel hidden. Intermediate publications can be skipped when the display runs slowly.
* PickT = (G + F) (G + F + W) W + I and PickM = (G + F) W + J are conservative open-menu bounds. The [picker](../../crates/rusty-air-sdr-app/src/widgets/mode_picker.rs) groups G definitions and can rebuild lowercase search text and scan metadata for each query word. [Favourite rows](../../crates/rusty-air-sdr-app/src/widgets/fav_modes.rs) can each require a catalog lookup, each displayed star can scan F entries and toggling a star copies the list. The closed picker usually pays only a linear mode lookup plus rendering.
* GridT = PickT + C (H + G W) + B + I, GridM = PickM + B + J. The scroll area visits every channel and looks up both mode and meter. The last summary is clipped to 48 characters. The selected channel can display recent decodes, the last 2,000 text characters and 50 rows per table. Notes and cell lengths remain variable. Toggling a channel can clone its complete parameter list. Charge any final release of the status handle to I and J.
* Saving collects references for manual channels and falls back to pending entries. Loading parses the whole vector before taking A entries. Each kept channel can make two registry checks and copies for both pending state and submission. Assume linear JSON processing for this bounded schema and fixed caps on [interned IDs](../../crates/rusty-air-sdr-core/src/mode_impls.rs). The saved-input size can exceed the installation limit.

## Signal identification

The [identifier](../../crates/rusty-air-sdr-app/src/panels/wide/identifier.rs) ticks even when the window is closed. It sets the radio information and polls [capture state](../../crates/rusty-air-sdr-wide/src/capture/mod.rs) under two separate acquisitions of the mutex also used to feed IQ. Polling a completed result clones an Arc. A timeout can [end collection](../../crates/rusty-air-sdr-wide/src/capture/collect.rs) and move the sample buffer into a worker or a pending job. Include thread launch, any replaced result destruction and errors in I and J. Actual identification uses the Job bounds in [wide processing](wide-bounds.md). Starting again can invalidate prior results while their jobs continue.

IdentifyT = G W + B + P + R W + E + N + I and IdentifyM = B + P + R W + E + N + J. The [result list](../../crates/rusty-air-sdr-app/src/panels/wide/identifier_ui.rs) rebuilds R borrowed row descriptors each frame with a finished result. A new sequence also makes one linear pass to select the strongest verdict. The scan button requests up to 12 signals. Both layouts still visit every row. The detail shows up to three action groups and six candidates with evidence. Copying the [text report](../../crates/rusty-air-sdr-wide/src/sigid/text.rs) can visit eight candidates and all their evidence. A wide-channel action can scan the registry and the [pending open requests](panel-bounds.md) and grow the latter.

The [transponder section](../../crates/rusty-air-sdr-app/src/panels/wide/identifier/transponders.rs) polls without blocking. A click copies N spectrum bins on the calling thread before launching [analysis](../../crates/rusty-air-sdr-analysis/src/lib.rs). The detector, optional IPC and reply storage belong to the [analysis service costs](services.md). A successful poll moves the reply vector into retained state. Borrowing a page costs constant time and storage, and either layout draws up to 12 rows. Paging limits rendering work while the complete reply remains resident.
