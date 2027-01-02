# Receiver algorithm costs

[Mode ownership](modes.tsv) maps the 409 IDs in `crates/rusty-air-sdr-modes/data/mode_outputs.tsv` to 67 packages and ten local modes. The mapping joins the last column of every `modes/*/PORTED.tsv` to the first output column. The sole unmatched port, `navic`, has source under `modes/dgps/src/navic` and no entry in that package’s `MODES`. Installed features and plugins may change the live registry.

This is a static review of selected receiver stages in each package. A row names the loops it models. Different modes in one package may take different paths. The table does not certify every function, test generator, third-party codec, host plugin, or end-to-end receiver bound. Measure the active mode and actual input sizes before using these costs to diagnose lag.

## Reading the estimates

Each time expression is inside Big O. Each Big M expression bounds peak live storage in elements, including relevant state and scratch for the named stage, excluding caller-owned input and program code. Scale each term by its element size for bytes. A complex f32 sample costs 8 bytes, an RGBA8 image 4 bytes per pixel. Account for allocation capacity left over from larger prior blocks. A drained vector can retain all its storage.

* N counts input samples or symbols visited. B counts bytes, bits or symbols in the block under discussion. T counts taps per output. F counts transform points. W counts windows, including overlap. K counts carriers, tones or patterns.
* A counts candidates or attempts, C channels, G search choices, L span or pattern length, U additional choices, V variants. R counts records, Q queued items, H retained history per stream, P pixels and Y emitted data size.
* S counts trellis states or satellite codes, I iterations including an initial check for LDPC, E expanded parity graph edges. D means work of one delegated operation and M_D its scratch unless the row gives D a local meaning. Products use juxtaposition. All logarithms mean at least one. Fixed-width numeric comparisons and bounded protocol strings cost constant time.
* Add the work of called algorithms, including the shared DSP and FEC primitives, per invocation. Sequential scratch can be reused. Sum simultaneously live state, scratch and queued output, including Y for retained packets, audio or image bytes even when only loop overhead is shown. Row sums across different branches describe the listed stages if each runs once.
* A direct FIR at N output positions costs O(NT) work and M(T) history plus outputs. A planned transform costs O(F log F) with M(F) data and plan-specific scratch. Fixed-degree sparse LDPC iterations visit O(E+B) entries and retain M(E+B) messages and beliefs. A bounded-branch trellis costs O(BS) and M(SL) with traceback depth L, up to M(BS) with full survivor storage. Add interleaver and codec buffers separately.

## Shared mode crate

Paths here are relative to `crates/rusty-air-sdr-modes/src`.

| Source and operation | Big O time | Big M storage |
| --- | --- | --- |
| `registry.rs`, `extra.rs::merge` with b built-ins, p plugins, n = b+p, g groups and maximum compared string length l | O(l[p(n+g) + g n log n]) for collision checks, validation and stable sort by a linear group lookup. Paid once during registry construction. | M(n + refused diagnostic bytes) including sort scratch. Plugin discovery has separate cost. |
| `registry.rs::get`, `lookup`, `by_group` | O(nl) scans. Grouping walks the ordered list once. | M(1) for an ID scan, M(n) for returned groups. |
| `channel_edges.rs::resolve`, `channel_width.rs::channel_band`, `shown`, `in_use` with J parameter bytes including candidate labels | O(J) for parameter scans, ranking and parsing, plus O(nl) on a registry lookup | M(1) for borrowed settings apart from returned strings. Shortwave normalization can copy M(J), and collecting owned live controls can also cost M(J). |
| `analog/{voice,ssb,nfm,wfm}.rs::process` for AM, USB, LSB, NFM and FM | O(N + Y) sample and audio traversals plus resampling, channel filters, stereo and optional data decoders | M(N + H + Y) for fixed ratios, filter histories, intermediate blocks and audio |
| `aprs/demod.rs::sample` | O(N(T+C)) for tone taps and C parallel decision chains, plus processing accepted frames | M(T + CH) |
| `pocsag/rx.rs::eval_sync`, `advance` | O(N + A L) for A sync checks over L offsets including three search rates and locked timing refinements, plus message decoding | M(H + L + B) including partial message |
| `adsb/demod.rs::feed`, `viterbi` | O(NT + A B S) at fixed samples per bit, fixed timing trials and B ≤ 112 bits per candidate. Add noise window sorts and optional cancellation and tracking. | M(H + BS + T) including chunk storage, input sliced in blocks of 8192 |
| `ais/collide.rs::power_windows` | O(N + A² log A) for A energy edges, all qualifying pairs and stable sort before retaining six | M(N + A²) including cumulative power and pairs |
| `acars/rx/soft.rs::decode_block` | O(B + A log A + U³ log U) with A alternatives, U = min(A, 24), fixed-width syndrome lookup and sorted singles, pairs and triples | M(B + A + U³). The 200-try budget per block start limits checks after allocation. |

