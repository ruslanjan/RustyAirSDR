# Platform, rendering and transport costs

This static review covers named stages across 18 packages. Paths use `package/path` for `crates/rusty-air-sdr-package/src/path.rs`. Bounds describe CPU work per operation and peak live storage M, including retained buffers and generated output, excluding borrowed inputs. All expressions in the tables are Big O. For a pipeline, add each invoked stage and sum simultaneously resident storage. Vector capacity can reflect the largest prior input. Device calls, queue wait times, guest instructions, GPU work, compression and network latency require separate measurements.

## Spectrum and waterfall

F is the input spectrum size, D the fine spectrum size, W the stored coarse width, V the stored fine width, H the history depth, X the texture width, P the worker count. All rows below are in [app/widgets](../../crates/rusty-air-sdr-app/src/widgets). The `android/lib::android_main` shim forwards the activity to the same app with constant wrapper overhead.

| Stage | Time | Peak M | Derivation |
|---|---|---|---|
| `spectrum::match_preview_floor`, `band_edges::floor_and_peak`, `floor_of` | F | F | Peak reduction and quantile selection over finite samples. The fallback can repeat the scan. Changing a borrowed preview may copy it. |
| `spectrum_trace::update_peak`, `spectrum_avg::smooth_columns`, `spectrum::ui` point construction | F + D | F + D | Per-bin comparisons and smoothing, one point per finite bin in the chosen slice. Count previous peak length too when remapping. Plot library costs are separate. |
| `waterfall/ring::reduce_max`, `Ring::push` | F + W | WH + W | Max over disjoint ranges preserves narrow peaks. Push writes one row and advances a circular index. |
| `waterfall::feed`, `render_row`, `waterfall_detail::Fine::push` | F + D + W + V + X | H(W + V) + W + V + X | Steady widths and existing textures. Duplicate sequence exits immediately. One new row per active texture uses partial uploads. Row reduction, floor selection and color mapping are linear. Timestamp deque updates are amortized constant. Add resident textures separately. |
| `waterfall/tuning::paint` | H with pan, 1 otherwise | H | One scan of equal-offset runs split at the wrap. Up to H quads, at most two when pan is off. `follow_live` leaves previous rows in place at a stable sample rate. |
| `waterfall/history::follow`, `Ring::shift`, `waterfall_detail::Fine::rebuild` | H(W + V) | H(W + V) | History alignment after a centre change may move every coarse row and reconstruct fine rows. Column intervals are ordered, overlap only at boundaries or repeat one source bin during expansion. Rebuild can hold old and new rings together. |
| `waterfall::upload`, `pan_pixels` | H(W + V + X) | H(W + V + X) + PX | Full recolor after a changed crop, scale, map or resolution. Workers split rows and join before return. The whole-band live path uses at most six workers and only parallelizes images of at least one million pixels. |

At the configured 2,048-row maximum, coarse f32 history alone can occupy **128 MiB** at desktop width 16,384 or **32 MiB** at mobile width 4,096. A 4,096-column fine ring adds 32 MiB at the same height. Misalignment can require an additional column. The live whole-band cache budget of 8,192 × 1,024 texels corresponds to 32 MiB of RGBA8 payload. These are individual capacity calculations, excluding texture duplication, driver storage and transient replacements. A 390-point desktop window still uses its build target's limits.

## Sources, adapters and controls

N denotes complex samples in a block (use the configured block capacity for memory), B bytes on the wire or disk, Q sample capacity, A timestamped blocks retained, K blocks evicted or consumed. Queue costs apply in addition to conversions. Bytes for one complex f32 pair total eight.

| Stage | Time | Peak M | Derivation |
|---|---|---|---|
| `source/queue::cu8_to_complex`, `sdr/feed::{cs8_converter,cs16_converter,cf32_converter}` | B | B + N + 1 | The float converter copies the whole byte block into its carry buffer. Less than one sample remains after a call, but capacity may persist. |
| `source/file::read_some` | B + 1 | B + 1 | Here B is the requested raw byte count after the 1 MiB cap. Even a short read can first allocate B bytes. Decode complete samples into caller output, retain less than one sample, at most one wrap retry. |
| `source/queue::SampleQueue::push_at`, `pop_into` | min(N,Q) + K + 1 amortized | Q + A | Evict oldest samples and timestamp records. Two slices suffice for a wrapped read. One growing deque can copy Q + A entries. A push after a stall can expire many blocks. |
| `sdr/spyserver/mod::decimation_for`, `read_message`, `convert`, `session` | 1 for rate selection, B + N per IQ message | B + N plus queue | At most 20 rates. The reusable body is bounded by the helper's 1 MiB limit. Integer conversion scales in one pass, float conversion copies the body into temporary carry storage and adds a scaling pass. |
| `bladerf/source::read_loop`, `vendor/perseus::convert`, `sdrplay/source::stream` | N | N for block buffers | Convert interleaved words, packed 24-bit samples or separate I and Q arrays. SDRplay uses a fixed 1,024-sample conversion tile. |
| `soapy/stream::read_loop`, `uhd/stream::receive`, `lime/stream::read` | N + K amortized for moving data through the feed | N + Q + A | The SDK-facing receive and consumer read are separate stages. Charge queue push or pop where performed. |
| `fobos/lib::stream` callback, `hydrasdr/lib::on_samples`, `libiio/lib::refill` | 1 plus sink | 1 plus sink | Create a borrowed slice over SDK storage. A downstream copy or conversion adds linear work. |
| `rig/worker::Worker::send`, `status` | 1 per enqueue attempt, S to clone status | 16C + S | Fixed 16 command slots with a dropped-command counter. C and S measure owned command and status sizes. Serial device processing is separate. |

