# Example plugin in C

A plugin does not need Rust. This example uses only `sdk/c/rusty_air_sdr_plugin.h` and clang (version 11 or later).
No C library is necessary. The full description is in [`rusty-air-sdr/docs/PLUGINS.md`](../../docs/PLUGINS.md).

Get clang with the linker `wasm-ld`:

- Windows: `winget install LLVM.LLVM`, then add `C:\Program Files\LLVM\bin` to `PATH`.
- Linux (Debian, Ubuntu): `sudo apt install clang lld`.
- macOS: `brew install llvm lld`, then use `$(brew --prefix llvm)/bin/clang`. The clang of Xcode cannot build WebAssembly.
- The clang of the Android NDK works too.

Build in this folder:

```
clang --target=wasm32 -O2 -nostdlib -I ../sdk/c -Wl,--no-entry -Wl,--export-dynamic -o example_c.wasm example_c.c
```

Install: open Tools > Plugins in the app, push "Install from a folder…" and choose this folder. Or copy `plugin.toml` and `example_c.wasm` into a folder `example_c` in the plugins folder, then start the program again.
