# Audio, video, transmit, geolocation and amateur radio

This review covers selected stages in nine packages. Paths start at `crates/rusty-air-sdr-<package>/src/`. Each row is per call unless stated otherwise. Big O counts CPU work. Big M means peak live storage in elements, including stage state and owned outputs, excluding borrowed inputs. Both columns give asymptotic upper bounds. Count vector capacity when a worker retains buffers. Logarithms are at least one. Allow amortized vector append and fixed-width arithmetic. Hash table expectations assume ordinary key distributions. Network waits, disk latency, scheduling and external decoder, speech or orbital library internals need separate measurements.

## Audio processing and service boundaries

| Package and source | Big O | Big M | Derivation |
| --- | --- | --- | --- |
| ac4 · `filterbank.rs` Dct4Plan::new, fft2, dct4, fb_block | O(r p log p + p r² + F) | O(n + F) | n = 2rp coefficients. F is the full frame size, which can exceed n. The overlap shift touches the full frame. r is 1, 3 or 15. The plan computes p bit reversals. Each transform runs r radix-two FFTs of length p, combines the r branches at each index and applies linear windowing. Reuse the plan between blocks. |
| ac4 · `spectra.rs` packed_spectrum, noise_fill, unmix | O(G + B + N) | O(N + G + B) | G groups, B visited scale-factor bands, N total coefficient visits across the bands. Band reduction and filling take a bounded number of passes. Include spectral arrays and band metadata. Fixed lookup tables cost extra at initialization. |
| codecs · `wire.rs` read_request, read_reply, write_reply and `host.rs` serve | Expected O(B + S + D) per decode | O(B + S + H + M_D) | One hash lookup among H handles, B request bytes, S PCM samples. The helper serializes 2S bytes, then copies those into a framed reply. Request header is 9 bytes, reply header 5. Input cap is 16 KiB. D and M_D cover the foreign decoder work and all its live state. A worst-case handle lookup can add O(H). |
| codec-fake · `lib.rs` rusty_air_sdr_speech_decode | O(1) ordinary case | O(1) ordinary case | Fixed prefix tests, fixed 160-sample output and a phase counter. This is a test fixture. Fault branches include nontermination and a 64 × 32 MiB allocation. A normal return bound does not cover those branches. |
| voice · `segmenter/mod.rs` block | O(N + P) for a quiet block | O(N + P + A) | N input samples, P pre-roll capacity and A retained active samples. The floor uses the most recent 100 levels. Front removal from the pre-roll vector can shift P samples every block. Add finalization when an active segment ends. |
| voice · `segmenter/mod.rs` speech_envelope_features, resample_mono | O(99E + 24Y) | O(E + Y) | Direct spectral sums on E envelope values for 0.5 through 25 Hz in 0.25 Hz steps. The segmenter caps E at 4,000. Each of Y resampled values uses up to 24 taps. The equal-rate path just copies Y values. |
| voice · `transcribe/transcriber.rs` cutter, job queue only | O(1 + J) | O(QY) | Pop J oldest jobs before pushing one. Normally at most one eviction, more after lowering the cap. Q queued segments each have at most Y samples and bounded metadata. Add in-flight segments, per-source buffers and the model separately. |
| voice · `clips/mod.rs` push, snapshot, clips_to_delete | O(N + S + C log C) | O(R + S + C) | N ring writes, S copied samples including any overwritten prefix, ring capacity R. A separate retention pass sorts C clip indices by time. |
| voice · `conversation.rs` group_conversations | O(N + C log C) | O(C) | For bounded fields and filters, scan N calls, sort C matches, use ordered maps for grouping and speaker totals, then sort each speaker list and the groups. For variable metadata add cloned bytes to M and copy work to O, and scale string comparisons by common prefix length. |

## Video and transmit

