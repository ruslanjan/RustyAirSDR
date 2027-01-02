# Rust function cost register

Generate the register from the `rusty-air-sdr` directory with Python 3.10 or later. No package installation is needed.

```text
python -B tools/test_function_audit.py
python -B tools/function_audit.py --output ../../RustyAirSDR-functions.tsv --coverage docs/complexity/coverage.tsv --check
```

[Package coverage](coverage.tsv) separates tests, declarations and production candidates. The manual, primitive rule, open and declaration columns add up to the candidate count. The check fails on missing packages or any production body without manual review in calls, [voice codecs](codec-bounds.md), reports, IPC, analysis, updates, core, DSP, engine, [HydraSDR](radio-bounds.md), [built-in modes](modes-bounds.md), [source](source-bounds.md), [store](store-bounds.md), [decodes](decode-bounds.md), audio, wide, FEC or the sibling TETRA signalling package. The check also covers the spectrum and waterfall widget files plus view.rs, auto_levels.rs and band_edges.rs within the app widgets directory. It checks the [Airspy and shared radio](radio-bounds.md), [TETRA receiver](tetra-bounds.md), [call panel](call-panel.md), [tuning, status and gestures](gesture-bounds.md), [application flow](flow-bounds.md), [platform panels](panel-bounds.md), [scan channels and source controls](scan-panel-bounds.md), [wide panels](wide-panel-bounds.md), [mode and gain controls](picker-bounds.md), [receiver and search controls](receiver-bounds.md), [recording library](library-bounds.md), [audio panels and speech program lookup](recorder-bounds.md), [speech and captions](speech-bounds.md), [monitor and clips](monitor-bounds.md) and [receiver output](decode-bounds.md) files as well. A change to an unreviewed package still appears in the report.

The summary also works without `--output`. Each row has a source path relative to this workspace, 1-based line and character column of the `fn` token, inclusive end line, name, estimated source category, tokenised inputs, time and memory terms, status, loop sites, cost evidence, open dependencies and a package review link relative to this directory. A column distinguishes definitions on a shared line. Names can repeat. Compare the source at the relevant revision before reusing a row.

**Read the status before quoting a bound.** This register exposes work still requiring review. An `open` row has unresolved terms. A package review can cover one path through an open function without resolving all of its other paths. Function counts and algorithm counts differ. A single algorithm may span several functions, and a single function may select several algorithms.

## Coverage

[The scanner](../../tools/function_audit.py) walks the same package `src` trees as [the package index](packages.tsv), including the sibling Rust workspace. It handles nested comments, ordinary and raw strings, lifetimes, inline methods, nested function items and function declarations. For example, the inline operator methods in [KAWS](../../../rust/rusty_air_sdr_kaws/src/cplx.rs) are visible even when an `impl` and a type declaration precede the method on the same line. A named macro template such as `fn $rx` has its own site. The older anchored line count misses these forms.

The source categories use test attributes, conventional test file names and test-module paths. `production-candidate` can include unused, platform-gated or test-only code. This is a lexical scan. It does not resolve arbitrary conditional attributes, compiler-generated or expanded code, dynamic plugins, external library internals, code under package `tests` or `examples`, build scripts, the separate plugin SDK, C++ or non-Rust sources. Closures and anonymous blocks are attributed to their enclosing function. Nested named function bodies have separate rows. A trait or foreign declaration with no body gets `declaration` and unknown costs. No macro expansion count is implied.

## Reading open terms

Time is per completed invocation for fixed source and machine word size. Peak M includes the output and extra live memory attributable to the operation. The model excludes input that already exists, wall time waiting on external devices and work after an asynchronous handoff. Charge deferred work to the operation that drives it. For end-to-end workload estimates include queue depth, retained state and downstream workers separately.

| Term | Meaning |
|---|---|
| 1 | Fixed local work on one pass through the source |
| L | Total trips through visible loops. Sum inner trips over all actual outer iterations. A triangular loop can contribute n(n-1)/2. Nested or consecutive sites require separate trip counts. |
| C | Sum of the work of executed call, method and macro sites, including path multiplicities and iterator consumers. Resolve dependencies first. A callback that runs per element adds its cost for each element. |
| X | Residual work including implicit operators, dispatch, destructors, compiler-generated effects, closure and async execution, and any unrecognised operations. X stays open even for a function with no apparent calls. |
| F | Invocation frame and local storage, parameterised by concrete type sizes |
| A | Peak additional live storage retained by the invocation, including output, buffer capacities and old allocations during growth |
| P | Additional peak storage of nested operations, including active recursive frames and temporary allocations |

