# Call history, reports and IPC costs

The [function register](function-audit.md) includes **91 reviewed production sites** in these three crates. Call history has 63, reports 14, and IPC 14 including the stack launcher. Tests are excluded. Eleven history and projection entries are documented in the [earlier manual review](function-audit.md#locally-reviewed-bounds). The [additional entries](../../tools/service_bounds.py) cover the other 80 sites. Run the register again after edits. Each entry depends on the token sequence of its own function. A change to a callee, constant, input contract or type requires separate review even if the caller did not change.

Each table shows upper bounds with the outer O omitted. Peak M counts additional live storage, including owned output, temporary buffers and additional retained state. Existing input, returned borrows and moved allocations already owned by the caller require no new storage. Hash costs are expected under ordinary dispersion. Capacity growth is geometric, and a standalone append can copy the existing allocation. Fixed-width operations, bounded mode IDs, allocator bookkeeping, local system call overhead and uncontended lock operations have constant cost. Time excludes waiting for I/O, child completion or a mutex. These are conditional work bounds, not latency guarantees.

Where an API accepts arbitrary callbacks, iterators or serializers, I means their summed work for the invocation and J their peak additional live storage including retained results. Include destructors and captured state in those terms if material. The bounds apply to the concrete production uses described below. No generic callback gets an implicit constant-time assumption.

## Call history

[Model](../../crates/rusty-air-sdr-calls/src/lib.rs), [ingestion](../../crates/rusty-air-sdr-calls/src/ingest.rs), [frame transitions](../../crates/rusty-air-sdr-calls/src/take.rs) and [TETRA matching](../../crates/rusty-air-sdr-calls/src/tetra.rs).

* R is the maximum number of input, prior or output rows during a pass. It can exceed the trim target if calls are kept or still active. A is the number of incoming decodes. F bounds a single decode's field count plus key and value bytes. K is the number of candidate keys.
* W bounds a single string in the operation, including a path, parameter, metadata field or formatted search string. Y totals metadata elements and bytes destroyed, compared or copied across the invocation, as applicable. D counts evictions and S counts distinct ending mode and slot pairs.
* G is the number of registered modes. Bounds assume the [registry](../../crates/rusty-air-sdr-modes/src/registry.rs) and [output map](../../crates/rusty-air-sdr-modes/src/outputs.rs) are initialised. Add first-use initialisation separately, including building and retaining those tables. The output map uses expected constant-time fixed ID lookup. The registry searches by ID linearly.
* Decimal parsing is charged linearly in supplied text under fixed-width numeric conversion. Temporary arithmetic state is bounded. String transformation assumes linear Unicode case conversion. The search estimate permits naive substring matching.

| Function | Time | Peak M | Derivation |
|---|---|---|---|
| known, flag | 1+W | 1 | Trim a borrowed string and compare against fixed literals. |
| field | 1+K(1+F) | 1 | Each candidate can walk the decode fields, checking the group flag where needed. Call sites supply fixed key lists. |
| get | 1+F | 1 | One field search returning a borrow. |
| has_audio_route, idle_after, elsewhere, state, length_s | 1 | 1 | Fixed checks, timestamp arithmetic or a static label. |
| name, search_text | 1+G+W | 1+W | One mode-name lookup and a bounded number of text copies and case conversions. |
| with_desk, is_empty, len, calls | 1 | 1 | Empty collections, length reads or creating a lazy iterator. Charge visits to the consumer. |
| row_index, find, find_mut, annotations_mut | log(R+2) | 1 | Binary search of ordered IDs. Annotation editing evicts one cached text result and returns three mutable field borrows. |
| active_encrypted | 1+R | 1 | Reverse search. |
| clear_matching | 1+R+Y | 1 | In-place retain with metadata destruction. |
| trim | (D+1)(R+1)+Y | 1 | Scan, remove one cached text result and shift per eviction, plus a possible unsuccessful search. |
| route | 1+F+W | 1 | Field lookup, split and parse, and a canonical key with fixed integer widths and one of four valid slots. |
| tetra_call | 1+F+R(1+W) | 1 | Reverse search for the most recent compatible ID and network, followed by fixed field scans. |
| goes_on | 1+F+W | 1 | Field lookup, frequency parsing and endpoint comparisons. |
| push_one | (1+R)(1+F+W+D)+Y | 1+R+F | Reverse matching can evaluate goes_on and scan the decode for each candidate. A new row can grow the deque and trigger trim. New metadata comes from this event. |
| push | 1+(1+R)(A(1+F+W)+D)+Y | 1+R+A(1+F) | Sum ingestion and possible playing-state passes. D and Y are totals across the batch. Newly retained metadata can accumulate. |
| ends_before | 1+A(1+F+S(1+W)) | 1+S | Slot deduplication searches a growing vector of borrowed pairs. With S proportional to A this can be quadratic. |
| retune_hz, scope | 1+G for retune, 1+G+R for scope | 1 | Registry lookup and a possible session transition over all calls. |
| take | push work + 1+G+R+A S(1+W) | 1+R+A(1+F) | One possible ends_before, two disjoint push slices and a scope change. S ≤ A. |

### Listening, visibility and publication

[Listening policy](../../crates/rusty-air-sdr-calls/src/listen.rs), [view query](../../crates/rusty-air-sdr-calls/src/view.rs), [recorder desk](../../crates/rusty-air-sdr-calls/src/desk.rs) and [route selector](../../crates/rusty-air-sdr-calls/src/routes.rs).

P is the parameter count, Q the pending settings count, Z the query byte length, V the number of visible calls and N the PCM sample count. U counts key bytes processed by the route selector, **including repeated hashing during map growth**. H is the capacity of the caller's frequency map, which can grow during insertion.

| Function | Time | Peak M | Derivation |
|---|---|---|---|
| from_params | 1+P+W | 1+W | Two scans for literal keys, cloning the matched values. |
| any, take_params | 1 | 1 | Check presence or transfer the pending vector without copying its contents. |
| mark_playing | 1+F+R(1+W) | 1 | Scan event fields, then reverse-search IDs or slots and possibly reset the playing flags. |
| playing | 1+R | 1 | One reverse scan. |
| send | 1+Q+W | 1+Q+W | Clone key and value, allow vector growth. The header-copy term Q amortises away over appends. |
| listen_to, hold_slot, hold_group | log(R+2)+Q+W | 1+Q+W | Binary lookup, copy and validate a field, queue at most two changes. |
| listen_auto | 1+Q | 1+Q | Enqueue at most two fixed strings. |
| held | 1+W | 1+W | Copy or compare the current selected values. |
| tick_listen, tick | (1+R)(1+W)+Q | 1+Q+W | The timeout check can compare every slot, clone a slot and enqueue one reset. tick also visits row state and tape lookups. |
| in_view, count | 1 for in_view, 1+R for count | 1 | Fixed mode predicate and its full traversal. |
| displayed_ids | 1+Z on hit, select on miss | 1 on hit, select on miss | Compare the effective mode and all view controls. An unchanged result shares an immutable ID slice. Retain O(Z+V) per cached order and a text match table for one query plus any ID slices still referenced by consumers. |
| visible_ids, select | 1+Z+R(1+G+W)(1+Z)+V log(V+2) | 1+Z+R+W | Split and lowercase the query, format names and match tokens, then stably sort references and collect IDs. Summed token lengths are O(Z). One formatted search string is live per predicate invocation. The display can reuse matches on surviving rows as described in the [call panel](call-panel.md). The export query always rebuilds them. |
| same, lock | 1 | 1 | Compare shared identities or obtain a guard, excluding waiting. |
| CallHistory::publish, update_rows | 1+R+Y | 1+R+Y | Forward merge and full equality checks. Unchanged history uses constant scratch. A shifted suffix and new metadata can require copies. |
| CallDesk::publish | 1+R+Y+I | 1+R+Y+J | Adds tape lookups and iterator costs. The regular caller supplies a deque iterator with constant work per step. |
| row | 1+W | 1+W | Expected constant map lookups and a possible cloned file path or error. |
| words, Clip::words | 1+N | 1 | Find both loud endpoints, then return a borrowed subslice. |
| changes | 1+R+U+H+I | 1+R+U+H+J | One ownership pass, map comparison, conditional materialisation of names and possible frequency-map growth. Production live and tail predicates use fixed fields and expected constant lookups. |

## Reports and IPC

[Reports](../../crates/rusty-air-sdr-reports/src/lib.rs), [server entry](../../crates/rusty-air-sdr-reports/src/bin/rustyairsdr-reports.rs), [framing](../../crates/rusty-air-sdr-ipc/src/lib.rs) and [launcher](../../crates/rusty-air-sdr-ipc/src/bin/rustyairsdr-stack.rs). Dimensions here are independent of call history.

* N counts displayed bytes plus cells, rows and tables, including empty elements. O0 is a pre-existing output prefix. B counts the relevant bytes read, appended or encoded, or the input frame size. For a short read include the declared accepted body length because the buffer is initialised before reading. L counts the entire reply, including an oversized serialisation before rejection. Generic JSON conversion and handlers add I and J. Concrete reports use fixed-depth arrays and strings with linear processing.
* E counts arguments, environment and path bytes consulted or copied. U counts managed stdin bytes through EOF, normally zero. C counts accept attempts including errors. T is the sum of per-request work over a finite observation period, and M the maximum additional storage for one request, including callback work and serialisation. State retained by a custom callback across requests must be added separately.
* Process bounds are local. Kernel buffering, process image loading, child computation and waiting are external. For launch, I and J cover platform-specific command preparation or pipe-reader work. For the supplied pipe, reads advance on success and buffered line parsing consumes at most 64 bytes. Count the separate desktop and service processes when budgeting host memory.

| Function | Time | Peak M | Derivation |
|---|---|---|---|
| cell, row, table | 1+O0+N | 1+O0+N | A constant number of passes over each string, doubled quotes and delimiters. A standalone append can relocate the output prefix. |
| calls_csv, tables_csv | 1+N | 1+N | One geometrically grown string across all rows. The copying cost amortises over the complete render. |
| Request::write, flush | 1+O0+B for write, 1 for flush | Same | Logical size check then append, or reject before copying. Flush is a no-op. |
| encode | 1+B+I | 1+B+J | Bounded byte sink. The iterator and generic serialiser determine work before each write, even a rejected one. |
| encode_tables | 1+N | 1+B | Serialize borrowed fixed-depth cells, omitting internal table keys. |
| export_calls, export_tables | 1+E+N+L | 1+E+N+L | Read the optional endpoint, then render locally or encode and receive one string response. The remote worker has its own budget. |
| render | 1+B | 1+B | Decode the supported JSON shapes and produce CSV. The input includes punctuation bounding the number of otherwise empty elements. |
| configured_port | 1+E | 1+E | Environment lookup, value conversion and numeric parsing. |
| remaining | 1 | 1 | Deadline arithmetic. |
| fill, Protocol::write | 1+B | 1 | Each successful iteration advances at least a byte. The header has fixed length. |
| Protocol::read | 1+B | 1+B | Check header, allocate the accepted payload, then fill it. |
| request | 1+B+L+I | 1+L+J | Borrow input, receive reply, then invoke generic deserialisation. |
| handle | 1+B+L+I | 1+B+L+J | Read request and run handler. The full response is serialised before checking the reply limit. The handler result and output can coexist. |
| Protocol::serve, reports::serve | 1+C+T | 1+M | Admission is serial. For reports each request is linear in frame bytes including the complete reply. No finite lifetime bound applies to a server that runs indefinitely. |
| run | 1+E+U+I | 1+E+J | Parse command line, optionally run one stdin watcher with bounded transfer buffer, then invoke the supplied server. |
| reports main | 1+E+U+C+T | 1+E+M | Specialise run to the serial reports service. |
| Service::drop | 1 | 1 | Close the pipe and issue a fixed number of process-control operations. Wait latency is external. |
| address | 1+I | 1+J | Parse one bounded line from a generic reader. |
| sibling | 1+E | 1+E | Construct a sibling executable path. |
| start, stack main | 1+E+I | 1+E+J | A bounded startup reader, a single channel and a fixed set of three services. Include desktop argument and environment copying. |
