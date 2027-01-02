# TETRA receiver and call audio

This review follows the receive path at baseline `5e6f7e84`. It describes what each signal means and bounds work per stage. It does not establish the cause of silence in any individual recording. Sources are relative to [the TETRA mode](../../modes/dmr/src/tetra) unless otherwise noted. This is the TETRA network receiver in the dmr package. TETRA DMO and TETRAPOL use other receiver paths. The main sampling and channel filters run upstream, as described in [radio processing](radio.md).

## Evidence of speech

1. **Signalling.** A set-up or grant in [cell.rs](../../modes/dmr/src/tetra/cell.rs) can add a call to the list. Its traffic can be on another carrier. The list merges observations across receivers.
2. **Selection.** [voice.rs](../../modes/dmr/src/tetra/voice.rs) checks eligibility and selects one timeslot for playback. A start event records selection before the burst's error check and the speech codec result are known. Other timeslots have separate recording streams. A `voice=on` field alone says nothing about audible samples.
3. **Traffic checks.** Look for eligible full bursts and traffic CRC outcomes. An isolated half burst cannot start playback. Keep the eligibility check intact. A call that cannot be decoded should still show its signalling state.
4. **Speech codec.** [CallVoice::frame](../../crates/rusty-air-sdr-core/src/codec.rs) tries to open the external TETRA speech decoder. Missing codec and failed traffic checks are distinct failures. In this revision, a successful invocation increments the frame counter even if the decoder returns an empty sample vector.
5. **PCM delivery.** Measure sample count, peak and RMS separately on the selected output and the numbered streams. Silence, delayed starts and concealment can produce valid PCM without speech. In the baseline app the whole-span list receives remote carrier decodes. Its recorder excludes those rows from audio routing. Verify the selected channel before attributing a silent call to audio hardware.

## Reading the bounds

Both columns give upper bounds in O notation. Big M counts simultaneous state, scratch and output in elements, excluding borrowed input. Count retained vector capacities when estimating resident bytes. Add sequential time, reuse sequential scratch and sum all live channel contexts. Hash lookups assume ordinary key distributions. Count allocation, locks, device latency and external decoder work separately where indicated.

### Synchronization and detection

The receiver runs at 72,000 complex samples/s, with 4 samples per symbol, 255 symbols per slot and 1,020 complex samples per slot. A block advances 48 slots (48,960 samples or 680 ms), retaining 3 slots of overlap. B = 52,020 samples including overlap. M below is memory, never a sample count.

| Operation | Time | Peak M | Reason |
|---|---|---|---|
| `rx::process`, block assembly | N + A H | B | N incoming samples, A completed blocks, H = 3,060 retained samples shifted per drain. Add A times the block work below. `flush` drains voice data and emits end events. It does not demodulate an incomplete tail. |
| `phy::rrc`, `demod::filter`, `mix`, `freq_estimate` | T setup, B T per block | B + T | T = 65 taps per `common::rrc_taps`. The detector subtracts the mean, runs three direct matched filters and two frequency estimates and rotations. At most 10,143,900 sample-tap visits per full block. |
| `demod::fold_peak`, `fit_slot`, `score` | B + D U K | B + U + K | U = 1,020 sample phases, D ≤ 24 folded slots. Each score visits K template positions total across four templates. Normal and mirrored trials give up to 48,960 fits per block. |
| `demod_block` timing and fine frequency | J W (K + V) + J L | J W + L | J candidate slot rows, W = 11 nearby sample shifts, V ≤ 13 adjacent rows. Interpolation and two lag estimates visit linear symbol spans. L = 304 including 24 guard symbols per side and one reference. |
| `coherent::reference`, `evidence`, `soft_bits` | J L P Q | L(P + Q) + J L | P = 8 phase states, Q = 4 steps. Two sliding prefix windows, forward/backward passes and three burst-type trials per retained slot. Working q, gamma, alpha, beta and pri payload is 120L bytes. Retain two 510-float soft-bit arrays and referenced symbols per retained slot. |
| `aach::decode_aach_soft` per slot with synchronization | 3 × 10 × 2¹⁰ + 2 × 2¹⁴ × 3 | 3 × 2¹⁰ + 2¹⁴ | The three metric tables occupy 12 KiB. Two full codeword scans use three table lookups per candidate. The 64 KiB word table is shared, constructed once by encoding 16,384 fixed-size words. All dimensions are fixed here. |