For AIS, `decode_collided` repeats up to `max_layers + 1` rounds. Each can invoke the physical decoder on the full burst, up to six split windows and up to `max_candidates` extra frequencies. For G grid and hint entries and K tried frequencies, allow O(GK) separation checks and M(G+K) storage. Comparing each of R returned payloads against all prior payloads costs up to O(R²B). Successful layers also fit and subtract waveforms. Charge these per fresh frame, including the direct filter in `filter_causal`.

## Package stages

Source anchors use `file::function` relative to `modes/<package>/src`, omitting `.rs`.

| Package | Source | Big O time | Big M storage | Scope |
| --- | --- | --- | --- | --- |
| airband | `airband/receiver::process` `eloran::env_image` | `NC + P` | `CH + P` | Per-sample dispatch over enabled channels and eLoran envelope image on publication. |
| atsc | `demod/acquire_pilot::acquire_pilot` `fec::process` | `WF log F + A L log L` | `F + L` | A pilot neighborhoods of L bins sorted across mirrored and direct spectra. Add trellis decoding. |
| atsc3 | `sync::resample_exact_rot` `ldpc::decode` | `NT + I(E+B)` | `N + U T + E + B` | U filter phases retained. Add OFDM transforms and payload assembly. |
| atv | `atv/rx::process` `fpv/fpv_rx::process` `mac/rx::run` | `NT + WF log F + P` | `N + T + F + P` | Channel filter, carrier FFT and delivered pixels. MAC loop allows 4,000 passes, charge each processed segment. |
| bgan | `rx/publish::publish` `detect::evaluate` | `C + R + Y + F²` | `R + Y + F` | Visit channel and primary records. Conservative detector bound allows repeated valley scans within runs of active FFT bins. |
| cell | `nr/rx::candidates` `lte/rx::merge` `umts/rx::decode` | `G + A R + R log R` | `G + R` | NR raster enumeration over G positions. Linear row matching for A cells and one row sort. Add each physical search and payload decode. |
| chanvoice | `analog/rx/play::chunk` `p25p2/rx::process_burst` | `F log F + NC + B` | `F + N + CH + B` | One spectrum, slot sample visits and one fixed-format burst pass. Charge codec work separately. |
| cishf | `ofdm::analyse` `cis36::analyse` | `NL + F log F` | `N + L + F` | Lag sweep over L delays and a block transform. Add subsequent spacing and phase refinements. |
| cmmb | `ofdm/search_inner::search_inner` `ofdm/search_inner::transform` | `N + A L + WF log F` | `N + F + A` | A direct beacon correlations over coarse and fine frequency and timing trials, length ≤ L. Delay product updated by sliding window. |
| cubesat | `rx/cubesat_receiver::sample` `fec/conv_stream::conv_viterbi` | `NC(1+D) + BS` | `CH + BS` | C demodulation paths with up to D framing hypotheses each. S states per trellis step, plus packet correction. |
| cw | `cw/rx/skimmer::spectrum_frame` `cw/rx/skimmer::process` | `NCT + W(F log F + FC + C²)` | `F + C(H+T)` | CW channel filters, peak-to-channel matching and duplicate removal. Other waveforms have separate detectors. |
| dab | `ofdm/search::window_fft` `ofdm/search::place_window` `ofdm::frame` | `WF log F + A L + WK` | `WF + K` | Timing trial scan across L samples per location plus K carriers per symbol. Allows buffered spectra for a frame. |
| dect | `rx::input` `rx::run_cands` `rx::bases` | `NT + A D + R log R` | `T + H + A + R + M_D` | Input filter and D work per candidate, followed by base station snapshot sort. Include shifted history on compaction. |
| dgps | `dsss/channel::prepare` `dsss/channel::search` `dsss/channel::process` | `(1+SG)WF log F + CN` | `(2W+S+1)F + CH` | SBAS and NavIC code search with S codes, G Doppler bins and W milliseconds. DGPS beacon uses a separate MSK path. |
| dji | `dji/rx/detect::measure` `rid/rx::block` | `(W+1)F log F + B` | `F + B` | At most 48 spectra per measurement and sorted power and cluster lists. B is the Remote ID payload scan after wireless decoding. |
| dmr | `auto/detect/levels::lowpass` `auto/detect/levels::search` | `NT + NL + A²` | `N + T + A` | Auto detector checks two polarities of one L-symbol pattern and tests periodic partners among A matches. |
| drm | `ofdm/tracker::acquire_d` | `W F log F + G K` | `WF + K` | Per candidate mode, transforms and power order statistics plus G offsets against K frequency references. Add channel tracking. |
| dtmb | `sync::correlate` `ldpc::decode` | `WF log F + I(E+B)` | `F + E + B` | Block correlation and iterative parity checks. E counts expanded parity edges. |
| dvbc | `c2/rx/find_k_base::find_k_base` `c2/rx/find_k_base::pilot_phase_ratio` | `G F + F log F` | `F` | DVB-C2 scores G carrier bases over pilot products, then orders phase metrics. Add QAM and frame correction. |
| dvbs | `s2/hunt::fit_header` `s2/ldpc::decode` | `G L + I(E+B)` | `L + E + B` | S2 frequency trials over L header symbols with fixed header alphabet and iterative codeword decoding. S1 uses a trellis. |
| dvbsh | `fec/siso::siso` `fec/siso::decode` | `I B S` | `B S` | Turbo forward and backward passes, S states and bounded transitions per state, including interleaver arrays. |
| dvbt | `dvbt/rx/acquire::acquire` `t2/ldpc::decode` | `G N + I(E+B)` | `N + E + B` | DVB-T prefix scan over mode and guard choices, DVB-T2 parity decoding. Add transform, equalization and transport. |
| fldigi | `kbd/dsp::fht` `kbd/dsp::feed` `kbd/dsp::decode` | `F log F + NK + B(S+L) + A S H` | `F + K + N + SH` | In-place Hadamard transform, K tone updates per sample, S trellis states and L traceback steps per decision, A metric normalizations over H stored steps. |
| fy3 | `hrpt/rx/receiver_impl::process` `hrpt/rx/receiver_impl::tables` | `N + B + R + Y` | `N + R + Y` | Front-end input and demodulated symbol visits and virtual-channel table output. Add demodulator and image assembly. |
| fygeo | `xrit/rx/sync_search::sync_search` `xrit/rx/sync_search::vit_push` | `H + A G L + BS` | `H + SL` | A offset and buffer trials, four rotations and G sync frames at L comparisons each. S = 64 states. Increase L in the memory term if traceback is longer. |
| general | `simplex::process` `simplex::squelch_block` | `N + Y` | `H + Y` | Simplex FM level and gate traversal, excluding channel filters and other digital modes. |
| globalstar | `rx/on_slot::feed` `rx/channels_table::track_image` | `N + WF log F + P + R` | `F + P + R` | Channel spectra accumulated in place. Track raster visits each record and paints a fixed neighborhood. |
| gnss | `acq::prepare` `acq::search` `track::process` `solve::solve_set` | `(1+SG)WF log F + CN + IR` | `(2W+S+1)F + CH + R` | Code search and C tracked signals. Four-parameter position solve with R observations and I total iterations. |
| halow | `lorawan/rx::rebuild` `lorawan/rx::block` | `G log G + CD + A log A` | `G + CDH + A` | Sort G frequencies during rebuild. Visit D polarity and spreading-factor decoders per selected channel and sort frames. Add each demodulator. |
| hamsci | `rx/hamsci_rx_impl::pulsar_outputs` `rx/hamsci_rx_impl::evt_outputs` | `R + Y` | `Y` | Traverse events, peak bins and output text. Add monitor transforms and retained integration arrays. |
| hdr | `hd/phy/fm_rx_sync_process::sync_process` `hd/rx/mod::process` | `WK + N` | `WK + N` | HD FM synchronization over K occupied carriers and W symbols at fixed partition sizes, plus fixed-rate audio buffers. |
| hfbeacon | `shortwave/receiver::sync` `shortwave/receiver::station_outputs` | `C² + C log C + Y` | `CH + Y` | On a revision, membership scans and sorting for C slots. Add decoder startup and station lookup. |
| hfdl | `hfdl/hfdl_rx_receiver::process` | `CD + A log A + Y` | `CH + A + Y + M_D` | C channels calling per-channel processing D with retained state H each, A bursts ordered by start time. |
| hfutil | `pactor_dsp/analyse100::analyse100` `fskmode::process` | `A² + R + Y` | `A + R + Y` | PACTOR peak-pair selection over A refined peaks and a separate FSK event traversal. Add frequency grid searches. |
| ifkp | `rx::process` `rx::close_line` | `N + B + Y` | `N + B + Y` | Fixed-ratio resampling buffers and decoded character traversal, excluding keyboard modem and call extraction. |
| iridium | `aero/search_evaluate::search_feed` `aero/search_evaluate::channels_feed` | `WF log F + CD + Y` | `F + CH + M_D + Y` | Aero search FFT length capped at 131072. Up to three rate paths per channel. |
| isdbt | `isdbt/rx/acquire::hunt` `isdbs/rx/decode_frame::decode_frame` | `G W K + A log A + A L` | `WF + A + L` | Terrestrial hunt over G offset and segment choices, W symbols and K references. Satellite sorts A requests and scans L windows per request. |
| ism | `ism/front::frame` `ism/rx::handle` | `F log F + R + Y` | `F + R + Y` | Per spectrum and traversal of R sensor readings and their fields. Add protocol-specific slicers. |
| kaal | `kaal/live::process` | `N + CD + A log A + Y` | `CH + M_D + A + Y` | Power scan, C slice feeds, then sort A detections by timestamp and emit text. |
| kaws | `kaws/dsp::process` `kapp/burst/search::scan_for_peak` | `NT + A L` | `N + T + H` | Direct filter work and A peak refinements over spans of three samples-per-symbol intervals. Add each correlation. |
| marine | `dsc/tone::push` `dsc/tone::process` | `N` | `H` | Two DSC tone accumulators updated per sample with bounded history. Include weather fax pixels separately. |
| mesh | `phy/demod/search::extract` `phy/demod/search::spectrum` | `W(N + F(T+log F))` | `N + F(H+1) + U T` | W dechirped search windows of N input samples, F chips per window, T filter taps and U interpolation phases, H saved spectra. |
| modebuilder | `rx/engine::process` | `V B + A log A + A D` | `V B + A + M_D + Y` | V rotation, inversion and phase combinations. B chips per variant. Rolling sync word, A hits sorted and up to A frame attempts. |
| mpt1327 | `opensky/rx::analyse` `mpt1327/rx::process` | `N(1+L) + F log F` | `N + F + H` | OpenSky spectrum and lag scans up to 400 lags. Trunking events add per-message decoding. |
| nrf24 | `proto::sniff` `rx::process` | `N + B` | `B + H` | One sniff pass with start offsets through 16 and bounded address and CRC lengths. Add each burst and device update. |
| pactor | `link11/rx::dft` `link11/rx::energies` | `A K L` | `H + 1` | Link-11 direct Fourier sums for K tones at A offsets over L samples before frame selection. |
| pager | `flex/rx::chase_word` | `B log B + 2^U B` | `B` | Order reliabilities then enumerate masks over U = 6 weak bits, 63 nonzero masks per word. |
| plugins | `receiver::process` | `N + R log R + Y` | `H + R + Y` | Pack IQ in H-sized chunks, poll at most MSGS_PER_CALL messages and order changed keys assuming bounded key lengths. Add message handling, table lookup, retained tables and guest costs. |
| sarsat | `argos/rx/data_block::data_block` | `NL` | `N + H` | Conservative Argos bound allows a full block scan for every one of L symbol timing phases. |
| satmisc | `line_tracker::frame` | `F log F + A log A + R log R + R(H+K)` | `F + A + RH` | Sort A peaks before retaining K ≤ 200. Match active tracks using recent points and peaks, plus separate identification. |
| sd3 | `pskd/channeliser::channelise` `pskd/channeliser::psd` | `N + A T + F log F` | `N + A + T + F` | PSK mixer, A filtered output samples and spectrum. Include other satellite deframers separately. |
| sferics | `ltpos/solve/matcher::process` `ltpos/solve/tdoa::solve_tdoa` | `Q log Q + RQ + R³ + D` | `Q + R + M_D` | One seed among Q pending detections, R stations. Up to eight attempts including pairwise pruning and solver D detailed below. Removing up to R matches can move Q pending items each. |
| sonde | `horus/modem/tone_estimator::push` `horus/modem/tone_estimator::peaks` | `WF log F + F log F` | `N + F` | Horus averaged spectra and sorted bin levels and candidates, with a fixed tone count. |
| ssdv | `ssdv/codec/ssdv::dht_lookup` `ssdv/codec/ssdv::outbits` | `B L + Y` | `L + Y` | Up to B symbol lookups in an L-entry Huffman table across 16 code lengths, plus bit output and stuffing. |
| tdscdma | `tdscdma/phy::search` | `C F log F + C N + A log A` | `F + CH + A` | C sync codes, padded FFT and fold of N samples into H positions per code, followed by candidate ordering. Add each candidate validation. |
| tvcore | `ts::feed` `ts::section_packets` | `B + Y` | `B + Y` | MPEG-TS alignment and section packing, B bytes plus 188-byte packets. At most two packets left logically after feed. |
| uplink | `uplink/rx/pulses::pulses` `codar/rx/tracks::frame` | `N + F log F + A log A` | `N + F + A` | Pulse threshold scan, CODAR spectrum and sorted peaks. Add track association. |
| vdl2 | `vdl2/rx/finish::process` `vdl2/rx/demod::demod` | `CD + A log A + Y` | `CH + M_D + A + Y` | Per-channel processing D includes up to 10,000 loop iterations per 32768-sample part. Order bursts by time. |
| wb | `common::welch` `specan/receiver::process` | `WF log F + Y` | `F + Y` | Welch window FFT and power accumulation, plus emitted spectra. Add retained traces. |
| wifi | `wifi/dsss::feed` `wifi/dsss::demod` | `N + A(B+L)` | `H + B + A` | 20-tap input path and A DSSS trials over B payload and L training symbols with fixed spreading parameters. |
| wsjt | `ftx/dec::tone_sums` `ftx/dec::candidates` `ldpc/tab::osd` | `W K(U+L) + K log K + K A` | `W K + K + A` | Tone bank with W spectrogram frames, K bins, U tones and L sync locations. A retained candidates. More decoding costs below. |
| wxsat | `apt/apt_decoder::corr` `apt/apt_decoder::emit` | `A L + P` | `H + P` | APT synchronization at A offsets with L pattern samples, plus rendered pixels. Add percentile and image processing. |
| x40a | `radar/report::scan_period` `common/rx::publish` | `L N + Y` | `N + L + Y` | Radar lag scan over N bins at L shifts and shared plot publication. |
| x40b | `fskmodem/analyse::trial` `fskmodem/analyse::analyse` | `WF log F + AN` | `F + N` | Windowed spectral pass and A trial evaluations each walking up to N samples. |
| x40c | `intermod::evaluate` `common/rx::publish` | `R H log R + K² R(H+A) + A log A + Y` | `RH + A + Y` | R tracks with history H, K ≤ 8 strongest inputs. A includes both previous and new products for linear duplicate scans and matching. |
| xband | `rx/publish::pair_at` `rx/publish::constellation` | `A² + P + R` | `A + P + R` | Hit-pair search and constellation drawing over R points. Add high-rate channel decoding and product reconstruction. |
| zigbee | `ieee154/oqpsk::symbol` `ieee154/oqpsk::decode` | `A B K L` | `H + B + A` | A candidate frames of B symbols each, K = 16 chip patterns and L = 32 chips. |

