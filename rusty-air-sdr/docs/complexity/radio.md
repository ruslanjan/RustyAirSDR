# Radio processing costs

These are upper bounds per operation on the current Rust source. Paths start under `crates/rusty-air-sdr-<package>/src`. N counts complex samples, F transform bins, W transforms, H retained history, C active channels, T taps, Q queue capacity in elements, R records, B bits or bytes as named and Y delivered elements. A logarithm is at least one. M includes the live working state and returned buffers of the named stage. An upstream slice borrowed from a caller is charged to its owner. A reused Vec can retain capacity from an earlier, larger block.

## Receiver path

For a block, add read + sample conditioning + spectrum + optional detail + channel filters + active decoder + output/tap work. Idle features contribute their retained state even when their time term vanishes. Independent receiver work adds for CPU time. With P cores, elapsed compute time cannot be less than either total CPU time divided by P or the longest dependency chain. Blocking reads and scheduling add wall time.

| Package, source and stage | Time O | Peak M | Derivation |
|---|---|---|---|
| core / tuning and modes / passband | See [channel](channel.md) | See [channel](channel.md) | Work per gesture includes registry and parameter searches. No socket per drag. |
| dsp / noise::clean, iq_balance::process, NCO, fixed biquad, fixed-state demodulation | N per stage | 1 in place, N for materialized output | One bounded update per sample. Cascading K sections multiplies the work by K and holds K states. |
| dsp / goertzel, tone bank | NK | K | K independent tone recurrences on the same input, excluding a caller's block. |
| dsp / fir, channel, resample::run | Σᵢ (Nᵢ + Yᵢ Tᵢ) | Σᵢ (Tᵢ Uᵢ + Hᵢ) + maxᵢ(Nᵢ + Yᵢ) | Count samples in and out at each decimation or fractional stage. U phases of coefficients, one dot product per output with bounded interpolation. Include extra copies if the caller retains intermediates. |
| dsp / spectrum::push, transform, frame, take | N + W F log F + J F | F | Ring wraps at most once per chunk. Window, power, averaging and publication are linear in F for each transform or output frame J. FFT model assumes a preplanned power of two. Sizes 256 through 65,536. |
| engine / worker/step::step, spectrum_taps | N + spectrum + detail + channel + mode + Σ tap costs | N + sum of live stage states + tap queues | Full-resolution bins feed measurement and detail. A drag preview can add work when no full frame arrives. Tap notifications run per subscribed consumer. |
| engine / worker/step::collect_outputs, publish | F + Y + A K | F + Y + Q | Copies the spectrum and owned metadata, shares Arc images and tables. A key updates scan up to K retained entries for bounded-size keys. Y includes metadata, copied references and enqueued payload. Readers holding old snapshots multiply live memory. |
| engine / detail::push, frame | resampling + W D log D + J L | resampling state + D + L | D is the FFT actually performed. Logical detail size can reach 2²⁴, direct transforms cap at 2¹⁶. A narrow view uses mixing, staged decimation and a 2¹⁴ transform. L is the published window. |
| audio / out_ring::push, play | N + Y K | Q + Y K | Copies input frames and converts or fills Y device frames of K channels. The device buffer can be caller-owned. |
| audio / time_machine capture and save | N + B | H + block buffer + output metadata | Ring retention costs sample rate × duration × bytes/sample. Saving B bytes streams over the retained interval. Disk space is additional. |
| fec / crc tables, viterbi_k7::decode | B for fixed CRC, B S for decoding | 1 fixed CRC, B S trellis | 64 states, bounded transitions, survivor decisions for each bit, final traceback. [Shared codes](protocols.md) include other trellises, BCH, RS and LDPC. |
| ais-phy / slice_bits, mlse_bits | A B S | B S | A timing/offset hypotheses each over B symbols and S states, two next bits per state. Backtrack once per search, reuse scratch between trials. Add framing and integrity checks. |
| wide / pfb::process | N + W (T + F log F + C) | T + F + W C | Fold T taps, FFT F channels, copy only requested channels per hop. History compaction is amortized. F ranges from 4 to 256. |
| wide / carrierfind/update | C log C + V + A R + R log R + P | C + R + L | C cells, V total bin visits across cells, merges and tracked windows, A track matching passes of up to R tracks, P prior frequencies, L largest temporary tone window. Include all candidate comparisons in A. |
| wide / multiple receivers | shared front end + Σᵢ channelᵢ + Σᵢ decoderᵢ | shared input + Σᵢ (stateᵢ + queuedᵢ + scratchᵢ) | Concurrent channels keep separate state. Add identification trials by mode, using [mode stages](receiver-modes.md). |
| scan / sweep/analysis::noise_floor_db, flatten_hop_gains | F + Hₚ E log E | F + Hₚ + E | Fixed-count quantile selection iterations and Hₚ hop boundaries with up to E overlapping bins sorted at each. |
| scan / sweep/analysis::find_signals | F | Y | Runs merge one-bin gaps. Peak and centroid loops revisit disjoint runs a bounded number of times. At most 10,000 detections retained. |
| scan / sweep history and CSV | Y R + R log R for matching and ordering, B for regular CSV | R + Y or B | Each detection looks for a matching history record. B counts text and materialized bins. Radio dwell and retune delays are separate. |
| tools / capture, ssbconv/scanner and book_list | O(N + H) on prefix removal, A log A to rank candidates, R log R to order fixed-size keys | H + A + R | Removing a Vec prefix can shift the remaining samples. Charge matching of candidates to tracks separately, up to A times the track count for linear search. |
| tools / df/position::stansfield, ml_fit | I R | R | I iterations over bearings with bounded geodesic refinement. Gauss–Newton has at most 30 passes. |
| analysis / transponders | [Service costs](services.md) | [Service costs](services.md) | One owned snapshot per search. |

