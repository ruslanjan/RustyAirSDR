# TETRA signalling and forward error correction

[Function bounds](../../tools/voice_bounds.py) cover the 24 production bodies in the sibling TETRA signalling package and 33 in the local FEC crate. The counts exclude tests, external re-exports and the separate receiver and speech codec. See [call processing](tetra.md) for the path from a voice grant to replay.

The tables omit the enclosing O. Time is work per invocation. Peak M counts extra live space, including newly allocated results and work buffers. Existing input, preallocated destination slices and previously built tables are excluded. Assume valid widths, fixed-size machine arithmetic and successful allocation with geometric vector growth. A constant bound can still represent a large table.

## TETRA signalling

The input contains one bit per byte. B is the length of a signalling block in bits, W is the requested read width and S is the byte length of a string supplied to the sink. Protocol field widths and message types are fixed.

| Operation | Time | Peak M | Reason |
|---|---:|---:|---|
| [Reader](../../../rust/rusty_air_sdr_tetra/src/bits.rs) get | 1 + W | 1 | One shift per requested bit on success. The documented limit is 64. Out-of-range reads stop at the length check. Construction, remaining length and one-bit reads are constant. |
| [MAC](../../../rust/rusty_air_sdr_tetra/src/mac/mod.rs) parse_block | 1 + B | 1 | Each continuing iteration consumes a positive byte count. Backward fill scans operate on disjoint payloads. A terminal fragment may scan the remaining block once. The parser writes into caller storage. |
| parse_neighbour, parse_nwrk, parse_tl_sdu, chan_alloc_len | 1 | 1 | Fixed fields and optional branches. A three-bit count allows up to seven neighbours per network element for binary input. [Neighbour defaults](../../../rust/rusty_air_sdr_tetra/src/abi.rs) initialise a fixed record. |
| [Call control](../../../rust/rusty_air_sdr_tetra/src/mac/cmce.rs) | 1 | 1 | One message type per dispatch, with four call slots and two short-data or status ranges per block. Storing offsets passes payload work to the consumer. Disconnect cause lookup uses static labels. |
| [System information](../../../rust/rusty_air_sdr_tetra/src/sysinfo.rs) put | 1 + S | 1 | The sink still examines all input bytes when the destination is full. |
| Remaining system information functions | 1 | 1 | SYNC and SYSINFO read at most 60 and 124 bits. Service text visits eleven static labels. The date conversion checks at most twelve months and decimal formatting uses 20 bytes with requested width at most 20. Carrier, service flags and slot usage use fixed arithmetic and tables. |

## Forward error correction

N counts elements of the supplied slice, bytes for byte APIs and one bit per element for bit APIs. For [BCH](../../crates/rusty-air-sdr-fec/src/bch.rs), m is 14 or 16, Q = 2^m, T is the requested correction capability from 1 through 12, D is the generator degree up to 192 and K counts message bits. The expressions show how costs vary within these supported configurations. All register operations use three fixed 64-bit words.

| Operation | Time | Peak M | Reason |
|---|---:|---:|---|
| BCH new | 1 + Q + (T m)² | 1 + Q + T m | Field setup and a visited array use linear field storage. Each of at most T groups has at most m conjugates. Building a group takes up to O(m²) work and multiplying into the growing generator takes up to O(T m²) per group. Successive products replace earlier ones. The byte table has 256 entries. |
| BCH remainder | 1 + N | 1 | Scan chunks of eight bits and a tail. Shifts, register access, multiplication, inverse and size queries have constant cost. |
| BCH encode | 1 + K + D | 1 + D | Compute the remainder, gather D parity bits into a vector and copy into the caller's buffer. |
| BCH decode | 1 + N + T(D + T + N) | 1 + D + T | Clean words take a linear remainder scan and constant scratch. Otherwise the decoder gathers up to D nonzero positions, computes 2T syndromes, updates and copies O(T)-length vectors over 2T rounds, then checks up to T terms at each codeword position. |
| [CRC](../../crates/rusty-air-sdr-fec/src/crc.rs) update, update_bits, bytes, bits for both types | 1 + N | 1 | Each element requires one bit step, eight bit steps or a byte lookup. All other functions have constant time and space. Building a byte table takes 256 groups of eight steps and stores 256 four-byte entries. Static models build these at compile time. |
| [K=7 Viterbi](../../crates/rusty-air-sdr-fec/src/viterbi_k7.rs) decode | 1 + 64 L | 1 + 64 L | L is the lesser of the output bit count and half the soft input length rounded down. The decoder computes 32 butterflies and normalises 64 states per step, selects the final state and traces back L steps. The sign helper and individual step have fixed costs. |

The Viterbi decision vector needs 64 L active bytes. Clearing it only resets its length because each row is a fixed byte array with no destructor. Its old capacity C in rows survives shorter runs. Count O(1 + 64 max(C, L)) live bytes for the vector including reuse and transient growth, in addition to caller input and output. The BCH constructor retains 3Q 16-bit entries and 256 three-word rows, about 390 KiB of table payload for m = 16. A decoder that already owns those tables avoids that setup cost on each block.