### Logical channels, calls and playback

k is coded bit count, n the trellis length for the indicated code, S = 16 states, I the number of iterative rounds. F counts input fragment bits, R call rows, X the relevant hash table capacity, Y copied output bytes. For audio, Qₐ is peak queued samples, Z output samples and C and M꜀ the time and working memory of one external codec operation.

| Operation | Time | Peak M | Reason |
|---|---|---|---|
| `rx::decode_slots`, `channel`, `phy::decode_channel` and `viterbi23` | k + n S per ordinary attempt | k + n S | Up to two logical channels per slot. Each tries coherent and then differential soft bits, stopping on success. Deinterleave, run n = 2k/3 trellis steps with two branches and four metrics per state, trace back and check CRC. Add fallback work separately. |
| `turbo::decode`, `siso23` | I (L P Q + k + n S) | L(P + Q) + k + n S | Up to eight rounds after both attempts fail. Each round recomputes soft bits and a forward, backward and output pass. CRC success or repeated wrong bits can end early. Two 510-float arrays occupy 4,080 bytes. |
| `frag::feed`, `sds::parse`, `SdsSeen::fresh` | F + Y + X | F + Y + X | Amortized append across a message. Five fragment contexts, with continuation checks at 40 parts and 8,192 bits per message. Hash the report, then scan the table for expiry above 512 entries. That threshold triggers cleanup and can be exceeded. |
| `calls::CallTracker`, `grant::with_grant`, `cell::emit_call` | 1 for fixed slots, X + Y for duplicate handling | X + Y | Check at most four slots. Slot state freshness is 20 s. Separate call-event keys expire at 60 s via a retain scan on every emission attempt. Grant cache clears at 256. |
| `voice::frame` and `slots::slot_frame` | 1 + k + Dₚ plus replay and any stop cost | (Dₚ + 1) k + Qₐ | Dₚ pending bursts in the relevant queue. Expire or transfer them once. A waiting burst stores its soft bits for up to two seconds of advancing stream time. On acceptance, add one play cost for each transferred burst. One main voice context and four recording contexts exist. Each physical slot dispatches to the main path and one numbered path. |
| `traffic::decode`, `decode_tch_s`, `decode_tch_s_half` | k + n S | k + n S | Deinterleave 432 or 216 soft bits. At each protected trellis step compare two transitions and three metrics per state, trace back, validate parity and reorder one or two 137-bit speech frames stored as one byte per bit. |
| `Voice::play`, `CallVoice::frame`, `conceal` | k + Uₐ C + Z₀ + Z | k + M꜀ + Z₀ + Z + Qₐ | Add the traffic decoder above. Uₐ codec invocations, Z₀ input PCM samples before resampling. Missing-burst fill covers gaps up to 34 speech periods. At 8 kHz, one 30 ms speech frame yields 240 nominal mono samples. Keep external implementations opaque. |
| `Voice::take_audio`, `stop`, `flush` | Z + G + E | Qₐ + Z | Add G startup zeros to reach 0.8 s with at least 0.15 s lead, then drain at input speed. Trim E trailing zeros on stop. The post-drain target is at most four seconds (32,000 samples, 125 KiB of f32) per path. A large process call can exceed this before draining and retain capacity afterward. |

### App-side bookkeeping

Paths here start at [app/src](../../crates/rusty-air-sdr-app/src). Strings have bounded length in the common case. Multiply comparisons by the maximum key length if modeling arbitrary labels.

