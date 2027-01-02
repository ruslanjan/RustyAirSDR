# Protocol, coding and transport algorithms

The [Rust helper workspace](../../../rust/Cargo.toml) has 29 packages.
The [application lockfile](../../Cargo.lock) lists 25. The four marked †
are outside that dependency graph. A lockfile entry alone says nothing
about whether a particular binary enables the code. Paths below abbreviate
`rust/rusty_air_sdr_<package>/src/<module>.rs` or `<module>/mod.rs`.
These are source-derived bounds for the named algorithms grouped by family.
They are neither full receiver costs nor a proof for every entry point.

Each expression in a time or M column is inside O( ). M counts peak live
working storage including required output space and caller-provided
scratch. Borrowed input, persistent caches and static tables are separate.
Treat machine arithmetic, fixed-width field operations and a bounded
protocol codeword as constant. N is the input length in bits, bytes or
samples as appropriate, Y the output size and L the largest record.
Add time across calls. Sum memory across simultaneous calls and live
results, taking the maximum over sequential scratch. No estimates include
device wait, scheduling, network delays, cryptographic internals or downstream
callbacks. Parameters in a section are local to that section.

## Error correction and synchronization

B counts coded symbols or trellis steps, S states, A predecessor choices,
R parity symbols, t correctable errors. E counts expanded parity edges.
Small protocol limits are shown because constants can dominate the running time.

| Package and kernel | Time | Peak M | Reason |
|---|---|---|---|
| `acars/repair::repair_block` | N + P·8^P | 1 | P accepted parity errors, capped at eight. `with_parity` tries eight bit positions for each error and recomputes the syndrome over P bytes. Zero parity errors use at most 28 pairs per byte. Both search arrays have eight slots. |
| `adsb/crc::single_bit_position`, `msg::decode`, `commb::infer`, `cpr::global_airborne` | B | 1 | Linear search of a static 56 or 112 entry syndrome array. Fixed fields, BDS hypotheses and coordinate calculations. |
| `fec/rs::decode`, `p25/rs::decode`, `vdl2/rs::decode` | BR + R² | B + R | Syndrome or remainder, locator updates, root scan, correction and verification. The shared GF(256) encoder holds an additional 256·R row table. P25 supports at most 63 symbols. |
| `fec/bch::decode` | B·W + t·D + t² + Bt | W + D + t | D generator degree, W packed words for D bits. Remainder, syndromes from the remainder, locator updates and root scan. Prebuilt field tables retained separately. |
| `fec/ldpc::build` | 360·G + E + H | E + H | G groups including empty ones, H parity checks, E = 360 times address count. Prefix counts, stable fills and check rows. The output holds the tables. |
| `fec/viterbi::range` and `traceback`, `hfdl/phy::viterbi`, `dstar/fec::viterbi`, `nxdn/chan::decode`, `kris/conv::decode_into` † | BSA | BS + S | ACS per state and predecessor followed by a B-step traceback. Binary predecessor choices can be packed, e.g. HFDL uses one u64 per step for 64 states. Convolutional encoding, scrambling and interleaving cost B with bounded generators. |
| `dmr/product/trellis::trellis34_decode`, `p25/trellis::decode` | BS² | BS | Full transition scan, 49 steps with eight and four states respectively. |
| `dmr/codes::likeliest`, `product::bptc196_decode` | CW or I·196 | W or 196 | C candidate words of W bits with soft costs. BPTC instead visits fixed-size row and column codes up to I passes. Candidate tables are static. |
| `p25/nid::decode`, `golay::golay24_decode` | C | 1 | Up to 65,536 NID candidates combining two static 256-entry tables or 4,096 Golay candidates. Exact NID matches stop early. |
| `pager/bch::correct_word`, `flex::decode_phase`, `text::alpha_from_bits` | 1 per word, N + Y per stream | 1 per word, Y + 1 per stream | Fixed BCH word and syndrome lookup with precomputed corrections. Phase size is fixed. |
| `vdl2/burst::burst_data`, `hdlc_frames` | N + J·(BR + R²) | 70·255 + Y | J ≤ 70 RS rows of B = 255 symbols, R ≤ 6. Stack row storage alone is 17,850 bytes. HDLC makes a bit pass. |
| `kris/erasure::encode`, `recover` † | GPV, then G³ + G²V + P | PV for encoding, G² + GV + P for recovery | G data and P parity cells, V bytes each. Dense elimination operates on G coefficient columns and V data columns. Input cells are updated in place. |

