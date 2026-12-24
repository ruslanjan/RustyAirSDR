# Example plugin: tone burst finder

This folder is a complete plugin for RustyAirSDR. Use it as the start of your plugin.
The full description of the plugin system is in [`rusty-air-sdr/docs/PLUGINS.md`](../../docs/PLUGINS.md).

| File | Contents |
|---|---|
| `plugin.toml` | The manifest: one mode, one speech codec, one signature |
| `src/lib.rs` | The mode `example_tone` |
| `src/ulaw.rs` | The codec `example_ulaw` (G.711 mu-law) |

## How the mode finds a burst

It compares the power of the channel with the noise. The noise is the mean power between the bursts; during a burst the
estimate does not change. Two rules let it work again when the noise became stronger, for example because the user
changed the gain:

- after a burst, the power that is left is the noise;
- a signal that is longer than 10 seconds (`MAX_BURST` in `src/lib.rs`) is no burst: it is not reported, and its power is
  the new noise. A mode for longer signals needs a larger value.

## Build

```
rustup target add wasm32-unknown-unknown
cargo build --release --target wasm32-unknown-unknown
```

The result is `target/wasm32-unknown-unknown/release/example_tone.wasm`.

## Install

In the app: open Tools > Plugins, push "Install from a folder…", choose this folder and start the program again. The
mode "Example tone bursts" is in the group "Plugins".

By hand:

1. Make the folder `example_tone` in the plugins folder of the program
   (`rustyairsdr-cli --list-plugins` shows the plugins folders).
2. Copy `plugin.toml` and `example_tone.wasm` into that folder.
3. Start the program again.

## Make your own plugin from it

A copy outside this repository needs another SDK line in `Cargo.toml`, because the path `../sdk/rust` is not there:

```toml
rusty-air-sdr-plugin-sdk = { git = "https://github.com/ruslanjan/RustyAirSDR", features = ["std"] }
```

Change the names and the ids too: see "Quick start" in [`PLUGINS.md`](../../docs/PLUGINS.md#2-quick-start).
