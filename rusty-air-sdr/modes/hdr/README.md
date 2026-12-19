# rusty-air-sdr-mode-hdr

Port of `core/src/hdr`, `core/src/cdr` and `core/src/cquam`: HD Radio, CDR and AM stereo. GPL-3.0-or-later. The HD Radio files
adapt code from [nrsc5](https://github.com/theori-io/nrsc5) (GPL-3.0, Theori, Clayton Smith and contributors); their headers say so
(see `THIRD_PARTY.md` and `REUSE.toml` at the top of the repository).

| C++ row | id | input rate |
|---|---|---|
| HD Radio | `hd_radio` | 744187.5 Hz |
| CDR | `cdr` | 816 kHz |
| AM stereo (C-QUAM) | `cquam` | see `src/cquam.rs` |

## HD Radio (`src/hd`)

NRSC-5 receiver for hybrid and all-digital FM (MP1, MP3: primary and extended partitions) and AM (MA1 hybrid, MA3 all-digital).

* **Layer 1** (`phy.rs`, `fec.rs`): band search (FM or AM, decided by itself), cyclic prefix acquisition, reference sub-carrier
  sync, integer offset, block sync, channel estimate, mirrored (conjugated) spectrum detection, AM sample clock tracking
  (Catmull-Rom interpolator); deinterleavers, Viterbi of the punctured codes, PIDS CRC-12.
* **Layer 2** (`l2.rs`): transfer frames found by the PCI code words, audio PDU headers (RS), audio packets counted per programme and
  put back in order (nrsc5's elastic buffer: sequence numbers, latency, packets cut by a PDU boundary joined; `l2/audio.rs`),
  HDLC / AAS packets, PSD (ID3: title, artist, album), SIG (services and components), LOT files (station logos, album art; PNG and
  JPEG are decoded to images), CCC / BBM fixed data, SIS (call sign, short and long name, slogan, message, location, facility id,
  emergency alerts).
* **Receiver** (`rx.rs`): fixed 7442-sample pieces, so the caller's block size does not matter. Decodes: the station (call sign,
  names, position through `Decode::at`), slogan, message, `HDn: title / artist`, received files (with an image keyed
  `hdr_lot_<port>_<lot>`), emergency alerts. Tables of statistics, programmes, data services and files; a constellation image; a log
  on the `log` text channel. The sound, at 48 kHz stereo: the **digital audio** of the chosen program (settings `program` HD1 to HD8
  and `digital`) while its packets come, otherwise the **analog** host (setting `analog`, mono).
* **HDC** (`hdc/`, `sound.rs`): the HD Radio audio codec, an AAC variant (22.05 kHz core of 1024 lines, SBR to 44.1 kHz, its own frame
  header, TNS before the side information, SBR in a fill element without an extension type). Each packet is re-ordered bit for bit
  into an AAC-LC `raw_data_block` with an MPEG SBR fill element and decoded by `rusty_aac`. Reference: FAAD2 2.11.2 with nrsc5's HDC
  patch (`support/faad2-hdc-support.patch`), which the C++ OnAir loaded as `libfaad_hdc`. Checks (PR notes have the numbers): stock
  FAAD2 decodes the AAC-LC stream written here to exactly the samples FAAD2-HDC gives for the packets; the core is within 0.012 LSB of
  FAAD2 (16-bit scale), and with SBR within 1 LSB of FFmpeg on the same stream (FAAD2's SBR differs from FFmpeg's on some frames;
  ours follows FFmpeg's); layer 2 gives nrsc5's packets byte for byte on nrsc5's sample recording. HDC's parametric stereo (FAAD2's
  DRM parametric stereo with 32 slots) is not reconstructed: such a programme plays in mono, and the status says so (the SBR data of mono packets are walked with `modes/drm`'s SBR reader). A packet that decodes over 2x full scale (damaged, but through the 8-bit CRC) is refused. A missing or bad packet is a faded copy of
  the last one, then silence; the decoder restarts as nrsc5 restarts FAAD2. Tools: `examples/hdc_pcm.rs` (packets to PCM, and the
  AAC-LC stream as ADTS), `examples/hdc_pack.rs` (AAC-LC/HE-AAC to HDC packets, to make mono test packets) and `examples/hdr_file.rs`
  (an rtl-sdr recording through the receiver, with nrsc5's `--dump-hdc` file layout).
* **Generator** (`txgen.rs`): MP1, MP3, MA1, MA3 with a test station (SIS, PSD, SIG, a PNG logo by LOT), noise, a carrier
  offset, the analog host level, an optional emergency alert.

## CDR (`src/cdr`)

China Digital Radio, GY/T 268.1-2013 (physical layer) and GY/T 268.2-2013 (multiplex).

* **Physical layer** (`phy.rs`, `ldpc.rs`): transmission modes 1, 2 and 3; spectrum modes 1, 2 (all-digital) and 9, 10, 22, 23
  (beside an analog FM programme); beacon, scattered pilots, system information (CRC-6, 1/4 convolutional code), sub-frame
  allocations 1 to 3, QPSK / 16-QAM / 64-QAM, the service description channel (convolutional code, PRBS), the service data (LDPC
  rates 1/4, 1/3, 1/2, 3/4, layered min-sum decoder; the encoder inverts the parity part in the circulant ring).
* **Multiplex** (`mux.rs`): control frames with the SMCT and NIT tables, service multiplex frames and sub-frames (audio units,
  stream descriptions, data units), CRC-8 and CRC-32.
* **Receiver** (`rx.rs`): beacon search by autocorrelation in the inner and outer bands, spectrum mode and whole carrier offset
  from the sync sequence, timing from its phase slope; beacon tracking of timing (with step following) and carrier; the mirrored
  spectrum is tried when nothing fits. Decodes: the network (name, country, frequencies), one per service (audio streams with
  sample rate, channels, bit rate, language; data types) and the text of data units of type 160. Tables `cdr_services` and
  `cdr_signal`. Fixed 8160-sample pieces.
* **Sound** (`dra/`, `sound.rs`, `rx/cdr_receiver_sound.rs`): the DRA core of the chosen audio service (setting `service`, 1 to 8
  in the order of the multiplex) is decoded by a Rust port of `dradec.c` (maliwen2015, MIT; FFT and IMDCT from FAAD2,
  GPL-2.0-or-later) and played at 48 kHz stereo; lost or damaged frames repeat with a fade, then silence. Units have no CRC, so a
  unit with a byte in a failed LDPC code word is concealed, never decoded; frames that would be over twice full scale are refused.
  The DRA+ band extension (aux data) is not decoded. Setting `digital` off, or no digital
  sound for 30 frames, plays the analog FM programme of the hybrid modes (setting `analog`). `tools/dra/README.md` describes the
  check against the C (0 LSB) and the deliberate differences.
* **Generator** (`txgen.rs`): any transmission mode, spectrum mode, constellation, LDPC rate and allocation; two audio services
  (filler units, or real DRA frames given in `dra_units`), a text service, the analog FM host in the hybrid modes, noise and a carrier offset.

## AM stereo, C-QUAM (`src/cquam.rs`)

C-QUAM receiver: carrier recovery, the 25 Hz pilot detected, L and R from the envelope and the phase, stereo / mono indicator and
decode, stereo audio at 48 kHz; plain AM plays as mono. Generator with stereo or mono programme, noise, offset and fading.

## Tests

`cargo test --release -p rusty-air-sdr-mode-hdr`: 46 tests, about 55 s wall time (most of it HD Radio AM, which needs 15 s of signal).
SNR is in the bandwidth of the digital carriers.

| Test | Signal | Result |
|---|---|---|
| HD `fm_mp1_decodes_everything` | MP1, 10 dB, +1234 Hz | station, position, PSD, logo, slogan, message |
| HD `fm_mp3_extended_partitions` | MP3, 10 dB, -3 kHz | as above, P3 packets |
| HD `am_ma1_decodes_everything` | MA1, 15 dB, +40 Hz | all decodes in 15 s |
| HD `am_ma3_all_digital` | MA3, 16 dB, -25 Hz | all decodes |
| HD `fm_low_snr_threshold` / `am_low_snr_threshold` | FM 3 dB / AM 11 dB | station decoded (thresholds about 2 to 3 dB FM, 11 dB AM) |
| HD `clock_offset_fm` / `clock_offset_am` | +40 ppm 12 dB / -30 ppm 20 dB | all decodes; AM clock tracked |
| HD `mirrored_am_spectrum`, `emergency_alert` | | decoded |
| HDC `kut_stereo_sbr_matches_faad_hdc` | real KUT packets (nrsc5 sample), stereo + SBR | within 1 LSB of FAAD2-HDC, RMS <= 0.29 |
| HDC `mono_core_matches_faad_hdc`, `mono_sbr_matches_faad_hdc` | mono packets made by `hdc_pack`, block types 0, 1, 5, 6 | within 1 LSB of FAAD2-HDC |
| HDC `damaged_packets`, `refused_headers`, `transcode_and_repack_round_trip` | flips, cuts, random, empty | no panic, finite, nothing over 2x full scale (refused), sound again after |
| HDC `parametric_stereo_is_noticed`, `long_sbr_data_play_the_core` | mono SBR packets, one with a PS extension added; a 300-byte SBR tail | PS noticed and played mono; core plays without SBR |
| HD `elastic_buffer_orders_and_joins`, `timing_and_concealment` | PDUs with cut packets and a bad CRC | packets in order, gaps concealed in time |
| CDR `qpsk_rate_3_4_decodes_everything` | mode 1 / spectrum 1, QPSK 3/4, 7 dB, +1234 Hz | network, 3 services, text, no bad code words |
| CDR `rate_1_4_at_1_db` | QPSK 1/4, 1 dB, -800 Hz | all decodes |
| CDR `below_threshold_gives_nothing_wrong` | QPSK 3/4, 3 dB | no multiplex frame, nothing false |
| CDR `transmission_modes_2_and_3` | 12 dB, -5 kHz / +700 Hz | all decodes |
| CDR `hybrid_modes_beside_an_fm_programme` | spectrum 9, 10, 22, 23 with the FM host, 15 dB | all decodes and the analog audio |
| CDR `qam_and_allocations` | 16-QAM 1/2 15 dB, 64-QAM 3/4 22 dB, allocations 2 and 3 | all decodes |
| CDR `clock_offsets` | +40 and -60 ppm, 12 dB | all decodes, drift measured within 5 ppm |
| CDR `mirrored_spectrum` | spectrum 10, conjugated | all decodes |
| C-QUAM | 25 dB with +120 Hz; 12 dB with fading; plain AM; noise only | stereo found and separated; mono; nothing |
| all modes | blocks of 1, 37 and 4096 samples | the same decodes |
| all modes | empty, NaN, infinite, huge, random input; settings; reset | no panic |

Measured CDR thresholds (spectrum mode 1): QPSK 3/4 about 5.5 dB, QPSK 1/4 about 0 dB (acquisition fails below that within the
6 s tested). The carrier offset pull-in is +-24 beacon carriers (about +-19 kHz in mode 1), as in the C++.

## Fixes over the C++

* HD Radio LOT reassembly memory is capped (about 1 MB in all plus 4 KB per file); the C++ had no cap.
* HD Radio generator: an emergency alert in the SIS can be sent (the C++ generator had none), so the alert decode is tested.
* HD Radio station decode waits until the name, long name and location are in (or 30 s after the call sign), so one station gives
  one decode; slogan and message are their own decodes.
* CDR receiver: the input buffer is hard-bounded to 2 s and the service list to 64 entries.

## Not ported

* **HDC parametric stereo** (mono programmes with PS play in mono) and the **enhanced stream** (stream 1 of MP3/AM; like nrsc5, only
  the core stream is decoded). No recording with either was at hand. Also not ported: the C++ HDC playback path (`hdr_audio`,
  `hdr_hdc`, replaced by `hdc/` and `sound.rs`) and the station span finder `hdr_find` (the receiver searches the band by itself
  instead).
* **FM stereo of the HD Radio analog host**: the analog audio is mono.
* **DRA+ band extension (CDR sound)**: only the DRA core is decoded (the C++ add-on decodes no more).
* CDR: hierarchical modulation and unequal protection of the service data (reported in the `cdr_signal` table, not decoded, as
  in the C++); multi-frequency cooperation is shown but not followed; the ESG and emergency broadcasting payloads are not parsed.
* The plots of the C++ screens (CDR constellation and channel plots, HD Radio spectrum overlay); HD Radio has a constellation
  image.