## KAWS and related coding

F is a transform length, U the number of unit offsets, X the number of
trial starts, T the length of the timing array including the last offset.
S counts symbols, R repetitions, B codeword bits, E expanded parity edges
and I LDPC iterations. Bounds apply to
valid profiles and ordered offsets. One block can incur several decoding
passes.

| Kernel in `kaws` unless specified | Time | Peak M | Reason |
|---|---|---|---|
| `fft::correlate`, `fft::Fft::run` | F log F | F | Radix-2 butterflies, padded inputs and twiddle and reversal tables. |
| `kaws/lattice::detect` | F log F + 321T + XU | F + T + U | Eight reference correlations retained, receive power sort, 321 shifts per timing position. Probe U offsets per start. F covers the receive slice, T can exceed it. |
| `lattice::closing_estimate` | F log F + XJ | F | Four correlations and X timing trials over J frequency offsets, both fixed windows here. |
| `chirp::symbol`, `dechirp`, `bin_llrs` | F + guard, F log F, F·sf | F + guard | F = 2^sf. Synthesize the symbol, dechirp and transform, then accumulate both bit hypotheses per bin. |
| `link/multipath::chirp_energies`, `combine_ll`, `em_taps` | SRF log F to prepare, S·F·(R·(1+A) + sf) per combining and estimation pass | SRF + A + B | A tap positions examined including inactive positions in estimation. Includes likelihood matrices. Add the LDPC pass below per outer round in `decode_chirp_em`. |
| `ofdm::dft`, `idft`, `ofdm::Eq::refine` | S·C² + C log C | SC | C = 48. Direct transforms with nested carrier and time loops and fixed temporal smoothing. Refinement also sorts the power profile. Multiply repeated refinement by the actual round count. |
| `audio::to_audio`, `from_audio`, `watterson::apply` | N + Y·(K + D) | N + Y + K + D | K FIR taps, D oscillators per fading path. Bounded paths, explicit vectors for mixing, delays and gains. |
| `link/burst::build_burst`, `rx_burst`, `derotate` | N + Y + U plus acquisition and sum of block costs | N + Y + U plus the larger of F + T + U and peak block scratch | Piecewise interpolation advances the reference pointer monotonically. Account for all retained section buffers and decoded blocks in Y. |
| `ldpc::Code::build` and `kris/ldpc::Code::build` † | m²z + mn + A·(m log m + zw²) | m²z + mn | First use. m × n base matrix, lifting z, maximum column weight w, A total placement attempts across all columns and weight reductions. Each attempt sorts m rows and tries z shifts against earlier picks. Conflict table has m²z entries. |
| `ldpc::Code::decode_post` and `kris/ldpc::Code::decode` † | (I + 1)·(E + B) | E + B | Layered check updates, hard decisions and parity tests for B bits. Add retained profile matrix and sparse metadata across distinct cached codes. Encode and check each cost E + B. |

## Framing, metadata, USB and queues