| Package and source | Big O | Big M | Derivation |
| --- | --- | --- | --- |
| videogen · `picture.rs` scale_rgba | O((w + W)(h + H)) | O(WH) | Resize a w × h source patch to W × H. Across one axis the floor and ceiling bounds revisit at most a constant number of extra source columns per destination column. Multiply the two axis sums. Output uses 4WH bytes. |
| videogen · `mpeg2/mod.rs` encode, code and `mpeg2/slice.rs` encode_row | O(A(P + B)) | O(P + B) | P pixels, B maximum coded bytes per attempt. Fixed 16 × 16 macroblocks and 8 × 8 transforms. Cached intra rows still need hashes and byte copies. A includes retries with increasing quantizer level up to 32 and a possible repeat picture. Reference, row cache and old and new outputs can coexist. |
| videogen · `mux.rs` run_until, one, tables | O(K + J(1 + A)) | O(K + Q + A) | K transport packets of 188 bytes, J table emissions, A audio PIDs and Q peak queued bytes across video, audio and table queues. Bounded service labels. A video packet advances a position in the front frame. |
| tx · `voice.rs` VoicePayload::fill | O(NT) for SSB, O(N) for FM | O(T) | N output samples, T = 127 Hilbert taps and ring history. Assumes constant-time audio input. Add the input recording and caller-owned output when budgeting the session. |
| tx · `session/worker.rs` run, after payload generation | O(N + H + W) per block | O(N + H) | Level and limiting visit N samples. Draining the front of the tap can shift H retained samples. W includes all sink calls and their work. A zero-progress write sleeps and retries, so N alone cannot bound completion time. |
| tx · `preview.rs` render, waterfall | O(N + D + RF log F) | O(C + RF + M_D) | Reserve C samples even if filling stops after N. C ≤ 2²¹, or 16 MiB of complex f32 payload, plus an 8,192-sample work buffer. D and M_D cover generation. Waterfall uses up to R = 96 rows of F = 512 bins. |
| tx · `measure/mod.rs` welch_psd | O(SF log F) | O(F) | S selected segments, Hann weights, one reusable FFT plan, scratch and an accumulated spectrum of F power-of-two bins, 8 to 2²⁰. |
| tx · `measure/mod.rs` obw_hz, obw_below_peak_hz, check_mask | O(F), O(F), O(F(1 + L)) | O(1), O(F), O(F) | Two edge scans, prefix sums for smoothing, then a vector of in-band indices and per-bin interpolation against up to L mask points for the respective calls. |
| tx · `measure/mod.rs` papr, papr_at_probability_db | O(N) each | O(1), O(N) | Peak and average are reductions. The percentile version materializes N f64 powers and selects one order statistic in place. |

## Position, propagation and records