| Operation | Time | Peak M | Reason |
|---|---|---|---|
| `rusty-air-sdr-calls/src/tetra::tetra_call`, `rusty-air-sdr-calls/src/lib::trim` | R + Fₑ per merge, (D + 1) R per trim | R + retained text | Reverse search and repeated lookups in Fₑ event fields. D removals use a scan and deque removal each. The 2,000-row target can be exceeded if every remaining call is active or kept. |
| `rusty-air-sdr-calls/src/desk::publish`, `Desk::row` | R + Y for publication, expected 1 + copied path or error bytes per row | R + Y + retained clips | Filter and compare complete rows under a mutex. Clone only changed or new rows. The ordinary unchanged pass uses constant scratch space. Expiry, deletion or reinsertion can move a suffix into a temporary vector of O(R) row headers. The destination keeps its high-water capacity. Recorder attachments and per-call audio availability govern the row action. |
| `panels/audio/call_rec::tick`, `Tap::event` implementation | Expected R + X + Y + Dₘ + Aₙ Gₘ per tick, Z for each audio message | R + X + Y + Qₘ + retained clips | X sums relevant table capacities. Aₙ call names can each scan Gₘ registered modes. Copy route and tape metadata, drain Dₘ pending messages. Qₘ counts bytes held in queues. Add pending control-message cleanup if the worker disconnects. Call clips use shared PCM handles. Audio clones can be dropped on queue saturation. Disk and compression costs are separate. |

## Weighted experiments

Rank each 1–5 for diagnostic value (50%), speed or memory opportunity (20%) and confidence in safe verification (30%). These scores prioritize tests. They do not predict speedups.

| Experiment | Value / opportunity / confidence | Score | Check |
|---|---|---:|---|
| Distinguish setup, selection, accepted traffic, codec output and nonzero PCM in counters | 5 / 2 / 5 | 4.4 | Compare per-slot and main outputs using synthetic voice tests, missing codec and CRC failures. No speech payload logging. |
| Measure duplicate processing in listener and recording paths | 3 / 4 / 3 | 3.2 | A shared decoder can save work but a late selection has different state and concealment history. Verify independent hold and release first. |
| Profile acquisition and soft access assignment on noisy carriers | 2 / 5 / 4 | 3.2 | Measure time per block, fallback rounds and CRC counts. Preserve all acceptance rules and compare results across both input orientations. |

The [voice fixtures](../../modes/dmr/src/tetra/voice_tests.rs) exercise missing codecs, corrupt bursts, pauses and denied calls. The [slot fixtures](../../modes/dmr/src/tetra/slots.rs) check simultaneous streams. This review excludes external codec internals, protected content, optional generators, every parser branch, hardware output and OS scheduling. It is a static analysis of named stages. The separate replay check below uses local test data.

## Whole-span replay change

Keep the main audio path on the tuned channel. The wide bank forwards the existing recordable slot output and tags a voice start with a channel, timeslot and transmission number. The engine gives decodes priority over background audio. The recorder associates a stream with one call, including when the first samples arrive before the UI sees the row. Unavailable speech, signalling alone and encrypted calls cannot supply a replay. Automatic call recording, when enabled, can now save these additional clips and consume additional disk space.

Use F event fields, S samples per block, T interested taps, K streams, B buffered calls and L previously retained samples in a single clip. Hash costs are expected and table scans count capacities.