## Expensive cases and limits

* **GNSS.** `gnss/src/acq.rs::new` builds 32 code spectra, each 2048 complex values. Four milliseconds of input times two half-bin shifts add eight spectra. Those arrays alone cost 655,360 bytes. Add the half-turn and work vectors, power, FFT plans and scratch. Code setup costs O(S F log F) once. A single search uses one code, so substitute the actual number of codes tried for S in the search time. `solve.rs` has four unknowns, up to 20 iterations per `solve_set` and bounded retries.
* **WSJT.** `wsjt/src/ftx/dec.rs::run` repeats work across stages, passes, mirror choices, candidates and retries. Add O(F log F) for the large FFT and O(W F′ log F′) for a spectrogram with window length F′, retaining M(F + W K + F′). `tone_sums` accumulates U terms into two W by K arrays. Suppression scans at most `max_cand` retained records per qualifying bin. In `coherent_llr` a group of g symbols carrying b bits costs O(2^b (g+b)) and M(b) scratch beyond the input and result. Combinations are streamed.
* **WSJT ordered statistics decoding.** In `wsjt/src/ldpc/tab.rs` let n be word bits, k the information dimension and w the number of 64-bit words per row. Sorting and pivoting cost O(n log n + n k w), with M(k w + n) packed rows and indexing. `osd` can score O(k²) flip pairs, O(n) per distance in the worst case, retaining up to 24 best. `osd_crc` constructs k rows with encoder calls (here k excludes the 24 CRC bits), then tests singles, pairs over at most 60 positions and triples over at most 24. Add O(n(k + min(k,60)² + min(k,24)³)) for these tests. Include the encoder cost separately.
* **Lightning location.** `sferics/src/ltpos/solve/{mod,tdoa}.rs` handles n ≤ 256 stations and p = 2 + clock groups. It evaluates up to 361 seeds and chooses at most five initial starts. Dropping d outliers can add d starts and repeat the descent d times. With up to i = 200 iterations per descent, allow O(361 n p + (d+1)(5+d)i(n p²+p³) + p⁴) work and M(361 + (5+d)(n+p²)) live storage. The p⁴ term comes from inverting by solving p separate systems. The matcher’s eight-attempt limit applies per seed.
* **Parallel FEC.** Inspect `cmmb/src/chain.rs`, `dtmb/src/chain.rs`, `dvbs/src/s2/rx.rs`, `dvbt/src/{dvbt/core/tps_decode,t2/rx/data_symbols}.rs` and `isdbt/src/{isdbt/fec,isdbs/rx/decode_frame}.rs`. Sum work over all jobs, including overlap. For example the DVB-T Viterbi path chunks 16384 steps with up to 192 extra steps per side. Allow M(jobs’ input + live decoder states + concurrent scratch + collected output + queued output). Count preallocated decoder arrays even when a worker is idle. Worker count alone gives no wall-time guarantee.

