# Voice monitor, clips and conversation costs

The [function register](../../tools/monitor_bounds.py) covers 134 production bodies. The [recorder and speech panels](recorder-bounds.md) and [speech library](speech-bounds.md) have separate reviews. These are source bounds, with no device or scheduler timing implied.

## Reading the register

Time counts work per invocation unless a worker lifetime is specified. Peak M includes new retained results, temporary copies and newly allocated capacity. Count existing state separately. Dimensions are at least one. Assume fixed-width numeric parsing linear in input bytes, fixed-size timestamps and geometric vector growth. Hash lookups use expected bucket probes. Include the bytes hashed and charge repeated rehashing when tables grow. A single allocation or release of plain numeric or byte storage uses constant allocator bookkeeping. Mutex, channel and operating system waits can add wall time.

| Symbol | Meaning |
| --- | --- |
| W, Q | Maximum bytes of a field, token, path, label, mode, record line or formatted string in the operation, and bytes of the text query. Include case conversion and lossy path conversion. Use a conservative O(W Q) substring test. |
| S, F | Total input text or settings size, including old values, entries, relevant parsed lists and table capacities cleared or replaced. F counts fields plus their total bytes in one decode. |
| U, T, K | Words before normalization, maximum rows of a lookup table and requested maximum digits. |
| C, P, D, A | Maximum combined clips, pins and removal markers, input pin lines, visited directory entries and total WAV header chunks visited. Count entries added during a scan. |
| N, B | Audio scalars read, written or copied in a block or snapshot, including discarded prefixes, and requested ring capacity in mono samples. |
| L, H, R | Live calls, finished history rows and total relevant call count. Use maxima over the operation. In the monitor R covers L + H. In conversation input R counts all calls. |
| G, V | Number of conversations and total number of talker entries across them. Count both independently for externally supplied vectors. |
| E, M | Number of polls in an idle wait and number of iterations in the worker lifetime, including timeout wakes. |
| I, J | Total work and peak additional space of external operations, including file and OS operations, callback invocations and destruction, logging, thread creation, shutdown and final shared-owner cleanup. For a join include outstanding work that must finish. Count independent concurrent allocations separately. |

## Monitor and audio tap

[Call descriptors and settings](../../crates/rusty-air-sdr-voice/src/monitor/calls.rs) use linear lists of ranges and text prefixes. An ID match can scan the entire list. Comparing many prefixes to one normalized name takes at most their aggregate length plus the name. [Labels and holds](../../crates/rusty-air-sdr-voice/src/monitor/hold.rs) can rebuild every list and label table. A long label key inserted early can be hashed again on each table growth, hence O(S log(S + 2)) expected work for a rebuild and O(S) extra storage. Import splits quoted fields in one pass per record. Merging hashes and compares normalized labels and retains the replacement lines.

[Call tracking](../../crates/rusty-air-sdr-voice/src/monitor/offer.rs) uses an ordered map. A lookup or removal can compare O(log(L + 2)) strings of up to W bytes. A missing target can require scanning all live entries. Housekeeping can finish every live call, expire a hold and rebuild settings on a single offer. Each finish can write a sidecar, clone the call and grow a history deque capped at 1,000 finished calls. The following upper bounds allow deque growth on individual pushes and include the settings pass even for paths that only finish calls.

* SweepT = S log(S + 2) + L (W log(L + 2) + H) + I.
* SweepM = S + L W + H + J. Removal keys and up to L newly retained rows can coexist.

Audio recording extracts mono samples, converts to signed 16-bit and stages bytes for [WAV output](../../crates/rusty-air-sdr-audio/src/wav.rs). Up to 999 filename checks, writes, header synchronization and completion can occur under the same monitor lock used by readers. The history filter clones and sorts live calls before applying the result limit. The heard list aggregates all sources in another ordered map and sorts before truncation. A small page can still wait for a disk operation and process the entire history.

The [engine tap](../../crates/rusty-air-sdr-voice/src/tap.rs) clones audio before trying to send it. A full queue still incurs O(N) work. A successful enqueue increments pending before the worker can receive the item. A rejected send reverses that increment. The worker decrements once after consuming a message. The 256-message capacity bounds message count. For payload space budget O(256 (N + W)) plus sender and worker temporaries. A worker can call housekeeping in addition to processing one item per wake.

* WorkerT = M (SweepT + N + W) + I, using the largest per-wake external cost in SweepT and final cleanup in the added I.
* WorkerM = SweepM + N + W + J, using the maximum per-wake peak and adding cleanup. Retained monitor data and queued items are budgeted separately.

## Clip memory and history

The [clip ring](../../crates/rusty-air-sdr-voice/src/clips/mod.rs) initializes at most 28,800,000 atomic mono samples, 57,600,000 bytes of sample storage. Old generations remain allocated while a tap or snapshot holds a reference. Direct stereo pushes need constant scratch. The engine event first allocates a [stereo vector](../../crates/rusty-air-sdr-audio/src/recorder/stereo.rs). Reading uses saturating differences across concurrent restarts. The snapshot copies its range, rechecks the start and rate, then may drain an overwritten prefix and shift the rest. This still costs O(N) time and O(N) extra space, including when a copied snapshot is rejected.

Folder scans descend at most eight levels. For each candidate a path search and insertion can each scan every clip. Header reads depend on RIFF chunks. The scan needs O(D C W + A + I) work and O(D W + C + J) extra storage including paths, queued directories and a possible vector resize. Retention sorts unpinned indices and then repeatedly finds and removes entries, with up to O(C² W + I) work. A stable path index or batched pruning would need to preserve pinning and removal markers. Unchanged UI frames that call clips() still clone and sort all rows.

## Conversations and callsigns

[Conversation grouping](../../crates/rusty-air-sdr-voice/src/conversation.rs) searches descriptions, sorts by time, tracks open groups in an ordered map, clones matching calls and builds per-group talker maps. The sum of group sort costs is bounded by sorting R records together. CSV sorts G references then formats calls. JSON builds a complete intermediate tree and serializes it, so both copies can coexist.

[Callsign recognition](../../crates/rusty-air-sdr-voice/src/callsign/find.rs) builds character and word vectors. Joining each spoken "x ray" removes a middle vector element. Repeating that pattern can move O(U²) word records. Recognizer lookahead is bounded by the four or six requested digits and a fixed suffix. The lookup tables have fixed sizes in this build. Removing leading zeros one at a time takes O(W²) in isolation, but flight numbers here are limited to four digits. Accepted spans do not overlap, so total retained spoken text is linear in the input. A one-pass compaction of "x ray" tokens would remove the quadratic shifts.