## Two cases where the nested loops matter

**Faint signals.** In `dsp/src/faint.rs`, running medians use selection at a stride proportional to window length. The box widths double and the stride grows with the width, so the sum of windows evaluated is O(F). Prefix sums make each box score constant-time. Sorting A candidates costs O(A log A). Suppressing overlaps checks up to R accepted boxes for each candidate. For J merged narrow detections, the [indexed comb search](dsp-bounds.md) tests pair distances and half-distances. It visits the cheaper of all J peaks and the predicted teeth. Total work is O(F + A log(1+A) + A R + R log(1+R) + J² + F J log(1+J)), with O(F + A + R) memory including the index.

**Robust direction finding.** In [position](../../crates/rusty-air-sdr-tools/src/df/position/mod.rs) let R be the number of bearings, P = R(R−1)/2 and K = min(P,400). Previously the solver materialized P pairs even when using only K and its second mask could do R linear membership scans. The new [pair generator](../../crates/rusty-air-sdr-tools/src/df/position/pairs.rs) enumerates small sets and otherwise binary-searches cumulative row sizes for the same seeded ranks, including repeat draws. The refit mask writes by index. Time changes from O(R² + K R + I R) to O(K log R + K R + I R), peak storage from O(R² + R) to O(K + R). For fixed caps the new large-input bound is linear in R. For 10,000 bearings on a 64-bit target the old pair payload alone was 49,995,000 × 16 = 799,920,000 bytes. The sampled payload is 400 × 16 = 6,400 bytes. These figures exclude spare capacity and station data. Tests compare exact order and draws around the cutoff and exercise one million inputs at the index-generation stage.

## Budget at the reported stream rate

At 1.475 MS/s, interleaved 16-bit I/Q is 5.90 MB/s before framing, or 11.80 MB/s as Complex32. One 65,536-bin f32 snapshot is 256 KiB. Copying that spectrum 30 times per second would move 7.5 MiB/s per copy, even with zero decoder output. A 10 ms block at that rate holds 14,750 samples. Sustained processing above 10 ms per such block in a serial stage grows a queue until it drops data or blocks. These are budgets. The changes here do not establish improved live receiver frame times.