| Package and source | Big O | Big M | Derivation |
| --- | --- | --- | --- |
| geo · `passes/orbit.rs` find_passes, ground_track | O((S + P(log(Δ/0.5) + 40) + G)D) | O(P + G + M_D) | S coarse observations in a window ≤ 40 days, intervals Δ = 20–600 seconds, two bisected boundaries and up to 40 peak refinement steps per pass. P ≤ 1,000 passes and G ≤ 10,000 separate ground points. D and M_D are per propagation call. |
| geo · `airports/mod.rs` AirportDb::search | O(B + (A + 1)T + R log R) for bounded fields and tokens | O(T + R) | A airports, T tokens, B frequency entries inspected by the optional filter and R matches. Lowercase and score each record, sort all matches before truncation. With arbitrary text charge actual substring search and normalization work and the largest normalized record and query. |
| geo · `tiles/service.rs` plan_area, enforce_cap | O(Z + K), O(D + F log F) | O(Z + K), O(F) | Z zoom levels, K materialized tile keys. Cache enforcement walks D directory entries and can sort F PNG paths by modification time. Assume bounded path lengths. |
| geo · `track.rs` feed, evict_oldest | Expected O(B) ordinary update, O(B + C) with eviction | O(C + AP + L) | B ≥ 1 decoded field bytes with bounded identifiers, C hash table capacity, A named tracks of up to P points, L loose points. A deque keeps recent fixes. Kinematics uses at most nine. Eviction scans the table. Assume stable limits and amortized insertions. |
| prop · `hf/coefs.rs` map_coefs and `hf/field.rs` mag_field | O(SK), O(N²) | O(S + K), O(N²) | S temporal coefficients over K geographic terms, excluding static coefficient data. Magnetic field recurrence uses triangular loops and square tables of degree N = 6. |
| prop · `hf/predict.rs` chart | O(24FD) | O(24F + M_D) | F frequencies and 24 hours. Each cell calls predict with cost D and scratch M_D. Reliability and SNR alone use 192F bytes. Include the path’s short or long range hop model in D. |
| prop · `itu/mod.rs` slant_gas_db | O(H(O₂ + V)) | O(1) | H ≤ 4,999 height iterations. Each evaluates fixed oxygen and water line lists of lengths O₂ and V. Only scalar accumulation beyond those tables. |
| ham · `adif.rs` scan | O(B log K) | O(B) | B input bytes, K maximum distinct fields in a record. The cursor advances over tags and values. Each ordered-map insertion compares its tag at most O(log K) times, with comparison cost bounded by that tag’s length. |
| ham · `log/logbook.rs` import_adif_bytes, find_dupe | O(J(R + J)) | O(R + J) | Duplicate filtering for J imported records scans the growing log of R initial entries in reverse. With bounded fields the new entries and undo step occupy O(J). Add parsing, any enrichment callbacks and previous history maintenance separately. |
| ham · `aprs_board/board.rs` add, wx_add | O(R + H) | O(R + H) | For bounded messages, reverse-scan up to R messages for duplicates or acknowledgement. Front drains can shift the remaining entries. Weather updates retain up to H historical observations. |
| ham · `contest/mod.rs` dupe, cabrillo | O(R), O(R + B) | O(1), O(B) | With bounded calls, one duplicate check scans R contacts. Checking every insertion costs O(R²) over the session. Cabrillo export writes B bytes. |
| ham · `echolink/proto/packets.rs` walk_rtcp, sdes_item | O(B) | O(1) | Subpacket lengths advance a cursor through B bytes. Item values have a one-byte length. This bound covers the SDES visitor. Other visitors contribute their own work. |

## Changes to measure

These are candidate experiments. Score = 3 × expected CPU benefit + 2 × memory benefit + ease of verification. Each input ranges from 0 to 3, with higher values more favorable. The weights prioritize frequent work. These are engineering judgments without timing data.

| Experiment | CPU | Memory | Ease | Score / 18 | Cost and validation |
| --- | ---: | ---: | ---: | ---: | --- |
| Use ring storage for quiet pre-roll and TX tap history | 3 | 0 | 2 | 11 | Avoid front shifts. Joining a wrapped sample range can require a copy. Compare sample order and first voiced block across wrap and resize. |
| Size the initial TX preview reservation to expected payload length when known | 1 | 3 | 2 | 11 | Short previews could reserve less. Underestimates add reallocations. Test long and early-ending payloads and report peak capacity. |
| Accumulate in-band power and count directly in check_mask | 1 | 2 | 3 | 10 | Removes up to F temporary indices. Preserve summation order and test empty, off-center and partially sampled masks. |
| Index contest duplicates by normalized call, band and mode | 2 | 0 | 3 | 9 | Expected constant lookup at O(R) extra state for bounded keys. Keep the existing scan as a test oracle. |
| Precompute the Hann factors for speech-envelope analysis | 2 | 0 | 2 | 8 | Remove repeated window cosine calls without changing the frequency grid. Check classifier decisions near thresholds and measure allocation overhead. |

Keep the existing codec helper boundary for crash isolation. Moving individual PCM samples, transform bins or macroblocks to a service would add serialization and queueing at each iteration. If an entire render or chart job moves to a worker, first measure queue depth, cancellation latency and the extra live output buffers.