| Operation | Big O time | Big M live storage | Tradeoff |
|---|---|---|---|
| [Bank output](../../crates/rusty-air-sdr-wide/src/bank/output.rs) | O(F) per decode and O(1) per moved block | O(1) per channel for four stream keys | Reuses decoded audio. Discards a route if its announcement failed. |
| [Engine delivery](../../crates/rusty-air-sdr-engine/src/worker/tell.rs) | O(T) dispatch plus tap work, O(S) for a recording copy | O(Q S) queued samples for Q blocks | At most 128 mono 8 kHz blocks, each at most 32,000 f32 samples, or 15.625 MiB of sample payload. Drains up to 64 per turn. Full queues can lose audio without blocking the radio. |
| [Recorder](../../crates/rusty-air-sdr-app/src/panels/audio/call_file.rs) | O(1) route lookup, O(S) amortized append and O(1) normal budget check | O(K S) for one block per stream plus retained PCM | Adding an orphan stream scans the pre-roll table. Up to 128 wide keys hold a second each, about 1.95 MiB of 16-bit payload. Release permits a 500 ms tail. |

The running sample count changes on accepted append, eviction and explicit drop. A publication batch still scans the buffer table for heard and held clips. Checking routes for each audible buffer can take O(B K) time in that batch. A shared or growing clip may copy O(L) samples. When over the 64 MiB target, trimming can take O(B (B + K)) to check routes and remove calls. Active clips are exempt from eviction. The target excludes spare capacity, snapshots still in use, separate queues and pre-roll. These bounds describe load, not observed latency.

### Local replay check

Use a paced CS16 recording that contains clear speech on a different carrier. Set `CALLREC_FILE`, `CALLREC_CENTER`, `CALLREC_RATE`, `CALLREC_OFFSET` (Hz), `CALLREC_CODECS` (installed codec directory) and `RUSTYAIRSDR_CODEC_HOST` (absolute path to a compatible app or CLI). Run from the workspace.

```text
cargo test --locked --release -p rusty-air-sdr-app --lib -- replay_real_tetra_whole_span --ignored --nocapture
```

This checks a completed whole-span row and a replay clip with at least one sample above the recorder threshold. It does not test the OS speaker, measure intelligibility or require a specific caller ID. No fixture or decoded audio is included.

Two local Windows runs of the initial optimised routing test with a paced 6 MS/s source processed 40.84 seconds each. Each produced three tagged voice starts and one completed replay after merging, with zero dropped wide input blocks. The repeat took 43.97 seconds including three seconds to drain. The test process used about 42.5 CPU seconds and reached 57.5 MiB peak working set. This measurement predates the graph and new counters. It excludes the external codec host and desktop rendering, and cannot quantify UI lag.

## Call timeline

In TETRA mode open **Calls**, keep **All modes** off and choose **Timeline** after the first call appears. Choose a row for the same details and playback controls as the list. The phone opens the details on a separate screen. Each page uses one time axis for up to eight filtered, merged calls. Times are local receiver observations displayed in UTC. They are approximate when a receiver joins late or the same call spans several carriers. A dot marks a point event or an interval too short to draw. A sampled waveform marks an available replay, scaled to the call interval. The peaks are relative to that clip. A signalling event or a voice start alone cannot establish that the codec produced sound.

