# Voice codecs in the Rust port

The digital voice modes of the Rust port play sound through speech codec plug-ins.
RustyAirSDR does not include, download or ship a patented speech codec. You build the plug-ins on your computer,
and the app loads them when it starts. The plug-in files are the same as the C++ OnAir uses
(`rusty-air-sdr-codec-<id>.dll`, `.so` or `.dylib`), so one set of files serves the two apps.

**Do not commit plug-in files or codec source to this repository.**

Some voice codecs are covered by patents in some countries. To build, install and use them is your choice and
your responsibility. Obey the law of your country on listening to radio traffic. Encrypted calls are never decoded.

Broadcast sound is not a plug-in: DAB+, TV, DRM (AAC) and HD Radio (HDC) sound are decoded inside the app, in Rust
(`modes/*`). HDC, the audio codec of HD Radio, is one of these: it is built in (`modes/hdr/src/hd/hdc`), adapted from
FAAD2 with nrsc5's HDC patch. Like the voice codecs, it may be covered by patents in some countries.

## Plug-in ids

| Id | Codec | Modes | Frame that the plug-in gets |
|---|---|---|---|
| `tetra` | TETRA ACELP | TETRA | 137 bytes, one bit per byte, B(1)..B(137) of EN 300 395-2 table 4 |
| `ambe2` | AMBE+2 (3600x2450) | DMR, NXDN, dPMR, P25 phase 2 | 12 bytes: code words C0..C3 (4 x 24 bits), MSB first |
| `ambe` | AMBE (3600x2400) | D-STAR | 12 bytes, the same layout |
| `imbe` | IMBE (7200x4400) | P25 phase 1 | 23 bytes: code words c0..c7 (8 x 23 bits), MSB first |
| `ysf` | AMBE+2 (Yaesu) | Yaesu System Fusion | 7 bytes: the 49 voice bits of V/D mode 2 |
| `aeroambe` | AMBE (4800x3600) | Inmarsat Aero | 12 bytes: the 96 coded bits as received |
| `iridium` | Iridium AMBE | Iridium | 39 bytes: one voice field (two voice frames), 720 samples out |
| `tetrapol` | RP-CELP | TETRAPOL | 16 bytes. The helper builds the C plug-in only from a source file that you give (see below); the Rust one needs none |

The interface is the C ABI of `core/include/dect2/codec/speech_codec.h` (`rusty_air_sdr_speech_open`, `rusty_air_sdr_speech_close`,
`rusty_air_sdr_speech_sample_rate`, `rusty_air_sdr_speech_decode`, and `rusty_air_sdr_speech_abi`, which must return 1).
`crates/rusty-air-sdr-codecs` loads the files. A mode crate uses only `rusty_air_sdr_core::codec`.

A plug-in may also export `int rusty_air_sdr_speech_conceal(void* state, int16_t* pcm, size_t max_samples)`: the
sound of a frame that the receiver lost, made by the codec's own concealment (returns the number of samples, or -1).
The `tetra` plug-ins have it (the C one from the helper's wrapper, which calls mbelib-neo's
`mbe_tetraDecodeFrame` with its bad-frame flag, and the Rust one); see "TETRA voice". A plug-in without it works as
before.

## Codecs as plugins

