# Mode lists, favourites and gain controls

The [register](../../tools/picker_bounds.py) covers 42 production bodies in four widget files. Bounds count one call, including work delegated before it returns. Peak M includes new retained data, results, temporary copies and scratch. Assume geometric vector growth and a warm [registry](../../crates/rusty-air-sdr-modes/src/registry.rs). Count registry initialization separately using the [mode costs](modes-bounds.md).

| Symbol | Meaning |
|---|---|
| G | Registered modes, including plugins |
| W | Largest relevant text size in bytes, including a mode's metadata, query, keys, labels, salt, blurb and input strings |
| F | Maximum favourite entries during this call, including temporarily removed or missing modes |
| B, L | Bytes of the saved favourites value and count of top-level entries read |
| R | Mode rows built this call, including duplicates in favourites and rows outside the viewport |
| S, K | Maximum old or new gain stage count and peak number of entries in the stage settings map |
| E, C | Input events and inline choices |
| I, J | Additional delegated work and peak storage from egui, context data operations, text shaping, repaint and layout, storage, parsing, serialization, logging, locking and callbacks whose costs are not expanded here |

Take each dimension as at least one. Include old values discarded on replacement. Sum delegated time over the whole call and account for all simultaneously live data in J, including rendered text and accessibility state. Expand a named callback once. Fixed registry group headings and legacy alias tables are constants in this build. If those tables grow, include their scan lengths per lookup.

## Mode search

[matching](../../crates/rusty-air-sdr-app/src/widgets/mode_picker.rs) calls by_group and filters the result each time. Grouping visits G modes and compares adjacent group strings. A whitespace query still incurs trimming on each eligible mode, O(G W) time. For a nonempty query, [ModeInfo::matches](../../crates/rusty-air-sdr-core/src/mode_impls.rs) joins and lowercases the metadata and lowercases the query independently for each candidate. The sum of word lengths is at most proportional to W. Comparing each word at each possible position gives a conservative O(G W²) bound including text transformations. Failed words can terminate the check early. Results hold references to descriptions. Only one mode's temporary strings are needed at a time, giving M(G + W).

* StarT = F W + I and StarM = F + W + J. A [star](../../crates/rusty-air-sdr-app/src/widgets/fav_modes.rs) checks the ordered vector even if the icon itself is clipped. Its geometry uses a fixed number of vertices. An edit clones the vector of IDs and list markers, searches, and can shift the suffix or grow the vector. Without an edit the local membership check uses constant scratch.
* ListT = G W² + F G W + (R + F) F W + I and ListM = G + F + R W + W + J. Resolving each favourite can scan G definitions. The tree also checks membership to count active favourites, potentially F² comparisons. Every row performs a membership check and can prepare hover text. Group headers and the selected-mode lookup fit the catalog term. The [inline list](../../crates/rusty-air-sdr-app/src/widgets/inline_list.rs) and combo wrappers use this bound when open. Closed pickers can still look up the selected name in O(G W) and build text in O(W) with M(W), plus I and J.
* The tree can collapse groups, but builds the filtered catalog first. Searching expands matching groups. The dropdown visits all matching rows inside the scroll area. R is at most G + F. The blurb helper counts the entire first line even with a short display limit. Include font measurement in I and J. Escape can search E input events twice. The open inline choice list constructs one key at a time, with cumulative widget retention in J.

## Persistence and radio stages

Loading favourites resolves legacy IDs and applies each setting individually. Even initially empty favourites can cost quadratic work in L because every addition copies the previous entries. Missing plugin modes use the [intern pool](../../crates/rusty-air-sdr-core/src/mode_impls.rs) with fixed byte and entry limits. Include hash table growth, contention and retained keys in I and J. Parsing malformed or deeply nested values, formatting diagnostics, and backend I/O remain delegated. Saving filters removed entries and serializes up to F IDs.

GainT = S W log(2 + K) + I and GainM = S W + log(2 + K) + J. [Stage rows](../../crates/rusty-air-sdr-app/src/widgets/gain_stages.rs) consult the [ordered settings map](../../crates/rusty-air-sdr-app/src/settings.rs) and format tips for every stage. A changed slider can insert every nonautomatic stage, then write the selected value. Include key storage and tree splitting. Both storing and retrieving stage lists copy their strings. Snapping a [stage value](../../crates/rusty-air-sdr-core/src/gain_stage.rs) uses bounded arithmetic.

## Profiling priorities

Measure search and scrolling while the [mode tree](../../crates/rusty-air-sdr-app/src/app/side.rs) is expanded. Compare unchanged queries with edits and large favourite lists. Candidate savings include caching normalized metadata and preparing a single membership index per revision. Invalidate on registry and favourite changes, preserve row order and keep temporarily removed rows tied to their originating list. These are review findings. No picker timings were measured here.
