# Core operations

[Per-body bounds](../../tools/core_bounds.py) cover 145 production-candidate bodies in [core](../../crates/rusty-air-sdr-core/src). The 24 declarations without bodies require separate audits at their implementations. A bound on a trait default applies only when it runs. For example, the default `flush` returns an empty output, while a decoder override may drain a long stream.

## How to read the register

Time measures work on a fixed-width machine. Peak M is **additional live storage**, including newly allocated output and temporary copies, excluding pre-existing inputs even when ownership moves. Moving an existing PCM buffer into a return value takes constant space while keeping its allocation live. M excludes disk, kernel caches and other threads. Assumptions include normal completion, constant-time allocator bookkeeping, bounded nesting of the concrete drop types, geometric vector growth and uncontended synchronization. Blocking time, scheduling and device latency need measurement.

* X and Y denote total work and peak additional storage of delegated operations where the implementation is variable. Include retained outputs, nested calls, last-reference destructors and errors. Resolve these terms for the selected plugin, device, writer, conversion, formatter, serializer or filesystem before estimating end-to-end cost.
* R counts existing vector elements copied during growth. Charge zero if no move occurs, or the old capacity for a possible relocation. Include every affected buffer. Subsequent geometric growth within the same call is covered by the number of elements appended.
* L counts bytes of relevant strings or paths, including padding in formatted text. B counts binary or encoded input units. N counts elements. Other dimensions are local to each section. All estimates are upper bounds. The register includes a constant term for empty inputs.

## Tuning, converters and control

* [Tuning](../../crates/rusty-air-sdr-core/src/tuning.rs) performs fixed scalar operations. `held_offset` tries three grid positions. `drag_step` rejects non-finite steps and divides by ten D times while `s > most` and `s >= 10`. D grows logarithmically for fixed limits and is bounded by the f64 exponent range. All six operations use constant scratch. See [channel and bandwidth](channel.md) for the mode lookup and pointer path.
* [Radio](../../crates/rusty-air-sdr-core/src/radio.rs) uses a linear preset search. A counts entries plus preset ID bytes in the compiled list. Equality compares lengths before bytes. Conversions call this search at most twice and `from_preset` also copies the L-byte user ID. With the current fixed presets, the search is bounded independently of user input. Sampling labels, decimation, defaults and level offsets are fixed work.
* [Gain stages](../../crates/rusty-air-sdr-core/src/gain_stage.rs) copy three labels on creation and snap with fixed arithmetic. [Lock tracking](../../crates/rusty-air-sdr-core/src/lock.rs) updates counters and age without keeping a sample history. [Serial suffix](../../crates/rusty-air-sdr-core/src/serial.rs) walks backwards at most four Unicode scalars, borrowing the suffix.
* [Receiver and source defaults](../../crates/rusty-air-sdr-core/src/lib.rs) mostly return fixed values, empty vectors or fixed error messages. Unsupported parameter and gain errors copy their keys. `moved` calls the receiver's reset and `start_tune` calls the device's frequency setter, both charged to X and Y.

## Voice and stream routing

[Codec](../../crates/rusty-air-sdr-core/src/codec.rs) registration and lookup move or clone shared handles. Replacing a provider, restoring a thread-local override or ending a call can destroy the displaced implementation. Decoder creation and availability may query two providers. X and Y cover these plugin costs. The default concealment hook returns no audio.

* Packing scans B bits and allocates ceil(B/8) bytes. A missing-codec status copies the codec ID. Call creation, flags, counters, clearing a byte vector, and taking audio move or update a fixed number of fields.
* For resampling, N counts decoded input samples and W counts emitted samples. The outer loop reads each input once, and each phase-loop iteration emits one sample. `push` therefore costs O(1+N+W+R) work and O(1+W+R) extra space. Gain ramps and RMS are separate linear passes with constant scratch.
* `frame` keeps decoded PCM while resampling, adjusts output gain and saves B coded bytes. `silence` emits W zeros. For `conceal`, N and W sum across attempted frames, including overrun before truncation and any zero fill. Each successful iteration advances the loss counter. The six repeat gains and 16-frame limit bound decoder calls even if resampling produces no output. X and Y include decoder work on previous bytes and any decoder state growth.
* `append_audio` moves an incompatible block or extends with N samples. `slot_audio` scans V voices, moves their blocks to individually labelled streams and clones only the P samples of the played voice. Slot numbers have bounded decimal length. Existing destination vectors can still move during growth.

