# TETRA receiver and generator costs

The [register](../../tools/tetra_bounds.py) gives Big O work and Big M peak memory for each production body in [tetra](../../modes/dmr/src/tetra). A pair of expressions gives time first and memory second. Bounds include nested work, scratch, output and touched storage that can grow. Caller slices and unrelated resident state are excluded. Use positive upper bounds, counting an empty dimension as one. Vector growth includes copying previous contents. Hash operations assume expected lookup cost. These are source estimates, not measurements of latency.

## Block timing

The receiver consumes N IQ samples at 72 kHz. J counts full windows reached in this call, including a partial window carried in. Each window B spans 51 slots of P = 1,020 samples. The receiver advances 48 slots (680 ms) and shifts the three-slot tail. Even a short input can trigger an entire block synchronously.

| Symbol | Work | Peak memory |
| --- | --- | --- |
| ProcessT, ProcessM | N + J × BlockT + FlushT + V | B + BlockM + FlushM + V |
| BlockT, BlockM | B + DemodT + SlotsT | B + DemodM + SlotsM |
| DemodT, DemodM | B × H + A × P × T + M × T + S × (U + K) | B + H + P + T + M + S × (U + K) |
| SlotsT, SlotsM | S × (ChannelT + C + 1024 × 10 + MacT + FrameT) + FlushT | S × (K + U) + ChannelM + C + 1024 + MacM + FrameM + FlushM + V |
| ChannelT, ChannelM | (1 + R) × (K + U) | K + U |
| MacT, MacM | EventT + I | EventM + Y |
| EventT, EventM | D + L + F | D + L + F |
| FrameT, FrameM | (1 + W) × (K + Q + I) + L + F | (1 + W) × K + Q + Y + L + F |
| FlushT, FlushM | Q + I + L + F + V | Q + Y + L + F + V |

Flush bounds include ordinary queue drains and output handoff. Process does not close calls on each chunk. V covers accumulated output including raw packets, events, tables and PCM across the invocation. F bounds vector capacity moved on growth, including output headers. A block retains all S accepted slot vectors while decoding. Successive attempts reuse temporary storage. The sums allow buffers and outputs to coexist without multiplying scratch by J or the retry count.

## DSP and framing

- H counts filter taps. The demodulator makes three FIR passes and two frequency estimates. Both polarities can require folding up to A = 24 slots over all P phases. T counts training template elements scored per phase. M counts candidate slots. Fine timing checks 11 offsets and pools up to 13 neighbouring rows. Template and known-step bounds include one-time cache construction. A warm slot fit needs constant extra memory.
- U counts symbol positions including guards. K bounds the longest bit or soft metric sequence per operation. The coherent pass uses prefix sums, eight phase states and four transitions. Evidence evaluates three burst types. Channel decoding can try both metrics before up to R = 8 iterative rounds. Forward and backward arrays span the trellis, with fixed state counts, including 16 for the control channel. Traffic decoding handles one or two speech frames at a time.
- Soft AACH builds three sets of 1,024 ten-bit scores and scans C = 16,384 codewords twice per attempt. The shared word table costs C on first use and stays resident. Hard decoding uses a separate lazy table of E = 1 + 30 + 435 + 4,060 error patterns, with expected constant lookup after construction. These fixed costs can dominate short blocks. Profile filtering, acquisition, soft AACH and retries separately before changing thresholds.
- The generator produces N samples from G newly synthesized slots in batches of eight. Each slot has 510 bits and four samples per symbol. Buffer drains shift only the interpolation tail. Caller-provided output space is excluded.

## Calls, signalling and speech

L bounds one message including any reassembly, formatted text, fields and raw data. Continuations check 40 fragments and 8,192 bits. The first fragment is copied directly. Location extensions consume bits on each iteration. Fixed-width field reads, four timeslots and at most 16 displayed neighbours are constants. I and Y bound additional time and peak workspace of external callees per operation, including [signalling parsers](voice-bounds.md), speech codec, concealment and teardown. X bounds old receiver state released at reset.

D sums touched hash table capacities. Call expiry scans capacity on each call message despite the 60-second time window. SDS expiry above 512 entries is a cleanup trigger and allows more live entries. General event deduplication clears above 4,096. Count the capacity scan and possible growth, even when very few records survive.

W bounds held bursts per stream over the two-second waiting interval. One frame can release that backlog. The main player and four slot players can have simultaneous queues. Q counts peak samples per stream including startup padding, missing-frame concealment and requested output. Several blocks can append before draining, so the four-second trim does not bound transient memory. Stopping may walk the entire silent suffix. Profile delayed bursts, queue growth and expiry scans alongside DSP when investigating playback stalls.