| Package and operation | Time | Peak M | Reason |
|---|---|---|---|
| `common/crc::crc`, `bits::get_bits_msb`, `manchester::decode`, `nrzi::decode_hdlc`, `hex::encode` | N + Y | 1 + Y | Single passes, fixed-width CRC register. A single bounded bit field is constant. |
| `proto/frame::hdlc_frames`, `msg::decode_message`, `nmea::parse` | N + Y | 1,100 + Y | Flag search with bounded retries and a 1,100-bit stretch buffer. AIS field conversion and NMEA text scans. |
| `ax25/hdlc::bit`, `frame::parse_frame`, `aprs::parse` | N + Y | L + Y | Streaming bit assembly, FCS and address walk, then APRS variant parsing on the retained frame. |
| `same/county::read_csv`, `locate::region`, `parse::parse` | N + Y + Q·D | L + Y | CSV scratch per line, header fields, Q linear lookups over D region or code entries. |
| `hfdl/parse::parse_pdu`, `uat/downlink::decode_adsb`, `uplink::decode_uplink`, `tetra/mac::parse_block` | N + Y | 1 + Y | Bounded field reads, sub-PDUs, information frames and neighbour records. Include HFDL Viterbi separately. |
| `mesh/pb::next`, `meshtastic::parse_data`, `meshcore::decode`, `lorawan::decode`, `wisun/mac::parse` | N + Y | 1 + Y | Varints, length-delimited fields, fixed nesting, header and information element walks. Excludes payload protection operations. |
| `dab/fig::fib_walk`, `mot::parse_directory`, `pad::pad_split`, `drm/sdc::sdc_parse`, `aac::super_frame_parse` | N + Y | 1 + Y | Framing and length-indexed groups or slices, excluding downstream audio decoding and object reassembly. |
| `ts/packet::packet_header`, `si::parse_sdt`, `eit::parse_eit` | 1 per header, N + Y per section | 1 + Y | Nested descriptor loops cover disjoint spans, plus CRC traversal. |
| `dvbsi/subpix::decode_field`, `blend_region`, `ttxrender::render` | N + P | 1 + Y | P pixel visits including repeated runs and overdraw. Y includes the rendered planes. |
| `net/http::parse`, `ws::parse_client`, `spy::header`, `rtltcp::command` | N + Y | 1 + Y | Header scans and frame unmasking. A single fixed radio header or command is constant. |
| `net/sdrpp::id_flags`, `label_from_id` | (W + 1)·N + Y | 1 + Y | W hidden words. `nth_word` restarts the scan, permitting quadratic work on many short words. |
| `usb/rtl::read_sync`, `write_eeprom`, `r82xx/pll::range_of`, `e4k::closest_arr_idx` | 1 dispatch + N transferred, N EEPROM steps, D for D table entries | 1 + Y | Bulk endpoint transfer delegated to the host. Frequency tuning also has fixed divider bounds and device-specific waits. |
| `files/csv::parse`, `json::get`, `json::elem`, `sqlite::record`, `tle::scan_text` † | N + Y for a walk, QN for Q independent JSON lookups | 1 + Y + depth | JSON reader caps nesting at 64. Repeated indexed access can rescan prefixes. Use `each_elem` for a full array. |
| `ring/ring::write`, `read`, `last_write` † | 1 + N copied bytes, retries for metadata | 1 scratch + Y destination | Backing store holds capacity × element size. At most two copies per transfer. The sequence reader can retry indefinitely under contention. |
| `engine/lib` † | — | — | Empty crate beyond attributes and comments. Active processing lives in the separate application engine. |

## Optimization priorities

1. **Low migration risk, applied.** `lattice::detect` previously copied every
   third timing score into `srt` and sorted it without reading the result.
   Removing the sort eliminates an O(T log T) source term, a temporary
   vector of 4·ceil(T/3) payload bytes and any sorting scratch. The detector
   already uses fixed normalization constants. Peak M remains O(F + T + U).
   Runtime savings depend on compiler optimization and the search width.
2. **Moderate migration risk.** Measure ACARS parity counts and the number
   of P25 candidate evaluations. Their worst cases are costly even with
   protocol limits. Any faster implementation must preserve tie order,
   the acceptance test and error counts. Lowering the repair cap can lose frames.
3. **Higher migration risk.** Benchmark per-worker LDPC scratch reuse and
   bounded profile prewarming. Reuse saves allocation churn at the cost of
   keeping peak buffers resident. Measure memory with multiple receivers.
   Avoid a per-symbol service boundary because it adds copying and scheduling
   without reducing the decoding work.