[Projection and sampling](../../crates/rusty-air-sdr-calls/src/activity.rs) have no egui dependency. [Rendering](../../crates/rusty-air-sdr-app/src/widgets/calls/timeline.rs) looks up P lanes in R retained rows. Rebuilding the selection costs up to O(R log R) comparisons plus text filtering. An unchanged [selection](call-panel.md) shares its ordered IDs across frames, with O(1 + Q) work to compare Q query bytes and reuse the handle. See the [replay measurements](responsiveness.md#retuning-and-call-history-measurements). Drawing adds O(P log(R + 1) + P W J) time, with P ≤ 8, W ≤ 96 columns and J ≤ 32 samples per column. Scratch space is O(P + W) plus labels and O(P W) retained drawing commands. Clip handles share immutable samples. Neither sample reads nor drawing cost grows with clip duration, although approximate sampling can miss brief peaks.

Sorted row IDs survive expiry and clearing. Finding V rows for an export now takes O(V log(R + 1)) time after filtering and sorting, plus the size of the output. The old linear lookup took O(V R). Neither approach needs a second index. Associating an incoming event with a call still searches by protocol metadata. The independent route selector scans R rows and hashes stream keys using O(K) scratch space. It creates owned stream names only when ownership changes.

## Data visibility

The [cell table](../../modes/dmr/src/tetra/cell.rs) shows nonzero protocol counts for clear basic-link traffic. Protocol discriminators are counted before deciding whether to interpret the payload. CMCE includes call control and short data. The [short-data counters](../../modes/dmr/src/tetra/sds.rs) count recognised status, text, location and other short data after repeat suppression. The counters reset with the cell. Blank packet-data rows mean no basic-link packet units were counted. Advanced-link payloads remain outside this decoder. Reception errors can hide traffic.

Updating the fixed eight protocol counters and classifying each decoded short-data event adds O(1) time and O(1) memory per receiver, including four additional 64-bit counters. This excludes existing parsing and repeat suppression. The cell view adds at most 13 rows per refresh. Counts can include repeated transmissions across frequencies. They cannot establish how many unique messages or people were present.

## Call history measurement

The [benchmark](../../crates/rusty-air-sdr-calls/src/desk_tests.rs) uses synthetic completed calls, checks the equality of published snapshots and looks up every visible ID. Each cell is p50 / p95 in microseconds per whole pass over 100 measurements after 10 warmups. This Windows release run measured the optimisation before moving the same code into the headless crate.

| Rows | Rebuild snapshot | Reuse rows | Scan for each ID | Binary search each ID |
|---:|---:|---:|---:|---:|
| 100 | 86.2 / 127.9 | 7.4 / 7.5 | 2.6 / 2.8 | 1.0 / 1.5 |
| 2,000 | 3,035.7 / 3,760.1 | 260.4 / 272.3 | 1,648.7 / 1,848.9 | 32.1 / 51.2 |

At 2,000 rows the median time fell by a factor of 11.7 for unchanged publication and 51.4 for lookup. Changed rows, rendering, DSP load, end-to-end frame latency and replay stalls require separate measurements.

```text
cargo test --locked --release -p rusty-air-sdr-calls --lib -- time_call_history --ignored --nocapture --test-threads=1
```

## Why the first row had no replay

A 40.84-second whole-span run at 391.447 MHz and 6 MS/s used the installed speech codec. The [replay test](../../crates/rusty-air-sdr-app/src/panels/audio/wide_call_tests.rs) groups the receiver's call identifiers by first appearance in its diagnostic output. It compares each filtered display with a fresh query. Times below are approximate engine positions at collection, including block and UI polling delays.

| Observed row | Setup | Voice evidence | End | Replay |
| --- | --- | --- | --- | --- |
| First, slot 2 | Four carriers near 1.06 s | No voice start, audio stream tag or positive voice-frame summary | Releases near 5.14 s | No buffered clip |
| Second, slot 3 | Three carriers near 3.08 s | Three tagged starts near 3.78 s, then 75, 74 and 75 frames across the copies | Voice ends near 7.19 s reported 2.33 s each, releases near 10.59 s | One merged clip with a nonzero peak above the replay threshold |

The first row's roughly four seconds are elapsed signalling time. All three observed streams belonged to the other call. There was no clip for the player to unmute on the first row. This identifies the boundary at which evidence stops. It cannot determine whether anyone spoke, whether the transmitter sent speech on an unobserved channel or whether the receiver failed to recover frames. No conclusion about intelligibility follows from a sample peak.

One diagnostic run during compilation dropped 51 whole-span blocks. An isolated repeat dropped zero and gave the same two rows. The [call history](../../crates/rusty-air-sdr-calls/src/ingest.rs) now preserves evidence of a voice start or positive frame count across release. The timeline and details use that evidence so an ended signalling-only call can explain the missing replay, while an encrypted call, an unavailable clip after voice, and a playable recording remain distinct.
