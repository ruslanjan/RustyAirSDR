# Plugins

A plugin adds functions to RustyAirSDR without a new build of the program. This document tells you how to write one.

A plugin can add three things:

| Item | What it is | Needs code |
|---|---|---|
| Mode | A receiver. It gets the IQ samples of the channel and reports decodes, text, tables, pictures and audio. It is in the mode list as a built-in mode is. | Yes |
| Speech codec | A decoder for coded voice frames. The built-in voice modes and the plugin modes can use it. | Yes |
| Signature | A row of the signal identifier (Identify). It tells the identifier how a signal looks and which mode decodes it. | No |

A plugin is a folder with two files:

```
example_tone/
  plugin.toml          the manifest: what the plugin adds
  example_tone.wasm    the code, as a WebAssembly module (not necessary for signatures only)
```

Contents of this document:

1. [Why WebAssembly](#1-why-webassembly)
2. [Quick start](#2-quick-start)
3. [Where the program looks for plugins](#3-where-the-program-looks-for-plugins)
4. [The manifest](#4-the-manifest)
5. [The interface, version 1](#5-the-interface-version-1)
6. [Write a mode](#6-write-a-mode)
7. [Write a speech codec](#7-write-a-speech-codec)
8. [Write a signature](#8-write-a-signature)
9. [Limits, and what occurs when a plugin fails](#9-limits-and-what-occurs-when-a-plugin-fails)
10. [Version rules](#10-version-rules)
11. [Test your plugin](#11-test-your-plugin)
12. [The other extension methods](#12-the-other-extension-methods)
13. [What plugins cannot do in this version](#13-what-plugins-cannot-do-in-this-version)

## 1. Why WebAssembly

The code of a plugin is a WebAssembly module. The program runs it in a sandbox, with one of two runtimes:

| Runtime | Targets | Speed |
|---|---|---|
| JIT compiler (`wasmtime`): the plugin code becomes machine code when the plugin is loaded | x86-64 and ARM64 (Windows, Linux, macOS, 64-bit ARM boards and phones) | About 2 times slower than built-in code |
| Interpreter (`wasmi`, Rust only) | All targets. It is the only runtime on 32-bit ARM. | 25 to 40 times slower than built-in code |

The plugin file is the same for the two runtimes. The program uses the JIT compiler where the build has it. If the
JIT compiler cannot take a plugin, the program tries the interpreter. The environment variable
`RUSTYAIRSDR_PLUGIN_RUNTIME=interpreter` (or `jit`) selects the runtime; `rustyairsdr-cli --list-plugins` shows the
runtime of each plugin.

Three methods were compared before WebAssembly was selected:

| | Native library with a C ABI (`.dll`, `.so`) | Separate program (pipes) | WebAssembly module |
|---|---|---|---|
| Files that the author must build | One for each system and processor (Windows x64, Linux x64, ARM 32 bit, ARM 64 bit, Android) | One for each system and processor | **One file for all** |
| A crash in the plugin | Stops the program | Stops only the plugin | **Stops only the plugin** |
| A loop without an end in the plugin | The receiver hangs | The plugin is killed | **The plugin is stopped** |
| Access to files, network, memory of the program | Full | Full (as a program of the user) | **None** |
| Android | The system limits native code from data folders | The system does not let an app start downloaded programs | **Works: the file is data** |
| `unsafe` code in the host | Necessary | Not necessary | **Not necessary** |
| Speed | Full | Full, but each sample block is copied through a pipe | About half of full speed with the JIT compiler; much slower with the interpreter (see below) |
| Languages | C, C++, Rust | All | Rust, C, C++, Zig and others that compile to WebAssembly |

Stability has priority in this project, and the program must run on small single-board computers and on phones.
Thus WebAssembly is the plugin format. These values were measured with the release build on an x86-64 server (not
on an ARM board):

| Plugin | Signal | Built-in code | JIT compiler | Interpreter |
|---|---|---|---|---|
| Example tone burst finder | 10 s at 48 kHz | - | 0.004 s | 0.04 s |
| DMR receiver (`plugins/example-dmr`, the same code as the built-in mode) | 12 s at 48 kHz | 0.14 s | 0.36 s | 5.0 s |

With the JIT compiler, a heavy mode such as DMR is a good plugin on a 64-bit computer or board. With the
interpreter (32-bit ARM), a light mode, a speech codec or a slow data mode is good as a plugin, but a heavy mode is
too slow for real time on a small board: such a mode is better as a built-in mode crate (`modes/`).

The JIT compiler has a cost: about 55 more crates in the build, and a compile step when a plugin is loaded (0.4 s
for the DMR plugin). The interpreter is built with its portable (loop) dispatch. Its faster dispatch needs a
compiler optimisation that is not guaranteed; without it, a long loop in a plugin overflowed the stack of the
program in a test build.

## 2. Quick start

The folder [`rusty-air-sdr/plugins/example-tone`](../plugins/example-tone) is a complete plugin in Rust: one mode, one
codec, one signature. [`rusty-air-sdr/plugins/example-c`](../plugins/example-c) is a small plugin in C.
[`rusty-air-sdr/plugins/example-dmr`](../plugins/example-dmr) is the DMR receiver of the program as a plugin: a full digital
voice mode that uses a speech codec of the program.

You need Rust 1.95 or later ([rustup.rs](https://rustup.rs)). Build the example:

```
rustup target add wasm32-unknown-unknown
cd rusty-air-sdr/plugins/example-tone
cargo build --release --target wasm32-unknown-unknown
```

Then install it in the app:

1. Open Tools > Plugins and push "Install from a folder…".
2. Choose the folder `example-tone`: the folder that contains `plugin.toml`. The program finds the WebAssembly file
   that cargo made in the folder `target`.
3. Start the program again. The mode "Example tone bursts" is in the group "Plugins".

You can also install it by hand, for example on a computer without a screen:

1. Find the plugins folder: `rustyairsdr-cli --list-plugins` shows the folders.
2. Make the folder `example_tone` in it.
3. Copy `plugin.toml` and `target/wasm32-unknown-unknown/release/example_tone.wasm` into that folder.
4. Start the program again. `rustyairsdr-cli --list-plugins` shows the plugin.

Your own plugin does not have to be in this repository. Make a new folder at any place and put three files in it:
[section 6](#6-write-a-mode) prints them complete. When you prefer to start from a copy of `example-tone`, change these
things in the copy:

- in `Cargo.toml`: the `name`, and the SDK line (the path `../sdk/rust` is correct only in this repository):
  `rusty-air-sdr-plugin-sdk = { git = "https://github.com/ruslanjan/RustyAirSDR", features = ["std"] }`;
- in `plugin.toml`: each `id`, the names, the `mode` of the signature, and `wasm`. Cargo names the file after the crate,
  with `_` for `-`: the crate `acme-beacon` gives `acme_beacon.wasm`.

## 3. Where the program looks for plugins

Each plugin is a folder that contains `plugin.toml`. The program looks in these folders, in this order:

1. The user folder: `%LOCALAPPDATA%\RustyAirSDR\plugins` (Windows),
   `~/Library/Application Support/RustyAirSDR/plugins` (macOS),
   `~/.local/share/rustyairsdr/plugins` (Linux; `$XDG_DATA_HOME/rustyairsdr/plugins` when that variable is set).
   The environment variable `RUSTYAIRSDR_DATA_DIR` changes it to `<that folder>/plugins`.
2. The folder in the environment variable `RUSTYAIRSDR_PLUGIN_DIR`.
3. The folder `plugins` next to the program.

When two folders contain the same plugin id, the first one is used and the other is reported as "not used". In one plugins
folder, the folders are read in the order of their names: `a_copy` comes before `acme`.
Plugins are loaded one time, when the program starts. After you add or change a plugin, start the program again.

The program looks only one level deep: `plugins/example_tone/plugin.toml`. A `plugin.toml` directly in the plugins
folder, or one folder deeper (`plugins/example/example_tone/plugin.toml`, as some archives make it), is not used, and
the program tells you to move it. A folder without `plugin.toml` is only mentioned.

### The Plugins window, safe mode and disabled plugins

Tools > Plugins shows the plugins of this run and their state. In this window you can:

* install a plugin from a folder ("Install from a folder…"): the program checks the plugin and copies it into the user
  folder, with the plugin id as the folder name (see below);
* delete a plugin of the user folder;
* disable or enable a plugin;
* set safe mode: no plugin is loaded.

Each change has an effect at the next start of the program. The state of a plugin says what is so now and, when it is
different, what the next start changes:

| State | Meaning |
|---|---|
| "loaded" | It works, and nothing changes at the next start. |
| "new: it loads at the next start" | You installed or copied it after the program started. When a mode of it cannot be used, or `plugin.toml` has a warning, the lines below the state say so now. |
| "loaded with problems" | A part of the plugin is not used, `plugin.toml` has a warning, or a mode or codec of the plugin stopped in this run. The lines below the state say which part and why, for example a mode with the id of a built-in mode. Such a mode has "(not used)" in the list "Modes". |
| "loaded, but it adds nothing" | The manifest has no mode, codec or signature, or the program uses none of them. |
| "loaded; 1.3 loads at the next start" | You installed another version. The loaded one stays in use until the program stops. The window also sees a new build with the same version number. |
| "loaded now; it does not load at the next start (disabled)" | You disabled it, or set safe mode. |
| "not used: ..." | The program refused the plugin. The text is the reason. |

The window shows the `version` of `plugin.toml`, not the one of `Cargo.toml`. Change it there for each version that you
give to others.

The window writes the file `state.toml` in the user folder:

```toml
safe_mode = false
disabled = ["example_tone"]
```

Choose the folder that contains `plugin.toml`. Install copies only these files, because a plugin cannot read files:

* `plugin.toml`;
* the WebAssembly file that `plugin.toml` names. The program looks for it beside `plugin.toml` and in
  `target/wasm32-unknown-unknown/release` (where cargo puts it). When the two are there, it takes the newer one;
* the text files beside `plugin.toml` with a name that starts with `README`, `LICENSE`, `LICENCE` or `COPYING`: at most
  20 files of at most 1 MB each.

Install does not follow links. When you change the plugin, build it and install the folder again: the new copy replaces
the old one. When `Cargo.toml` or a file directly in `src` is newer than the WebAssembly file, the window tells you to
build again.

Cargo puts the WebAssembly file into another `target` folder when the crate is a member of a workspace (then it is in the
folder of the workspace) or when `CARGO_TARGET_DIR` is set. Install does not look there: copy the file from there beside
`plugin.toml`.

Keep your project outside the plugins folder. Install replaces the folder with the plugin id, and Delete deletes a whole
folder. Thus the two refuse a folder that holds more than the files above, for example `.git`, `Cargo.toml` or `src`,
and tell you what they found.

You can also change `state.toml` in a text editor. If the program cannot read the file, it loads no plugin
(safe mode), and the Plugins window shows the file and the line with the error. Repair the file, or change something in
the window: the program then writes a new file and keeps the damaged one as `state.toml.corrupt`. The list of the disabled
plugins is not known in this case, so all plugins load after you turn safe mode off.
`rustyairsdr-cli --list-plugins` shows the plugins that were not loaded.

On Android there is no install button: copy the plugin folder with a computer ([`ANDROID.md`](ANDROID.md)).

When the mode of the last run came from a plugin that is not loaded now, the app starts with its usual mode and tells
you the id of the missing mode.

## 4. The manifest

`plugin.toml` is a [TOML](https://toml.io) file. A field that the program does not know is ignored, with a warning in
`--list-plugins`: most of the time it is a spelling mistake (`samplerate` for `sample_rate`, `[[modes]]` for `[[mode]]`).
A manifest with an error is refused as a whole; `--list-plugins` shows the reason.

### Plugin fields

| Field | Necessary | Contents |
|---|---|---|
| `abi` | Yes | The interface version. Must be `1`. |
| `id` | Yes | The plugin id: 1 to 24 lower-case letters, digits or `_`. |
| `name`, `version`, `author`, `license`, `description` | No | Text for the plugin list. |
| `wasm` | For modes and codecs | The file name of the WebAssembly module in the plugin folder. Not a path, without `:`, and not the name of a device on Windows (`nul.wasm`). At most 16 MiB. |
| `memory_mb` | No | The most memory that one instance of the plugin can use, 1 to 256 MiB. Default 32. |

### `[[mode]]`: one table for each mode (at most 16)

| Field | Necessary | Contents |
|---|---|---|
| `id` | Yes | The mode id: 1 to 32 lower-case letters, digits or `_`. It must be different from each built-in mode id and name. Use a prefix of your own (`acme_beacon`). |
| `name` | No | The name in the mode list. Default: the id. |
| `group` | No | A group of the mode list (`rusty_air_sdr_core::GROUPS`, for example `"Two-way Radio"`). Default `"Plugins"`. |
| `blurb` | No | One line below the mode selector. |
| `sample_rate` | Yes | The rate of the complex samples that the mode gets, Hz (1000 to 4 000 000). The program resamples the channel to this rate. |
| `source_rate` | No | The rate that a radio is set to for this mode, Hz. Default: 1 024 000, or `sample_rate` when that is more. |
| `bandwidth` | No | The width of the channel marker, Hz. Default: 80 % of `sample_rate`. It is only the marker: the program does not filter to this width, so the mode gets all of `sample_rate`, with the signals beside the channel. |
| `band_center` | No | The centre of the marker from the tuned frequency, Hz. Default 0. |
| `default_frequency` | No | A usual frequency of the signal, Hz. |
| `audio` | No | `true` when the mode gives audio. |
| `keys` | No | More words for the mode search box. |

### `[[mode.param]]`: one table for each setting of the mode (at most 32)

The program shows the settings, keeps their values and checks a new value before the plugin gets it.

| Field | Contents |
|---|---|
| `key` | The key: lower-case letters, digits or `_`. |
| `label` | The label in the settings. |
| `kind` | `"bool"`, `"int"`, `"float"`, `"choice"` or `"text"`. |
| `default` | The default value, as text: `"10"`, `"0.25"`, `"true"`. For `choice`: one of the options. Programs newer than 0.2.48 also take `10`, `0.25` and `true` without the quotation marks; an older program refuses such a plugin. |
| `min`, `max` | The limits for `int` and `float`. Without them there is no limit. |
| `options` | The list of values for `choice`. |

### `[[codec]]`: one table for each speech codec (at most 16)

| Field | Necessary | Contents |
|---|---|---|
| `id` | Yes | The codec id: lower-case letters, digits or `_`. A mode asks for a codec by this id. |
| `name` | No | The name for the plugin list. |
| `sample_rate` | No | The PCM rate of the decoder, Hz (4000 to 96 000). Default 8000. |

### `[[signature]]`: one table for each row of the identifier (at most 256)

See [section 8](#8-write-a-signature).

## 5. The interface, version 1

The WebAssembly module is for the 32-bit target without a system interface (`wasm32-unknown-unknown` in Rust,
`--target=wasm32 -nostdlib` in clang). It must not import WASI functions: the program gives only the functions of the
module `rusty_air_sdr` below.

Plugins made for OnAir SDR still load: the program also gives the same functions under the module `onair`, and it
also accepts the export names that start with `onair_` (for example `onair_mode_open`).

Rules for all functions:

- Text is UTF-8 with a pointer and a length. There is no zero byte at the end.
- Numbers in memory are little-endian.
- The program makes **one instance of the module for each receiver and for each speech decoder**. Each instance has
  its own memory. Thus the plugin can keep its state in global variables, and it has one thread.
- The program calls one function at a time. The functions of the host do not call the plugin.

### Functions of the plugin (exports)

| Export | Necessary | Function |
|---|---|---|
| `memory` | Yes | The memory of the module. |
| `rusty_air_sdr_abi() -> i32` | Yes | Returns `1`. |
| `rusty_air_sdr_alloc(size: i32) -> i32` | Yes | Returns the address of a buffer of `size` bytes, aligned to 8 bytes, or 0. The program writes its input into such buffers (samples, coded frames, settings). It asks for a small number of buffers for each instance and never gives them back. |
| `rusty_air_sdr_mode_open(index: i32, sample_rate: f64) -> i32` | For modes | Starts mode number `index` (the position of its `[[mode]]` table, from 0). Returns 0 when the mode started. |
| `rusty_air_sdr_mode_process(iq: i32, count: i32)` | For modes | `count` complex samples at address `iq`: `count` pairs of `f32` (I, then Q). Full scale is 1.0: a carrier of amplitude 1.0 has the power 1.0, which is 0 dBFS. At most 4096 samples in one call. The values are always finite numbers. |
| `rusty_air_sdr_mode_param(key: i32, key_len: i32, value: i32, value_len: i32) -> i32` | No | A setting got a value. The program sends each setting after `rusty_air_sdr_mode_open` and after each change. Return 0 to accept the value. |
| `rusty_air_sdr_mode_tuning(center_hz: f64, offset_hz: f64)` | No | The centre frequency of the radio and the offset of the channel. The channel is at `center_hz + offset_hz`. |
| `rusty_air_sdr_mode_reset()` | No | The receiver was tuned to another signal: forget the state. The settings stay, and the tables keep their definition ([section 6](#tables-and-the-reset)). |
| `rusty_air_sdr_mode_flush()` | No | The input ended (the end of a file): report what is held back. |
| `rusty_air_sdr_codec_open(index: i32) -> i32` | For codecs | Starts codec number `index`. Returns 0 when the decoder started. |
| `rusty_air_sdr_codec_decode(coded: i32, len: i32, pcm: i32, max_samples: i32) -> i32` | For codecs | Decodes one coded frame of `len` bytes (at most 4096). Writes signed 16-bit samples at `pcm` and returns their count (at most `max_samples`). Returns 0 for a bad frame. |

### Functions of the host (imports from the module `rusty_air_sdr`)

| Import | Function |
|---|---|
| `log(level: i32, line: i32, len: i32)` | Writes a line to the log of the program. Level: 0 error, 1 warning, 2 information, 3 debug. |
| `status(text: i32, len: i32, locked: i32, snr_db: f32)` | Sets the status line of the receiver, the lock indicator and the SNR. Give NaN when the SNR is not known. |
| `decode_begin(summary: i32, len: i32)` | Starts a decode: one row of the decode table. |
| `decode_field(key: i32, key_len: i32, value: i32, value_len: i32)` | Adds a field to the decode. |
| `decode_position(lat: f64, lon: f64)` | Sets the position of the decode for the map, degrees. |
| `decode_end()` | Reports the decode. |
| `text(channel: i32, channel_len: i32, text: i32, len: i32)` | Adds running text to a text pane. New lines are kept. |
| `audio(samples: i32, count: i32, rate: i32)` | Gives `count` mono `f32` samples (-1 to 1) at `rate` Hz. |
| `table_define(key: i32, key_len: i32, title: i32, title_len: i32, columns: i32, columns_len: i32)` | Makes or replaces a table. `columns`: the column titles with a tab character between them. A table that is made again has no rows. |
| `table_row(key: i32, key_len: i32, cells: i32, cells_len: i32)` | Adds a row at the top of a table. `cells`: the cells with a tab between them. Call `table_define` first: a row for a table that is not defined is dropped, with one warning in the log. |
| `table_clear(key: i32, key_len: i32)` | Removes the rows of a table. |
| `image(key: i32, key_len: i32, title: i32, title_len: i32, width: i32, height: i32, rgba: i32, partial: i32)` | Shows a picture of `width * height` pixels, 4 bytes each (R, G, B, A). A new picture with the same key replaces the old one. |
| `codec_open(id: i32, len: i32) -> i32` | Opens a speech codec of the program by its id (`"ambe2"`, `"imbe"`, or a codec of a plugin). Returns a handle (more than 0), or 0 when the codec is not installed. At most 8 open codecs. |
| `codec_sample_rate(handle: i32) -> i32` | The PCM rate of the codec, Hz. |
| `codec_decode(handle: i32, coded: i32, len: i32, pcm: i32, max_samples: i32) -> i32` | Decodes one frame. Writes signed 16-bit samples at `pcm` and returns their count. |
| `codec_close(handle: i32)` | Closes the codec. |

The same lists are in [`plugins/sdk/c/rusty_air_sdr_plugin.h`](../plugins/sdk/c/rusty_air_sdr_plugin.h) (C) and in
[`plugins/sdk/rust/src/raw.rs`](../plugins/sdk/rust/src/raw.rs) (Rust).

## 6. Write a mode

### In Rust

Use the SDK crate [`plugins/sdk/rust`](../plugins/sdk/rust) (`rusty-air-sdr-plugin-sdk`). It gives `rusty_air_sdr_abi` and
`rusty_air_sdr_alloc`, the trait `Mode`, and safe functions for the host functions.

This is a complete plugin with one mode. Make a new folder `acme-loud` outside this repository, with these three files.

`acme-loud/Cargo.toml`:

```toml
[package]
name = "acme-loud"
version = "0.1.0"
edition = "2024"

[lib]
crate-type = ["cdylib"]

[dependencies]
rusty-air-sdr-plugin-sdk = { git = "https://github.com/ruslanjan/RustyAirSDR", features = ["std"] }

[profile.release]
lto = true
strip = true
panic = "abort"
```

`acme-loud/plugin.toml`:

```toml
abi = 1
id = "acme_loud"
name = "ACME strong signals"
version = "0.1.0"
wasm = "acme_loud.wasm"

[[mode]]
id = "acme_loud"
name = "ACME strong signals"
sample_rate = 48000
bandwidth = 12500

[[mode.param]]
key = "threshold"
label = "Threshold, dBFS"
kind = "float"
default = "-30"
min = -100
max = 0
```

`acme-loud/src/lib.rs`:

```rust
use rusty_air_sdr_plugin_sdk::{Iq, Level, Mode, decode, export_mode, log, status};

struct Loud { threshold_db: f32, on: bool }

impl Mode for Loud {
    fn open(_index: u32, sample_rate: f64) -> Option<Self> {
        log(Level::Info, &format!("started with {sample_rate} samples in one second"));
        Some(Loud { threshold_db: -30.0, on: false })
    }

    fn process(&mut self, iq: &[Iq]) {
        // the mean power of these samples: a carrier of amplitude 1.0 (full scale) has 0 dBFS
        let power = iq.iter().map(|s| s.re * s.re + s.im * s.im).sum::<f32>() / iq.len().max(1) as f32;
        let level_db = 10.0 * power.max(1e-12).log10();
        let on = level_db > self.threshold_db;
        // one decode when the signal comes, not one for each block
        if on && !self.on {
            decode("signal on").field("level_dbfs", &format!("{level_db:.1}")).send();
        }
        self.on = on;
        status(if on { "signal" } else { "no signal" }, on, None);
    }

    fn param(&mut self, key: &str, value: &str) -> bool {
        match (key, value.parse()) {
            ("threshold", Ok(v)) => { self.threshold_db = v; true }
            _ => false,
        }
    }

    fn reset(&mut self) {
        self.on = false;
    }
}

export_mode!(Loud);
```

Build it in the folder `acme-loud`:

```
cargo build --release --target wasm32-unknown-unknown
```

Then install the folder `acme-loud` with Tools > Plugins > "Install from a folder…" and start the program again. The
mode "ACME strong signals" is in the group "Plugins". [Section 11](#11-test-your-plugin) runs it on a recording.

The noise of a radio can be above -30 dBFS, for example with a high gain: the mode then shows "signal" all the time. Set
the threshold higher, or compare the signal with the noise as `example-tone` does.

The functions that report to the program:

| Function of the SDK | What it does |
|---|---|
| `decode(summary: &str) -> Decode` | Starts a decode: one row of the decode table. Then add fields and call `send`. |
| `Decode::field(self, key: &str, value: &str) -> Decode` | Adds a field, at most 32. |
| `Decode::at(self, lat: f64, lon: f64) -> Decode` | Sets the position for the map, degrees. |
| `Decode::send(self)` | Reports the decode. Without it nothing is reported. |
| `status(text: &str, locked: bool, snr_db: Option<f32>)` | Sets the status line, the lock indicator and the SNR. |
| `text(channel: &str, text: &str)` | Adds running text to the text pane `channel`. New lines are kept. |
| `audio(samples: &[f32], rate: u32)` | Gives mono sound, -1 to 1. The mode needs `audio = true` in `plugin.toml`. |
| `table_define(key: &str, title: &str, columns: &str)` | Makes a table. The column titles have a tab (`\t`) between them. |
| `table_row(key: &str, cells: &str)` | Adds a row at the top. The cells have a tab between them. |
| `table_clear(key: &str)` | Removes the rows of a table. |
| `image(key: &str, title: &str, width: u32, height: u32, rgba: &[u8], partial: bool) -> bool` | Shows a picture, 4 bytes for each pixel. `partial`: more of it comes. False: `rgba` does not have the size. |
| `log(level: Level, line: &str)` | Writes a line to the log. `Level` is `Error`, `Warn`, `Info` or `Debug`. |
| `HostCodec::open(id: &str) -> Option<HostCodec>` | Opens a speech codec of the program. `None`: it is not installed. |
| `HostCodec::sample_rate(&self) -> u32` | The rate of its sound, Hz. |
| `HostCodec::decode(&mut self, coded: &[u8], pcm: &mut [i16]) -> usize` | Decodes one frame into `pcm`. Returns the count of samples. |

`cargo doc -p rusty-air-sdr-plugin-sdk --open`, in the folder of your plugin, opens the full description of the SDK with
the traits `Mode` and `SpeechCodec` in the browser.

About the SDK line in `Cargo.toml`:

- Cargo finds the crate by its name, at any place in the repository. The first build downloads the whole repository
  (about 150 MB; it takes about 540 MB on the disk, in the cargo folder). The next builds do not.
- `Cargo.lock` keeps the commit that you got. `cargo update` gets the newest one. To stay at one version, add
  `rev = "<commit>"` to the line, or a release tag, `tag = "<release>"`.
- The feature `std` gives the message of a panic to the user. It needs an SDK newer than 0.2.48. The older SDK does not
  have it: with such a tag or commit, delete `, features = ["std"]`. The plugin works, but without the messages.
- For a plugin in the folder `rusty-air-sdr/plugins` of this repository, write
  `rusty-air-sdr-plugin-sdk = { path = "../sdk/rust" }` and put an empty table `[workspace]` at the end of `Cargo.toml`.
  Without it, cargo says that the plugin believes it is in the workspace of the program.

The Rust standard library is available (`String`, `Vec`, `format!`). There are no files, no clock, no network and no
threads. A panic stops the plugin, and the user sees its message and its place in your code
(see [section 9](#9-limits-and-what-occurs-when-a-plugin-fails)).

A plugin with `#![no_std]` must not have the feature `std`. Set the feature `panic-handler` instead: it gives the panic
handler, which reports the message too. When you have a panic handler of your own, set no feature.

One plugin can have more than one mode: `open` gets the number of the `[[mode]]` table. Make the type an `enum`, or
keep the number in the struct.

### In C

Include [`rusty_air_sdr_plugin.h`](../plugins/sdk/c/rusty_air_sdr_plugin.h) and write the exported functions.
[`plugins/example-c/example_c.c`](../plugins/example-c/example_c.c) is a complete mode in about 40 lines. Its threshold is a
constant (0.001, which is -30 dBFS): to read a number from a setting you need a parser, and there is no C library.

You need clang 11 or later with the linker `wasm-ld`:

| System | How to get it |
|---|---|
| Windows | `winget install LLVM.LLVM`, then add `C:\Program Files\LLVM\bin` to `PATH` |
| Linux (Debian, Ubuntu) | `sudo apt install clang lld` |
| macOS | `brew install llvm lld`, then use `$(brew --prefix llvm)/bin/clang`: the clang of Xcode cannot build WebAssembly |
| Android NDK | Its clang works too: `<ndk>/toolchains/llvm/prebuilt/<system>/bin/clang` |

`wasm-ld --version` must show a version. If not, clang stops with an error about `wasm-ld`. Build in the folder
`rusty-air-sdr/plugins/example-c`:

```
clang --target=wasm32 -O2 -nostdlib -I ../sdk/c -Wl,--no-entry -Wl,--export-dynamic -o example_c.wasm example_c.c
```

The file `example_c.wasm` is then beside `plugin.toml`, and you can install the folder. For a plugin of your own, copy
the header file into your folder and use `-I .`.

`-nostdlib` means that there is no C library: no `malloc`, no `printf`, no `sin`. For a plugin that needs them, link
a C library for WebAssembly that does not need WASI, or write the small parts that you need.

### How the program calls a mode

1. A receiver starts: the program makes a new instance and calls `rusty_air_sdr_mode_open`.
2. It calls `rusty_air_sdr_mode_param` for each setting, then `rusty_air_sdr_mode_tuning`.
3. It calls `rusty_air_sdr_mode_process` again and again with the next samples. After each call it takes what the plugin
   reported.
4. The user tunes to another signal: `rusty_air_sdr_mode_reset`. A setting changes: `rusty_air_sdr_mode_param`.
5. The receiver stops: the instance is deleted. There is no close function.

### Tables and the reset

The program calls the reset at the start of a receiver and each time that the user tunes. `open` does not run again.

- Define your tables in `open`. A reset removes the rows of all tables and keeps their titles and columns, so
  `table_row` continues to work.
- The text panes are different: the text that `text` gave stays in the app after a reset. When the text of a new signal
  must not follow the old one, write a line that separates the two in `reset`.
- A reset also removes the status text and all that the program has not taken yet. Set the first status again in `reset`.
- When the plugin defines tables with other keys after a reset and there are 8 tables already, a new table takes the
  place of the oldest one that the plugin did not define or write since that reset.
- The settings stay. The program does not send them again after a reset.
- After a failure the program starts a new instance: `open` runs, then each setting is sent.

### Voice calls

The Calls tab of the app works for each mode, also for a mode of a plugin. It reads the decodes. The tab comes when the
mode reports its first call.

| Field of the decode | Meaning |
|---|---|
| `source` | Who speaks. |
| `destination` or `talkgroup` | Who is called. `talkgroup` also says that it is a group. |
| `slot` | The time slot, when the signal has more than one. |
| `call_id` | The number of the call in the network, when there is one. |
| `encrypted`, `emergency` | `yes` or `no`. |
| `voice` | `on`: the voice of the call is heard now, and the plugin will report the end. |
| `duration_s` | The length in seconds. This decode ends the call. |
| `kind` | `control` or `data`: the decode names two ends, but it is not a call. |

Report one decode at the start of the call, with `source`, `destination` or `talkgroup`, and `voice` = `on`. Report one
at the end, with the same fields and `duration_s`, and without `voice`. When a decode has none of `source`,
`destination`, `talkgroup` and `call_id`, it does not start a call. A decode with `source` and `destination` only is a
message, not a call: `voice`, `duration_s` or `talkgroup` makes it a call. A call without `voice` = `on` ends when no decode of
it comes for 5 seconds.

A table with the key `quality` and the two columns `Item` and `Value` is not in the Tables tab: the Reception tab shows
it. Its title is the verdict: `decoding well`, `decoding with errors` or `not decoding`.

## 7. Write a speech codec

A codec gets one coded voice frame and gives PCM samples. In Rust:

```rust
use rusty_air_sdr_plugin_sdk::{SpeechCodec, export_codec};

struct MyCodec { /* the state of the decoder */ }

impl SpeechCodec for MyCodec {
    fn open(_index: u32) -> Option<Self> { Some(MyCodec {}) }

    fn decode(&mut self, coded: &[u8], pcm: &mut [i16]) -> usize {
        // decode `coded` into `pcm`, return the count of samples
        0
    }
}

export_codec!(MyCodec);
```

Manifest:

```toml
[[codec]]
id = "acme_voice"
sample_rate = 8000
```

Who uses the codec:

- **A mode of a plugin** (in the same plugin or in another one) opens it with `HostCodec::open("acme_voice")`
  (`codec_open` in C) and decodes frames with it. A mode in the same module can also call the decoder code directly.
- **The built-in voice modes** ask for these ids: `tetra`, `ambe2`, `ambe`, `imbe`, `ysf`, `aeroambe`, `iridium`,
  `tetrapol`. A plugin codec with one of these ids serves those modes. The frame format of each id is in
  [`CODECS.md`](CODECS.md). When a native codec file of the user has the same id, the native file is used.

The program makes a new instance for each call (each voice transmission), so a decoder starts with a clean state.

Tools > Plugins shows the codecs of each plugin. Help > Voice codecs shows the native codec files, and below them the
ids of the codecs that the loaded plugins give.

RustyAirSDR does not include, download or ship a patented speech codec, and this repository does not accept one as
a plugin. The legal note of [`CODECS.md`](CODECS.md) applies to codec plugins too. Broadcast sound (DAB+, TV, DRM, and HD Radio's HDC) is decoded
inside the app and is not a plugin; see [`CODECS.md`](CODECS.md).

## 8. Write a signature

A signature tells Identify how a signal looks. It is data in the manifest; a plugin with signatures only has no
`wasm` file.

```toml
[[signature]]
name = "ACME beacon"
mode = "acme_beacon"          # the id of the mode that decodes it (a plugin mode or a built-in mode); can be absent
family = "Plugins"
modulation = "fsk2"
also = ["gmsk"]
rates = [1200]
bandwidth = [9000, 12500]
deviation = 2400
duty = "bursty"
burst_ms = 60
period_ms = 200
bands = [[433.05, 434.79], [868.0, 870.0]]
note = "2FSK 1200 Bd beacon, one burst each 200 ms"
```

| Field | Contents |
|---|---|
| `name` | Necessary. The name that Identify shows. |
| `mode` | The mode that Identify offers for this signal. |
| `family` | The group of the signal. Default `"Plugins"`. |
| `modulation` | Necessary. The class that the signal usually shows as: `carrier`, `am`, `fm`, `fsk2`, `fsk4`, `gmsk`, `bpsk`, `qpsk`, `pi4dqpsk`, `psk8`, `qam`, `ofdm`, `chirp`, `pulse`. |
| `also` | Other classes that the signal can show as. |
| `rates` | Symbol rates, Bd. For `ofdm`: the useful symbol lengths in seconds. Identify looks for a spectral line at each rate. |
| `bandwidth` | Usual occupied widths (99 %), Hz. For `am`, `fm` and `carrier`: an upper limit, see below. |
| `deviation` | The outer FSK deviation, Hz. |
| `duty` | `"continuous"`, `"bursty"` or `"any"` (default). |
| `burst_ms`, `period_ms` | The usual burst length, and the time from burst start to burst start. |
| `bands` | Frequency ranges in MHz, each `[low, high]`. Empty: all frequencies. |
| `note` | One line that Identify shows with the candidate. |

Identify scores a plugin row with the same rules as its built-in rows. Give only the values that you measured: a
wrong value makes the result worse for this signal and for signals that look almost the same.

### The width of a carrier

A carrier has no width of its own. For `carrier`, `am` and `fm`, `bandwidth` is thus one number, the most that the signal
can have (of a list, the largest one counts). A measured width of up to 1.5 times that number fits.

Identify calls a signal a carrier when it is narrower than about 400 Hz. When one tone goes on and off in bursts of 20 ms
or longer, Identify calls it "carrier, one tone keyed on and off" and gives the width of the tone, about 70 Hz, not the
width of its clicks. Thus `bandwidth = [400]` is right for `example-tone`, and `[50]` would be too small. Set
`duty = "bursty"` for such a signal: a row with `duty = "continuous"` loses points for the keying.

### Read the list "Why"

Select a signal in Identify and open "Why" below a candidate. Each line is one rule with its points:
`width 70 Hz fits (+10 of 10)`, `433.945 MHz is outside its band (-8 of 12)`. The first number is what the row got, the
second is the most that it can get. A rule for a field that you did not give is not in the list.

- The score is the sum of the points divided by the sum of the most points (at least 70). A line with a minus is the field
  to look at: is the value of `plugin.toml` wrong, or did Identify measure the signal badly? A capture of a second or more,
  with only this signal in it, measures best.
- The percentage compares the candidates. Rows that fit equally well share it: the bursts of `example-tone` are also
  what Morse code (CW) looks like, so the two get about 40 % each. That is correct, because nothing in the signal
  separates them. More exact values (`burst_ms`, `period_ms`, `rates`, `bands`) help only when the other row has other ones.
- Identify also runs the mode of the best candidates on the capture. `its decoder read 5 frames from this capture` is
  proof: the row gets 95 % or more. `its decoder read nothing` takes no points away.
- `its receiver reports on this capture, and on its mirror too: no proof`: Identify also plays the capture backwards. A frame
  with a sync word or a checksum is not there any more. A mode that only measures (a level, a burst, a tone) reports
  backwards too, so its decodes say nothing. This line is normal for `example-tone`. To be proof, a mode must report only
  what it has checked.

## 9. Limits, and what occurs when a plugin fails

The program never trusts a plugin. Each limit below is checked by the program.

| Limit | Value |
|---|---|
| Memory of one instance | `memory_mb` of the manifest. `memory.grow` returns -1 above it. |
| Processor time of one `rusty_air_sdr_mode_process` call | 20 000 000 + 20 000 for each sample, in WebAssembly instructions |
| Processor time of one `rusty_air_sdr_codec_decode` call | 100 000 000 instructions |
| Processor time of the start and of `open` | 400 000 000 instructions; other calls 50 000 000 |
| Decodes in one call | 256, each with at most 32 fields |
| Running text in one call | 64 KiB |
| Audio in one call | 2 s |
| Log lines in one call | 20 |
| Tables | 8 |
| Pictures | 4 keys; each at most 4096 pixels wide and high, and at most 4 MiB |
| PCM of one coded frame | 16 000 samples |
| Plugin modes in the program | 64 |

What is above one of these limits for the output (decodes, fields, text, audio, log lines, tables, pictures) is dropped,
and the plugin continues. The log says so one time for each instance; it does not say which limit it was.

These things are cut, and the log does not say so:

- a summary, a value or a table cell at 512 bytes, a key at 64 bytes, a status text at 200 bytes, and the text of one
  `text` call at 4096 bytes;
- a table with more than 24 columns. A table with 2000 rows loses its oldest row when a new one comes.

Text from a plugin is cleaned: control characters become spaces. A status text that starts with `plugin stopped:` gets
the words `the plugin says:` before it, because only the program says that a plugin stopped.

When a plugin does one of these things, the program stops that instance only:

- it uses more processor time than the limit (for example a loop without an end);
- it traps: a memory access out of range, a division by zero, `unreachable`, a Rust panic, a call stack that is too deep;
- it gives the host a pointer or a length that is not in its memory.

Then:

- **A mode** gives no more output. The app shows "Error" with the text `plugin stopped: <reason>` and the button
  "Retry". The radio, the audio and the other receivers continue. When the user pushes "Retry" or tunes again (a reset),
  the program starts a new instance.
- **A codec** gives silence until the end of that call. The next call gets a new decoder.

The reason says what occurred. For a Rust plugin with the feature `std` of the SDK it has the message of the panic, for example
`plugin stopped: it panicked at src/lib.rs:12: index out of bounds`. For other plugins, write a line with `log` and level
0 before you stop: the program puts the last such line in the reason. When the plugin asked for more memory than
`memory_mb`, the reason says that too.

A plugin cannot read or write files, open a network connection, start a program, read the clock, or read the memory
of the program. It gets only the samples and the settings that the program gives to it.

## 10. Version rules

- The manifest gives the interface version (`abi = 1`) and the module gives the same number (`rusty_air_sdr_abi`).
  The program refuses a plugin with another number, with a clear message.
- In version 1, the program can get **more** host functions and **more** optional exports and manifest fields.
  A host function is never removed and its parameters never change. A plugin that was built for version 1 continues to
  work with each later program that has version 1.
- What is added needs a program that has it. A plugin that must run on older programs of version 1 too uses only what
  those had. Newer than 0.2.48: a `default` value without quotation marks, tables that stay after a reset (define them
  again in `reset` for an older program), and the message of a panic in the reason.
- The SDK follows the same rule: a source that was made for an SDK of version 1 also builds with a later one. Thus a new
  function that could stop an old source from building is a feature of the SDK that you set yourself, as `std` is.
- A plugin that imports a function that the program does not have is refused when it is loaded ("did not start").
  This occurs when a new plugin is used with an old program.
- A change that is not compatible gets version 2. The program can then have the two versions at the same time.

## 11. Test your plugin

```
rustyairsdr-cli --list-plugins
```

shows the folders, each loaded plugin with its modes, codecs and signatures, the parts that the program does not use, the
warnings for its `plugin.toml`, and each folder that was refused with the reason.

You need a recording. The option `--test-signal` works only for built-in modes, because a plugin cannot give a test signal.
Record one with the button "Record IQ" of the app, or make one. This Python script writes 5 seconds with a
carrier that is on for the last quarter of each second, 25 kHz above the centre, at -10 dBFS:

```python
import array, cmath, math
rate, offset = 240000, 25000
iq = array.array("f")
for n in range(5 * rate):
    on = n % rate >= rate * 3 // 4
    s = 0.3 * cmath.exp(2j * math.pi * offset * n / rate) if on else 0j
    iq.extend((s.real, s.imag))
with open("recording.cf32", "wb") as f:
    iq.tofile(f)
```

Then:

```
rustyairsdr-cli --mode acme_loud --file recording.cf32 --rate 240000 --center 433920000 --offset 25000
```

runs the mode on the recording and prints one line for each decode, here 5 of them.

| Option | Contents |
|---|---|
| `--rate` | The sample rate of the recording, samples in one second. Necessary, but not when the file name has it (`beacon_433.92MHz_2.4Msps_.cf32`). |
| `--center` | The centre frequency of the recording, Hz. The plugin gets it in `tuning`. |
| `--offset` | The channel of the signal from the centre, Hz. Default 0: the signal is in the centre. |
| `--param key=value` | Sets a setting. Give it again for each setting. |
| `--json` | Prints the decodes, the text and the tables as JSON lines. |

The formats of a recording are `.cu8`, `.cs8`, `.ci16` and `.cf32` (pairs of I and Q), `.wav` with two channels, and
SigMF (`.sigmf-meta`, which has the rate). `--save-audio sound.wav` writes the sound of a mode with `audio = true`.

The exit code is 0 when all went well. It is 1 when the file cannot be read or a plugin stopped, and 2 for a wrong
argument: a setting that the mode refuses stops the run before the first decode.

The log lines of a plugin and the warnings about its calls have the log target `rusty_air_sdr_plugin`. To see them,
set the environment variable `RUST_LOG`:

```
RUST_LOG=rusty_air_sdr_plugin=info rustyairsdr-cli --mode acme_loud --file recording.cf32 --rate 240000 --offset 25000
```

This shows the line that `acme_loud` writes in `open`.

In PowerShell, write `$env:RUST_LOG = "rusty_air_sdr_plugin=info"` first and then the command.

For automatic tests, the host is a library: see [`crates/rusty-air-sdr-plugin/tests/example.rs`](../crates/rusty-air-sdr-plugin/tests/example.rs).
`Plugin::load(folder)` loads a plugin, `plugin.receiver(0)` gives its first mode as a `Receiver`, and
`plugin.decoder(0)` gives its first codec. The tests of the host itself (`cargo test -p rusty-air-sdr-plugin`) build the
example plugin and run it; `tests/hostile.rs` has plugins that hang, trap and send bad pointers.

## 12. The other extension methods

The program has two older methods. They stay, and they are not the plugin system of this document.

| Method | What it is | When to use it |
|---|---|---|
| Native codec files (`rusty-air-sdr-codec-<id>.dll`, `.so`, `.dylib`; the OnAir SDR name `onair-codec-<id>` also works), [`CODECS.md`](CODECS.md) | The same files as the C++ OnAir SDR uses. Each file runs as native code in a helper process of its own. | For the codecs that the build helper makes. A crash or a hang in such a file ends its helper and stops only that codec until the next search; the program goes on. The file is still native code with the rights of the user: it is not in a sandbox, as a plugin is. |
| The mode "Plugins" with an external program ([`modes/plugins`](../modes/plugins/README.md)) | A program in a language of your choice gets the samples as JSON lines on a pipe. | On a desktop computer, for a fast experiment in Python or with an existing native decoder. Not available where the system does not let an app start programs. |

## 13. What plugins cannot do in this version

These items are not in interface version 1. They can come as new optional functions (section 10).

- Show a voice mode in all the places where the app shows a built-in one. The Calls tab works
  ([section 6](#voice-calls)), and the sound of a call can be recorded there. These parts are only for the built-in
  modes: the badge that says if the speech codec is there, Follow calls and the trunking follower, the voice monitor,
  and the voice profile of the sound cleanup. The Calls tab is there after the first call, not from the start. Write
  the necessary codec in the `blurb`, and say in the status when `codec_open` gives 0.
- Transmit, or tune the radio.
- Add a panel or a window to the app.
- Add code to Identify (a frame sync search). Signatures are data only.
- Give a test signal generator for a mode.
- Keep data between runs (no storage).
- Load or change while the program runs: plugins are read at the start.
- There is no plugin store and no download of plugins. The plug-in store of the upstream program used an OnAir
  server and is not ported ([`NOT_PORTED_SERVER_FEATURES.md`](NOT_PORTED_SERVER_FEATURES.md)).

## Licence

The SDK and the examples are GPL-3.0-or-later, as the program is. Write the licence of your plugin in the field
`license` of the manifest.
