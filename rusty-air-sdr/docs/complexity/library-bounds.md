# Recording library

[Catalog](../../crates/rusty-air-sdr-app/src/panels/audio/rec_library/catalog.rs) owns discovery, ordering, legacy filename migration and filtering. [The panel](../../crates/rusty-air-sdr-app/src/panels/audio/rec_library.rs) owns edits, focus, scrolling and refresh timing. The catalog borrows the notes for a search and returns an iterator of borrowed rows. It has no egui dependency. [The register](../../tools/library_bounds.py) covers the 30 production bodies in these files under the [common cost model](function-audit.md).

## Work and peak memory

Use D directory entries, C candidate files, A probes attempted, R retained rows (at most 500), V matches, B note map entries and T tags before deduplication. R and T include the prior sizes when old state must be dropped. P bounds path and filename bytes, L bounds a note or tag, Q bounds search bytes, and W counts query words. Byte bounds include one for empty values. H and K bound work and peak storage for one header check including companion file lookup and [source probing](source-bounds.md). Neither is a universal constant. SigMF sidecars can be read in full.

| Term | Time O | Peak M | Reason |
|---|---|---|---|
| ScanT, ScanM | P(1 + D + C log(C+2)) + A H | P(1 + C) + K | Enumerate, sort candidates by descending modification time then ascending name, and probe in order until 500 accepted rows or exhaustion. Rejected IQ headers and duplicate data files can force A = C. An audio WAV with an unreadable header still counts as a row with unknown duration. |
| ReplaceT, ReplaceM | 1 + R(P log(B+2) + L) | (1 + R)P + log(B+2) | Release prior rows, clear indices and move old notes to new names with ordered map operations. Values move without copying. |
| FilterT, FilterM | Q + R(P log(B+2) + (1+W)(P+L) + Q) | Q + R + P + L | On a new search, lowercase and split once. For each row search the combined filename and note for all words using linear substring search per word. The temporary text dies each iteration. |
| TagsT, TagsM | 1 + B L + T L log(T+2) | 1 + T L | Read saved notes, copy tags, sort and deduplicate. |

I and J in the register denote aggregate work and peak memory in the calls to egui, OS integration and [note persistence](../../crates/rusty-air-sdr-app/src/panels/audio/rec_notes.rs) executed by the operation, including owned UI text, editor state, loading and saving note maps. Count a path metadata call as O(P) for local conversion. Filesystem waits, locks and waiting for saves affect wall time separately. Loading can wait up to two seconds on saves. Leaving an edited field can wait up to five seconds for its save result.

A repeated search checks the original query in O(Q) time and O(1) extra space. The catalog retains O(R + Q) indices and query bytes at peak capacity, alongside the recording rows. An empty search rebuilds in O(R + Q) without note lookups. Creating the iterator takes O(1), consuming it O(V) with O(1) extra space. The desktop still draws each matching row and visits its note, while the phone draws each match and at most one editor. The panel still pays layout costs even on a cache hit.

## Responsiveness and checks

A folder replacement invalidates the index even for equal row counts. Note edits and saves invalidate the query, including when Android merges notes. Selecting a tag changes the filter before rendering that frame. A full reload records the directory state before header reads and resets the periodic check so it avoids another immediate scan. Ordinary frames skip the filesystem check for up to one second. A reopen or directory change can still run a synchronous scan. Moving it to another thread would require handling stale results across folder switches, access changes and concurrent note edits.

Run `cargo test -p rusty-air-sdr-app --lib rec_library` for ordering, cap, Unicode filtering, note changes, row replacement and existing file tests. Run `cargo test -p rusty-air-sdr-app --lib -- measure_library_filter --ignored --nocapture` for a comparison of the former clone loop with the catalog. Both consume the lengths of the same 500 names over 200 iterations. Timings exclude drawing, file reads and note persistence.
