# DRA decoder: tables and the check against the C

`modes/hdr/src/cdr/dra` is a Rust port of `dradec.c`, the DRA decoder of maliwen2015
(<https://github.com/maliwen2015/ffmpeg_cavs_dra>, MIT, inside `ffmpeg-7.1.2_cavs_dra.patch`, head eb94ceb). It is the
decoder that the C++ OnAir loads as its DRA+ add-on (`legacy/tools/addons/dra/extract_dra.py` writes `dradec.c` and
`dradec.h` from the patch). `dradec.c` embeds FAAD2's complex FFT and IMDCT (GPL-2.0-or-later), ported in `mdct.rs`.

**`dradec.c` itself is not in this repository.** Get it with `extract_dra.py`.

## Files

| File | What it does |
|---|---|
| `gen_tables.py` | Writes `books.rs`, `mdct_tables.rs` and `win_tables.rs` from `dradec.c` and `floats.txt`. The Huffman tables are stored as code words and rebuilt; the script checks that the rebuilt tables equal the C ones. |
| `dump_floats.c` | Prints the float tables of the compiled C (windows, step sizes, IMDCT and FFT twiddles) as `%.9e`, so the Rust tables hold the same `f32` values. |
| `c_pcm.c` | Runs `DRADecodeFrame` on a `.fr` file (u16 little-endian length + frame, one per frame). It keeps the decoder unless the format changes. It does not use the C stream layer, which keeps bytes of earlier frames and scans them again. |
| `dradec-fixes.patch` | The two bug fixes of the reference (see below). |
| `cmp.py` | Compares two `.out` files frame by frame: accept/refuse, max and RMS difference in LSB. |

`modes/hdr/examples/dra_pcm.rs` is the Rust side: `cargo run --release -p rusty-air-sdr-mode-hdr --example dra_pcm -- in.fr out.out`
(a third argument `1` gives a fresh decoder per frame; `DRA_NO_PEAK_LIMIT=1` turns off the loud-frame guard; `DRA_VERBOSE=1`
prints why frames are refused).

```sh
python3 extract_dra.py            # in legacy/tools/addons/dra: dradec.c, dradec.h
cp dradec.c dradec_fix.c && patch dradec_fix.c < rusty-air-sdr/tools/dra/dradec-fixes.patch
cc -O2 -ffp-contract=off -w -I. -DSRC='"dradec_fix.c"' rusty-air-sdr/tools/dra/c_pcm.c -lm -o c_pcm
./c_pcm clip.fr c.out
cargo run --release -p rusty-air-sdr-mode-hdr --example dra_pcm -- clip.fr rs.out
python3 rusty-air-sdr/tools/dra/cmp.py c.out rs.out
```

The C must be built without fused multiply-add (`-ffp-contract=off`); Rust never fuses.

## Results

Rust against `dradec.c` with the two fixes, decoder state kept from frame to frame:

| Frames | Compared | Max difference |
|---|---|---|
| Guangzhou stereo clip (real CDR, 24 kHz, `modes/hdr/tests/data/dra_guangzhou_stereo.fr`) | 70 / 70 | 0 LSB |
| 89.3 MHz mono clip (real CDR, 24 kHz, `dra_893_mono.fr`) | 48 / 48 | 0 LSB |
| Synthetic frames, all window sequences, joint intensity coding | 5000 / 5000 | 0 LSB |
| Synthetic frames, basic and joint coding sets | every frame both accept (the others have window types 13 to 15, which Rust refuses) | 0 LSB |

The source build of `dradec.c` gives the same samples as the shipped `libonair_dra.so` on both clips. Without the window
fix, frames 21 and 22 of the Guangzhou clip differ by up to 3404 LSB; the 89.3 clip is the same with or without the fixes.

The unit tests hold FNV-1a hashes of the patched C output of the two real clips (`dra/tests.rs`), of the C Huffman tables
and of the C window tables, so a change shows without the C.

## Deliberate differences from the C

1. **Joint intensity coding step** (fix, also in the reference patch): the C scales with `g_fQStepTableJic[band]`; the
   decoded step index of the band is meant.
2. **Windows 10 and 11** (fix, also in the reference patch): the C has SHORT_SHORT2BRIEF and SHORT_BRIEF2BRIEF swapped in its
   window table, so the overlap of a short and a brief block does not add up (`win.rs` test `short_sequences_overlap_perfectly`).
3. **Sum channel of a channel pair**: Rust uses channel n - 1; the C reads channel `ch & 2`, which is wrong from the third
   pair on. No CDR stream has more than one pair.
4. **Window types 13 to 15 refuse the frame**: the standard does not define them. The C takes them as short sequences
   (its short-window test is true for them) and gives the blocks types 9 to 12.
5. **Bounds checks**: every index into a table or the spectrum is checked; a damaged frame is refused, never read or
   written out of bounds. The recursive Huffman escape is capped at 4096.
6. **Loud frames are refused**: a frame whose samples would be more than twice full scale (`MAX_PEAK`) is treated as
   damaged, because the core frame has no CRC. No real frame comes near it (the loudest real sample is 15591).
7. **Mono with an LFE channel plays mono**: the C puts the LFE channel in the right output channel.
8. **Rate 22050 Hz**: the C labels index 4 as 22100 Hz.
9. **A format change resets the decoder**: the C stream layer drops one frame after a header change.
10. **Only the core is decoded**, as in the C: the auxiliary data (DRA+ band extension and parametric stereo) is skipped.