For example, `O(1+L+C+X)` and `O(F+A+P)` are conditional cost expressions. They do not establish any bound in input length until their terms are resolved. The `loops` and `costs` columns give candidate sites and line numbers, including likely ordering, search, waiting, iteration, movement and allocation sites. These are spelling-based hints. A `map` can be lazy, a `for` token can belong to a type, and a method named `sort` can be user-defined. A repeated name can indicate recursion or an unrelated method. Review actual types, control flow, ownership and allocation lifetimes.

## Narrow closed cases

`scalar-expression` accepts a restricted vocabulary of primitive values and operators. `slice-size` covers a direct length or emptiness check. `copy-primitive-slice` copies a slice of fixed-width primitives and includes the result, with |a| denoting the element count of argument a. These are conditional on ordinary Rust primitive, slice and inherent method resolution, no shadowing, a fixed machine and successful completion without panic or instrumentation. They are source rules rather than compiler proofs.

## Locally reviewed bounds

See the [core](core-bounds.md), [DSP](dsp-bounds.md), [engine](engine-bounds.md), [audio](audio-bounds.md), [whole-span receivers](wide-bounds.md), [display](display-bounds.md), [signalling and FEC](voice-bounds.md), [calls, reports and IPC](service-bounds.md) and [analysis and updates](services.md#function-register) reviews for additional manual-local rows and their dimensions. The table below covers the original call history and app review. A token checksum reopens the row if the local function text changes. Reviewers must separately revisit called functions, type changes and invariants. The following symbols are local to this section. Hash lookups use expected costs and growth is amortised. Release of fixed-element buffers assumes constant-time allocator bookkeeping. Input rows and retained audio are excluded from auxiliary memory. See also [TETRA receiver costs](tetra.md).

| Source and operation | Derivation |
|---|---|
| [History](../../crates/rusty-air-sdr-calls/src/lib.rs) row_index, find, find_mut | R retained calls stay in increasing ID order through removal. Binary search halves the remaining range, giving O(log(R+2)) time and O(1) extra memory. Deque indexing is constant. |
| History active_encrypted, trim | Reverse search visits at most R entries. D removals can each scan and shift O(R) entries. Include a last scan and Y units of metadata destruction. Both operations use O(1) scratch. |
| [Recorder publication](../../crates/rusty-air-sdr-calls/src/desk.rs) update_rows | In the publication path R includes old, scanned and new rows, and Y includes metadata elements and bytes compared, copied and dropped. Both cursors move forward, giving O(1+R+Y) expected time. Unchanged rows need constant scratch. A shift can split off a suffix, resize a destination and copy changed metadata, giving O(1+R+Y) worst-case extra memory. |
| [Timeline](../../crates/rusty-air-sdr-calls/src/activity.rs) reception, elapsed, of, interval, amplitude | Reception combines the encrypted flag, clip availability and persistent voice evidence with O(1) time and memory. Elapsed time and interval use a fixed number of scalar operations. Axis construction takes two scans of P calls with constant scratch. The sampled waveform takes O(1+W J) work for W output columns with at most J samples each, and O(1+W) extra storage. W is capped at 96 and J at 32. |
| [Tapes](../../crates/rusty-air-sdr-app/src/panels/audio/call_file.rs) remove_buf, trim, drop_call | A single expected constant-time map removal adjusts the total. Dropping a call also scans the B buffered IDs. The normal trim check is O(1). Over budget each of B candidates can require a route scan at capacity K and a deque shift of up to B entries. All three use O(1) scratch. |
| Tapes held, heard | Both scan buffer-table capacity H. Held can also scan route capacity K for each of B buffers. Output maps use O(1+B) storage. Completed PCM uses shared handles. |

## Review procedure

Start with production candidates on measured slow paths. Resolve each hot operation to concrete input dimensions and include work charged on other threads. Check the open dependencies, record the source assumptions, compare workloads across sizes, and rerun the register after edits. Add a manual entry only with supporting derivation and independent review. If the evidence no longer holds, remove the entry or leave it open.