A speech codec can also be a plugin: a WebAssembly module with a manifest ([`PLUGINS.md`](PLUGINS.md), "Write a speech
codec"). One plugin file runs on each system. A plugin codec runs in a sandbox: a fault in it gives silence and cannot
stop the program. A native plug-in file of this document runs in a helper process of its own: a fault in it stops only
that codec until the next search, not the program (see "A plug-in that crashes or hangs"). When a native file and a
plugin have the same id, the native file is used.

## Folders that are searched

The first folder that has the file is used:

On Android the app has one codecs folder, in its internal storage. Import the files in the app ("Build the plug-ins for
Android" below); [`ANDROID.md`](ANDROID.md) has the details.

1. The user folder: `%LOCALAPPDATA%\RustyAirSDR\codecs` (Windows), `~/Library/Application Support/RustyAirSDR/codecs` (macOS),
   `~/.local/share/rustyairsdr/codecs` (Linux). `RUSTYAIRSDR_DATA_DIR` changes it.
2. The extra folder of the settings (Help > Voice codecs), or `--codecs <dir>` of `rustyairsdr-cli`.
3. The folder in the environment variable `RUSTYAIRSDR_CODEC_DIR` (else `ONAIR_CODEC_DIR`).
4. The user codecs folder of OnAir SDR (`%LOCALAPPDATA%\OnAir\codecs` and the same places with `OnAir`), so codecs that are
   already installed for OnAir SDR work. RustyAirSDR only reads this folder.
5. `codecs` next to the program.
6. Only when you run the program from a source tree: a `codecs` folder that exists beside a folder above the program,
   at most 6 levels up. From `C:\work\onair\RustyAirSDR\rusty-air-sdr\target\release\rustyairsdr.exe`, the app finds `C:\work\onair\codecs`.
   This folder is outside the repository.

In each folder the app looks for the file directly, then in the subfolder of the operating system
(`windows`, `macos` or `linux`).

`rustyairsdr-cli --list-codecs` and Help > Voice codecs show the folders and the status of each id. That window calls the plug-ins
"codec files", because a plugin of the app is another thing ([`PLUGINS.md`](PLUGINS.md)).

## Build the plug-ins (Install helper)

The helpers build the five plug-ins `tetra`, `ambe2`, `ambe`, `imbe` and `ysf` from mbelib-neo 2.6.2 (GPL-2.0-or-later),
at the pinned commit `a3c7bbdae9eb21cbfab57006c1a5daca7bdcba7f`. Each helper shows a notice and asks before it downloads the source.
The wrapper `tools/codec-builder/rusty_air_sdr_codec_wrapper.c` contains no codec.

Run the command in the RustyAirSDR source folder.

**Windows** (MSYS2 with `gcc`, `cmake`, and `ninja` or `mingw32-make`; the script finds MSYS2 in `C:\msys64` and in scoop):

```
powershell -ExecutionPolicy Bypass -File rusty-air-sdr\tools\codecs\build-codecs.ps1 -Ids all
```

Options: `-Out <folder>` puts the files in another folder, `-Yes` accepts the notice without a question,
`-Src <folder or .tar.gz>` uses a source that you already have. Example, for a codecs folder beside the source tree:

```
powershell -ExecutionPolicy Bypass -File rusty-air-sdr\tools\codecs\build-codecs.ps1 -Ids all -Yes -Out C:\work\onair\codecs\windows
```

The script writes `BUILD-INFO.txt` into the output folder: the source, the compiler and the SHA-256 of each file.
The same source, compiler version and options give the same files.

**Linux and macOS** (`git`, `cmake`, a C compiler):

```
bash tools/codec-builder/build-codecs.sh --ids all [--yes] [--out <folder>] [--src <folder>]
```

After the build, press Rescan in Help > Voice codecs. A restart is not necessary.

### Where the source comes from

The helpers download mbelib-neo from `github.com/arancormonk/mbelib-neo` at commit `a3c7bbda`, and the PFFFT library
that it needs from the mirror `github.com/ruslanjan/pffft`: the PFFFT commit that mbelib-neo pins (`77a7ecda`) is
gone from its original repository since December 2026, and the mirror has the same files (the helpers check them).
A move to a newer mbelib-neo, which no longer needs the mirror, is discussed in [MBELIB_NEO_UPGRADE.md](MBELIB_NEO_UPGRADE.md).

## Rust plug-ins (optional)

Some plug-ins also exist as a Rust port of the same mbelib-neo code
([rusty-air-sdr-codecs](https://github.com/ruslanjan/rusty-air-sdr-codecs), GPL-2.0-or-later). For now those are
`ambe2`, `tetra`, `ysf`, `imbe`, `ambe` (D-STAR), `aeroambe` (Inmarsat Aero, below), `iridium` (below) and `tetrapol` (below). A Rust plug-in has the same file name and the same C interface as the C one, so the app needs no
setting. It gives the same sound, sample for sample, as mbelib-neo built without SIMD, host tuning and fused
multiply-add. For `ambe2`, `ysf`, `imbe` and `ambe` the C plug-ins of the helpers use those, so on real speech they differ from the
Rust plug-in by a few steps (of 32768) in some samples (up to 7 for `imbe` on real P25 calls; `ambe` more, up to 257 in
some samples of DVSI-encoded D-STAR speech). The TETRA codec is integer arithmetic only: the C and the Rust `tetra`
plug-ins give the same sound on every computer. (Its codebooks are ETSI numeric data that mbelib-neo carries under its
own terms, `LicenseRef-ETSI-EN-300-395-2-data`, in the C and in the Rust plug-in alike.)

`aeroambe` is not from mbelib-neo: its Rust plug-in is a port of this repository's C plug-in
(`legacy/tools/addons/aeroambe`) with the old mbelib inside libaeroambe, and so it is GPL-3.0-or-later. It gives the
same sound as that C plug-in, sample for sample, with the same `ONAIR_AEROAMBE_UVQ`, `_MUTE` and `_POST` settings. The
old mbelib makes its unvoiced sound with the C library's `rand()`; the Rust plug-in uses the same generator as the C
library of each system (glibc on Linux, msvcrt on Windows, Apple's libc on macOS; only Linux was compared with a C
build). `build-codecs.ps1` builds `aeroambe` only in Rust (`-Ids aeroambe -Rust`); its C plug-in comes from
`build-codecs.sh`. No receiver of the app passes Aero voice frames to it yet.

`iridium` is not from mbelib-neo either: its Rust plug-in is a port of osmo-ir77's Iridium vocoder with this
repository's wrapper (`tools/codec-builder/rusty_air_sdr_codec_iridium.c`), and so it is AGPL-3.0-or-later, as the C
plug-in is. It gives the same sound as the C plug-in, sample for sample (compared on Linux x86-64), when the C plug-in
is built with `-ftrivial-auto-var-init=zero`, which `build-codecs.sh` now passes: osmo-ir77 reads a few voicing flags
from stack memory that it never set, so a C plug-in built without that flag can sound slightly different from one call
to the next. On very loud frames both wrap round past 16 bits as the C code does on x86-64. `build-codecs.ps1` builds
`iridium` only in Rust (`-Ids iridium -Rust`); its C plug-in comes from `build-codecs.sh`. No receiver of the app
passes Iridium voice frames to it yet.

`tetrapol` is a port of OnAir's `onair_codec_tetrapol.c` (the TETRAPOL RP-CELP decoder written for OnAir from PAS
0001-7), and so it is GPL-3.0-or-later. It gives the same sound as the C plug-in, sample for sample (compared on Linux x86-64):
the decoder is plain double arithmetic, and the port keeps C's order of operations and uses the correctly rounded
values of the one library call (the fade of damaged frames), so the Rust plug-in itself uses no library maths and
sounds the same on every computer. C builds on Windows, macOS and ARM were not compared. The Rust plug-in needs no source file: `build-codecs.sh
--ids tetrapol --rust` builds it without `--tetrapol-src` (then there is no C copy to switch back to), and with
`--rust`, `--ids all` includes it. `build-codecs.ps1` builds `tetrapol` only in Rust (`-Ids tetrapol -Rust`). The
TETRAPOL receiver of the app counts voice frames but does not pass them to the codec yet, and the decoder's LAR
tables and bit order are estimates that were never checked on a real call.

The helpers still build the C plug-ins as before. Add the Rust option to also build the Rust plug-ins and put them
in use:

```
bash tools/codec-builder/build-codecs.sh --ids all --rust                                        # Linux, macOS
powershell -ExecutionPolicy Bypass -File rusty-air-sdr\tools\codecs\build-codecs.ps1 -Ids all -Rust   # Windows
```

This needs Rust (<https://rustup.rs>). On Windows it also needs MSYS2's MINGW64 compiler
(`pacman -S mingw-w64-x86_64-gcc`): the Rust plug-in is linked with it, so that its math functions are those of the
reference (mbelib-neo built by MINGW64 gcc). The helper's own C plug-ins are built with UCRT64 gcc when it is
installed, whose math functions round a few results differently, so on Windows the C and Rust plug-ins can differ by
1 step in some samples even on synthetic test frames.

Both builds are kept in the codecs folder: `c/` holds the C plug-ins and `rust/` the Rust ones. The app does not look
in these two folders. The plug-in directly in the codecs folder is the one in use. To go back to the C plug-in, for
example if a Rust plug-in sounds wrong, switch without building:

```
bash tools/codec-builder/build-codecs.sh --use c --ids ambe2                                     # Linux, macOS
powershell -ExecutionPolicy Bypass -File rusty-air-sdr\tools\codecs\build-codecs.ps1 -Use c -Ids ambe2  # Windows
```

`--use rust` (`-Use rust`) switches back to the Rust plug-in. Press Rescan in Help > Voice codecs afterwards; if the
app has the file open on Windows, close the app first. You can also copy the file from `c/` or `rust/` by hand.
`--rust` and `--use` are not for `--android` or `--web`.

To see which one is in use, open Help > Voice codecs: the Build column says `Rust <version> (<commit>)` for a Rust
plug-in and `C` for one built from C. `rustyairsdr-cli --list-codecs` prints the same on each working line. A Rust
plug-in built before this tag existed (December 2026, the first ambe2 builds) is shown as `C`: build it again.

## Build the plug-ins for Android

A phone cannot build the plug-ins. Build them on a computer (Linux or macOS) and import them in the app.

You need: `git`, `cmake`, `zip` and the Android NDK, r27 or later (Android Studio > SDK Manager > SDK Tools > NDK, or
the zip from <https://developer.android.com/ndk/downloads>). The helper finds the newest NDK in the usual SDK folders
(`~/Android/Sdk/ndk` on Linux, `~/Library/Android/sdk/ndk` on macOS). For an NDK in another folder, set
`ANDROID_NDK_HOME` to that folder (the one that contains `build` and `toolchains`). On Windows, run the helper in WSL
with the Linux NDK. Run the same helper with `--android` in the RustyAirSDR source folder:

```
export ANDROID_NDK_HOME=~/Android/Sdk/ndk/27.2.12479018      # your NDK folder
bash tools/codec-builder/build-codecs.sh --android --ids all
```

The helper shows the notice, asks before it downloads the source, and builds the plug-ins for 64-bit ARM
(`arm64-v8a`, Android 8.0 and later, aligned for 16 kB pages). The result is the folder `rusty-air-sdr-codecs-android` and the
file `rusty-air-sdr-codecs-android.zip` in the current folder.

`--ids all` gives seven plug-ins: `tetra`, `ambe2`, `ambe`, `imbe`, `ysf` (from mbelib-neo), `aeroambe` (from the
mbelib of libaeroambe and `legacy/tools/addons/aeroambe`) and `iridium` (from the codec folder of osmo-ir77, AGPL, and
`tools/codec-builder/rusty_air_sdr_codec_iridium.c`). The helper downloads each source at one fixed commit.

`tetrapol` is different. Its decoder is one file, `onair_codec_tetrapol.c`, in the `source` folder of the codec set of
OnAir SDR. This repository does not contain codec source, and the helper does not download that file. Give it to the
helper, and `all` then also builds `tetrapol` (with `--rust` and no source file, `all` builds only the Rust
`tetrapol`):

```
bash tools/codec-builder/build-codecs.sh --android --ids all --tetrapol-src ~/OnAir-codecs-android-arm64.zip
```

`--tetrapol-src` accepts the file, a folder that contains it (or contains `source/` with it), or the zip of the codec
set. The same ids and the same option work without `--android`, for Linux and macOS. They do not work with `--web`,
and the Windows helper (`build-codecs.ps1`) builds only the five mbelib-neo plug-ins in C (`aeroambe`, `iridium` and
`tetrapol` only in Rust, with `-Rust`).

Install on the phone:

1. Copy `rusty-air-sdr-codecs-android.zip` to the phone (USB cable, or a cloud folder).
2. In RustyAirSDR: **More > Help > Voice codecs > Import .so or .zip…**, and pick the zip.
3. A line at the bottom of the screen tells which files were installed and which were refused, with the reason.
   The table of the window then shows "working" for each codec.

The app checks each file before it copies it: the name, that it is a 64-bit ARM library, and that it was built for
Android. A library from a desktop Linux (also Linux on ARM) is refused, because Android cannot load it.

### One library in place of the plug-ins (as OnAir SDR for Android)

RustyAirSDR also uses `libmbe-neo.so` (mbelib-neo) or `libmbe.so` (mbelib) directly, on each system: a file with this
name in a codecs folder gives the ids `ambe2`, `ambe`, `imbe` and `ysf`. A zip that you made for OnAir SDR on Android
thus works without change. TETRA voice needs the plug-in `rusty-air-sdr-codec-tetra`. A plug-in file of an id is used before
the library. To build only the library for Android:

```
git clone https://github.com/arancormonk/mbelib-neo && cd mbelib-neo
cmake -S . -B build-android -DCMAKE_BUILD_TYPE=Release \
      -DCMAKE_TOOLCHAIN_FILE="$ANDROID_NDK_HOME/build/cmake/android.toolchain.cmake" \
      -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-26 \
      -DBUILD_SHARED_LIBS=ON -DMBELIB_BUILD_TESTS=OFF -DMBELIB_BUILD_EXAMPLES=OFF -DMBELIB_WARNINGS_AS_ERRORS=OFF \
      -DCMAKE_SHARED_LINKER_FLAGS="-Wl,-z,max-page-size=16384"
cmake --build build-android
```

Take `build-android/libmbe-neo.so` (keep the name), put it in a zip or copy it as it is, and import it as above.

The `--android` build of the helper and the import on a phone were not tested when this was written (no NDK and no
phone were available).

## TETRA voice

The TETRA mode plays a clear call on the carrier that it receives:

- The traffic channel decoding (TCH/S, EN 300 395-2 clause 5.5) is in `modes/dmr/src/tetra/traffic.rs`.
  The `tetra` plug-in makes the sound.
- A call is played only when its set-up message (D-SETUP or D-CONNECT) said "no encryption" and named the received carrier.
  Bursts that come up to 2 s before the set-up message wait and are played when the message arrives.
- An encrypted call is never decoded. A call whose set-up was not heard is not played. The setting
  "Play calls whose set-up was not heard" changes that; an encrypted call then gives noise, and nothing is decrypted.
- One timeslot is played at a time. The setting "Voice timeslot" selects it (0: the first timeslot with clear voice).
- A call on another carrier of the cell is not played. Tune to that carrier.

A frame that was lost inside a call (a half or whole slot stolen for signalling, or a frame whose check failed) is
first filled with the last good frame again, through the codec, at its full level for up to 3 frames in a row (90 ms).
Some networks steal many slots of a call, at times every other slot, to repeat the set-up of other calls; a
fade in each of those holes makes the voice pump. A longer loss then fades out: through the codec's own concealment
(EN 300 395-2 clause 4.2.3.2: the last good frame's parameters, 6 dB quieter each frame), at most 16 frames in all,
when the `tetra` plug-in has `rusty_air_sdr_speech_conceal` (the C plug-in built by the helper from now on, and the
Rust one); with an older plug-in by the app, quieter frame by frame and silent after 6 frames. A loss at the start of
a call or after a pause is silent either way.

The cell table shows the row "Voice": the timeslot that is played, why a call is not played, or that the codec is missing.

## CDR sound (DRA), built in

CDR (China Digital Radio, `cdr` mode) codes its sound with DRA+: a DRA core (GB/T 22726) and a band extension in the
auxiliary data. The app decodes the DRA core itself, with no plug-in: `modes/hdr/src/cdr/dra` is a Rust port of the
MIT decoder `dradec.c` of maliwen2015 (ffmpeg_cavs_dra), whose FFT and IMDCT come from FAAD2 (GPL-2.0-or-later). The
band extension is not decoded, so the sound stops at the core's bandwidth; the receiver status says
"core only (DRA+ band extension not decoded)". The C++ OnAir still needs its `libonair_dra` add-on (legacy/docs/CODECS.md).

- **Settings** (Decodes > Settings, on a phone too): *Audio service* (1 to 8, in the order of the multiplex),
  *Digital audio (DRA)* (off plays the analogue FM host of the hybrid modes, or nothing), *Analogue FM programme*.
- A lost or damaged frame repeats the last one, fading, then gives silence. The DRA units have no CRC of their own:
  the LDPC code protects the whole logical frame and CRC-32s protect only the multiplex headers. So a unit with a byte
  in an LDPC code word that failed is concealed, never decoded. A frame whose samples would still be more than twice
  full scale is refused as damaged, so garbage does not play as a loud burst.
- The output was checked against `dradec.c` sample for sample (0 LSB on the real clips and on synthetic frames), with
  two fixes to the C that the reference was patched with too; `tools/dra/README.md` has the method and every
  deliberate difference from the C.

## TV sound (AC-4), built in

Dolby AC-4 (ETSI TS 103 190-1 / -2) is the sound of ATSC 3.0 and of some DVB services. The app decodes it itself, with
no plug-in: `crates/rusty-air-sdr-ac4` is a Rust port of libac4dec (github.com/Felbs/ac4-decoder @ ca7733f,
Apache-2.0, written from the ETSI documents), with the same arithmetic in the same order. The C++ OnAir still loads
libac4dec or an FFmpeg with AC-4 as an add-on (legacy/docs/CODECS.md).

- **Where it plays**: DVB (stream type 0x06 with the AC-4 descriptor, sync frames in PES) in every TV mode, and ATSC 3.0,
  whose remux now sends the MP4 AC-4 track as DVB AC-4 instead of dropping it. Output is stereo (the stream's own
  downmix coefficients, else Lo/Ro), loudness normalised to -24 dB with the stream's DRC, 0.4 s behind the input (the
  decoder looks 12 frames ahead).
- **Damaged frames**: a sync frame whose CRC fails, a frame that breaks a bitstream rule (the table of contents, the
  `audio_size` closure and others) or a gap in the sequence counter is concealed the decoder's way: its spectrum is
  zeroed, so the previous frame fades out through its window. A frame much louder than the programme is muted with
  short ramps (level guard). Lost frames still take their time, so picture and sound stay in step.
- **Checked against the C**: the f64 output equals libac4dec's bit for bit, with the same status and reason per frame,
  on real streams (shaka-packager, androidx/media), on 234 synthetic streams from libac4dec's test suite, on damaged
  frames, in debug and release builds and with two rustc versions. `crates/rusty-air-sdr-ac4/tests/c_reference.rs`
  pins the C's output hashes; `tools/c_pcm.c` and `examples/ac4_pcm.rs` are the comparison pair.
- Patents and trademarks: see `crates/rusty-air-sdr-ac4/NOTICE` (AC-4 is a patented, licensed technology; the
  Apache-2.0 patent grant covers only the contributors' own claims).

## Check that it works

```
rustyairsdr-cli --list-codecs
rustyairsdr-cli --mode tetra --file tetra.cs8 --rate 2000000 --save-audio tetra.wav
rustyairsdr-cli --mode dmr --file dmr.cs8 --rate 2400000 --offset 31400 --save-audio dmr.wav
```

The decodes list shows "TETRA clear voice on timeslot N" and "end of voice ... speech frames" (DMR: "end of voice call").
When the codec is missing, the status line says "voice codec <id> missing".

## A plug-in that crashes or hangs

A plug-in is native code that RustyAirSDR did not build. RustyAirSDR never loads it into its own process. Each plug-in file runs in a
small helper process of its own: the program starts itself again with `--rusty-air-sdr-codec-host <file>` (`rusty_air_sdr_codecs::host`),
and sends each frame to the helper over a pipe.

- A plug-in that crashes or aborts ends only its helper. A plug-in that does not answer within 1.5 s has its helper killed.
  The same happens when a plug-in writes on the standard output, which the helper uses for its answers.
- That codec is then stopped for the rest of the run: its calls give no sound, the codec table shows "stopped" and why,
  and the log has one line. The receiver, the other codecs and the program go on. "Look again" in the codec help
  (`Codecs::rescan`) starts a new helper.
- "Illegal instruction" (Windows exit code -1073741795, 0xC000001D; signal 4 on Linux and macOS): the plug-in uses
  processor instructions this CPU lacks. mbelib-neo's Release build tunes for the CPU of the computer that builds it
  (`-march=native`), so plug-ins built on a CPU with AVX-512 and copied to another computer stopped this way. The build
  helpers now pass `-DMBELIB_ENABLE_NATIVE=OFF` (SSE2, with AVX2 kernels picked at run time), so their files run on any
  x86-64 CPU. Plug-ins built by an older helper on another computer: build them again on this one.
- The messages have size limits: a frame of more than 16 KB is not sent, and at most 16000 samples of one frame are believed.
- Threading: all calls into one plug-in file are made on the one thread of its helper, one after the other. A plug-in
  never sees two calls at the same time, also when two receivers use the same codec.

- Memory (`rusty_air_sdr_codecs::limits`): on Linux and Android the data memory of a helper is at most 256 MB (`RLIMIT_DATA`).
  A plug-in that asks for more gets no memory, its helper ends and only that codec stops, before the computer must swap
  or its out-of-memory killer stops RustyAirSDR. On all Unix systems a crash writes no core file.

What the helper does not do: it sets no processor limit (the 1.5 s time limit of each call stays), and on Windows and
macOS no memory limit yet. The C++ app guards a plug-in with a thread in the same process
(`core/include/dect2/codec/codec_guard.h`); a separate process also survives a fault that a thread cannot catch.
A program that uses the `rusty-air-sdr-codecs` crate calls `rusty_air_sdr_codecs::host::serve_if_requested()` first in `main`, or ships
the `rusty-air-sdr-codec-host` program beside it (or names it in `RUSTYAIRSDR_CODEC_HOST`).