## Priorities for measurement

These are proposed experiments. Scores use 1–5 per criterion and weight likely latency or memory impact 40%, breadth 30%, low regression risk 20% and ease of verification 10%. They are judgments, without hardware timing data. Prefer replaying identical IQ blocks and comparing decoded frames, timestamps, audio continuity, peak allocations and p95 processing time.

| Proposal | Impact / breadth / low risk / verification | Weighted score | Trade-off and check |
| --- | --- | --- | --- |
| Record block time, queue occupancy and allocation high-water marks by mode outside the UI | 4 / 5 / 5 / 5 | 4.6 | Sample counters to bound overhead. Check idle and active bandwidth dragging with the same capture. |
| Reuse per-worker buffers and bound completed FEC batches | 5 / 3 / 3 / 4 | 3.9 | Lower allocation pressure can increase idle memory. Preserve packet order and measure backlog under load. |
| Replace AIS full pair sort with stable top-six selection | 4 / 1 / 4 / 5 | 3.2 | O(N + A²) work and M(N + A) storage. Preserve equal-length ordering and compare collision decodes. |
| Cache resolved drag metadata until relevant settings change | 2 / 4 / 3 / 5 | 3.1 | Invalidate on mode and parameter changes. Check sidebands, automatic width and label ties. |
| Move raw IQ across a separate process per mode | 2 / 5 / 1 / 2 | 2.7 | At r samples/s each uncompressed complex f32 stream moves 8r bytes/s before copies. Benchmark isolation against queue delay before adopting it. |