SpyServer uses `sdr/feed::DEFAULT_QUEUE` of 2²¹ samples, **16 MiB** of sample payload capacity, and the default 200 ms queue age trim on push. At 1.475 MS/s an INT16 stream delivers 5.9 MB/s before framing and expands to 11.8 MB/s in memory. A 200 ms arrival interval corresponds to about 295,000 samples, or 2.36 MB of converted payload. This does not predict audio or UI delay.


## Remote service and output

E is events per publish, B total bytes processed in that operation, R registered modes, S sink count, C client count, Y the total bytes of distinct messages still retained. Include the existing snapshot and buffers kept alive by references. For the audio row, N is input frames, J channels, L listeners, and Oᵢ and Qᵢ are new samples and configured capacity of listener i.

| Stage | Time | Peak M | Derivation |
|---|---|---|---|
| `remote/bridge/bridge_impl::publish`, `policy/events::event_line` | E(R + S + 1) + B + P + S + 1 | B + E + S + Y | P counts compared status and parameter bytes. Convert each decode, look up the mode, serialize once for a 512-line ring and call each sink. The 1,399-byte line limit is applied after building the full string. Ring insertion is amortized constant. Add sink work separately. |
| `remote/feeds/fanout::Fanout::send`, `serve_fanout_stream` | C for enqueue, CB for full delivery | C × 1,024 + Y | Share one payload via Arc. Each client has up to 1,024 queued references. A slow client can retain different old messages. A full queue increments a drop counter. |
| `remote/bridge/audio::AudioHub::push` | NJ + L + ΣOᵢ amortized | N + L + Σ(Qᵢ + Oᵢ) | One mono downmix and per-listener linear interpolation. Trim queues to one second after append. Each queue can retain the allocation from a larger block. A contended lock skips delivery. |
| `remote/api/http::serve_ws` frame extraction | B + kB | B + frame limit | k complete frames in B buffered bytes. Draining a Vec prefix repeatedly can move the suffix k times. A frame allows 4,096 payload bytes. The input check rejects lengths above 8,224 after appending a read. Add command parsing and responses. |
| `cli/output::emit`, `text_line`, `json_line` | ER + B, plus Σ fᵢ log(fᵢ + 1) × Lₖ for ordered fields | B + largest encoded record and field map | fᵢ counts fields and Lₖ bounds key length. The JSON estimate assumes a tree map. Plain text visits fields once. Existing input batch remains live until consumed. |

## Store and plugins

T counts searchable bytes including row overhead, U query bytes, L maximum row or path bytes, Z returned rows. Bounds allow comparing an entire word at each candidate position. Assume bounded record structure and fixed-width day keys. For N complex IQ samples in a plugin block, charge retained scratch at the high-water mark.

| Stage | Time | Peak M | Derivation |
|---|---|---|---|
| `store/freqdb::search`, `matches` | T(1 + U) + LZ log(Z + 1) | L + U + Z | Format and lowercase the searchable text, normalize query words for each qualifying row, then sort matching indices by frequency and name. |
| `store/history/query::each_file`, `query`, `history/files::Matcher::line_may_match` | T(1 + U) + Σ hᵢ log(hᵢ + 1) plus index and directory work | I + D + U + L + maxᵢ Bᵢ + Bₚ | hᵢ matches and Bᵢ matched bytes in day i. Daily matches are sorted even on a small page because arrival order can differ from time order. The page Bₚ is retained while scanning further days to compute the total. I and D are index and day-path bytes. |
| `store/history/files::day_files`, `history/query::each_file` setup | dL log(d + 1) + I log(I + 1) + d log(I + 1) | D + I | d directory entries, D bytes of retained paths. Sort the days and deserialize an ordered day index with bounded mode IDs. Include directory enumeration, file metadata and lookup latency separately. |
| `plugin/manage::folders`, `plugin_folders`, `load_order` | dL log(d + 1) per directory plus manifest parsing | dL plus loaded IDs, paths and parser scratch | Sort candidate subdirectories before checking for manifests and applying MAX_FOLDERS. |
| `plugin/mode::process` host preparation | N + ceil(N/4096) | min(N,4096) complex samples in scratch | Measure power, sanitize nonfinite IQ, serialize and write at most 32 KiB per chunk to the guest. Add guest work, guest memory and collected output separately. Fuel is an instruction budget, with no direct wall-time conversion. |

## Weighted experiments

Scores express priorities for experiments. They do not predict actual speedups. Each dimension runs from 1 to 5. Weight interactive relevance 50%, memory opportunity 30% and ease of safe validation 20%.

| Experiment | Relevance | Memory | Ease | Score / 5 | Test before adopting |
|---|---:|---:|---:|---:|---|
| Track row uploads versus full texture rebuilds during live drags | 5 | 5 | 4 | 4.8 | Compare frame p95, texture bytes and frequency alignment across retunes, zoom, resize and scale changes. Preserve narrow peaks. |
| Reuse SpyServer float conversion storage or fuse scaling | 3 | 3 | 4 | 3.2 | Compare FLOAT and INT16 at equal rate, verify partial-sample handling and loss counts. No gain expected for INT16. |
| Precompute frequency query tokens and cache stable normalized fields | 3 | 2 | 4 | 2.9 | Compare filter latency and extra resident bytes. Invalidate on user edits and preserve numeric prefix search. |
| Replace repeated WebSocket prefix drains with one compaction per read | 1 | 1 | 4 | 1.6 | Compare many small frames, partial tails and control frames. Current receive limits bound the absolute saving. |