[Frame dumps](../../crates/rusty-air-sdr-core/src/codec_dump.rs) use fixed-size counters and a fixed list of supported identifiers. Starting a stream formats L ID bytes. Encoding a frame creates two hex digits per coded byte. X and Y include all `Write` calls, including partial writes and flush, and any wrapped codec operation. With a linear streaming writer, a line costs linear work in its byte length plus writer-specific buffering. End-of-stream and loss markers have bounded lengths.

## Modes, reports and ownership

[Mode helpers](../../crates/rusty-air-sdr-core/src/mode_impls.rs) use the following bounds.

* Interning clips each key to 64 bytes at a UTF-8 boundary and holds at most 4,096 distinct keys. Both dimensions are hard caps, so a lookup or resize is bounded. Keys are retained for the process lifetime. Directly constructed IDs can be longer. Formatting counts text and padding plus writer work. Serde calls charge actual implementation costs to X and Y.
* Mode search constructs a lowercase haystack of H bytes and lowercases Q query bytes. Each of U words can search all H bytes. O(1+H+Q+U H) assumes linear case conversion and linear substring search in haystack plus pattern length. Total pattern bytes are at most the folded query length. Both folded strings can coexist. Band limits and tuning steps use scalar math.
* Parameter constructors copy L bytes and choice lists add A entries plus their text bytes. Validation scans at most A choice units or parses the L-byte value as a fixed-width number. Errors may copy the entire value. Generic conversions have their own X and Y costs.
* Decode construction, attaching raw bytes and adding a field delegate to `Into` or `ToString`. Field insertion may also move R headers. Reading bytes uses the fallback below. Time acquisition, coordinates, checking an image length and generating a six-character locator take bounded work. Image debug output formats metadata and byte length without traversing pixels.
* Clearing receiver output visits Z owned headers through the nested decode fields, tables, cells, streams, images and text. Primitive sample and pixel buffers need no per-element destruction. Top-level vector capacities survive clearing. Checking emptiness reads only lengths and options.

[Raw byte helpers](../../crates/rusty-air-sdr-core/src/rawhex.rs) scan B bits, bytes or text bytes, including any decoded string passed by Serde. Hex output needs 2B digits and the formatted dump prints 16-byte rows with bounded address width. A nonempty raw slice is borrowed immediately. The fallback scans F field entries plus their bytes for each of seven fixed keys. One parse attempt at a time allocates up to the largest candidate value length M. Invalid text can still reserve this storage.

[Extension shelves](../../crates/rusty-air-sdr-core/src/extend.rs) move N additions or clone N stored records. Generic add and take include drop and clone costs. Mode definitions are fixed-size copies. Signature storage adds A nested elements and text bytes when cloning. A late rejected addition can destroy nested elements, while accepted additions move headers. [Quality reports](../../crates/rusty-air-sdr-core/src/quality.rs) allocate N rows and copy L bytes of keys and verdict, moving value strings. The verdict itself is a fixed comparison.

## Files and native libraries

[File helpers](../../crates/rusty-air-sdr-core/src/files.rs) charge OS and library filesystem work and temporary storage to X and Y, including path resolution, parent creation and sync. L includes expanded paths. B includes file or line bytes, including both compared files and reserved read capacity. Atomic writing borrows its payload. Appending builds a line buffer and checks just the previous final byte. Patient reading tries at most six reads. Setting a file aside compares at most three candidate names and rechecks the chosen target, with two file buffers potentially live. Cleanup enumerates E directory entries plus name bytes and builds K bytes of matching paths plus their headers. Metadata and deletion requests are charged across all candidates.

[Native library messages](../../crates/rusty-air-sdr-core/src/maker_lib.rs) have three distinct costs.

* Discovering directories scans E units of environment and path data, including path headers. Probing T attempted names can try D directories each, building one path at a time. L bounds the largest path, message or description length here. Filesystem and environment operations contribute X and Y.
* Reporting absent libraries uses a vector of unique names. Repeated membership checks can make O(T^2) string comparisons of up to L bytes. `problem` may pay both the directory search and this fallback.
* Following an acyclic error chain of C links creates S total message bytes including separators. Each step can search and recopy the accumulated string. O(1+(1+C)(1+S)+X) work assumes linear substring search. The current string, replacement and one rendered cause occupy O(1+S+Y) peak space. X and Y include custom error formatting and source retrieval.
