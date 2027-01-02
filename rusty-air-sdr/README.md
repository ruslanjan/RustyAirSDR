# RustyAirSDR: the Rust port (rusty-air-sdr)

<img src="assets/logo-256.png" width="96" alt="The logo of RustyAirSDR">

The code of RustyAirSDR, a separate Rust fork of OnAir SDR. Bug reports: https://github.com/ruslanjan/RustyAirSDR/issues.
Discord: https://discord.gg/yHdza54BAj.

A Rust port of OnAir: radio or file in, spectrum, waterfall, decodes and sound out.
**The port is experimental.** Most modes are proven only with the test signals of the program itself, not with real
signals or independent test vectors, and no mode is assessed as equal to its C++ mode:
[PORT_STATUS.md](PORT_STATUS.md) gives the evidence level of every mode and [../REAL_WORLD_CHECKLIST.md](../REAL_WORLD_CHECKLIST.md)
what is not checked yet.

The code is in two Cargo workspaces: the program in this folder (`crates/`, `modes/`), and the protocol crates in
[`../rust/`](../rust/) (`rust/rusty_air_sdr_*`: AIS, ADS-B, ACARS, pager, AX.25, DMR, P25, TETRA ...), which the modes use as path
dependencies. Each has its own tests (see "Check"). The design decisions of the first slice are in [PLAN.md](PLAN.md).
The C++ app is in [`../legacy/`](../legacy/README.md) and is not built: a path such as `core/src/x.cpp` in the docs and comments
of this folder means `legacy/core/src/x.cpp`.

![The DMR test signal: spectrum, waterfall and the call list](docs/screenshot-dmr.png)

[Local services](docs/complexity/services.md) explains how to run the optional analysis and release processes.
The [algorithm review](docs/complexity/README.md) maps time and memory costs, coverage and deployment tradeoffs.

## Build and run

Rust 1.95 or later. On Linux you also need the ALSA, xkbcommon and GL development packages (`libasound2-dev libxkbcommon-dev libgl-dev` on Debian / Ubuntu).

```
cargo run --release -p rusty-air-sdr-app                      # the window (binary `rustyairsdr`)
cargo run --release -p rusty-air-sdr-cli -- --list-modes
cargo run --release -p rusty-air-sdr-cli -- --mode ais --test-signal --duration 10 --json
cargo run --release -p rusty-air-sdr-cli -- --mode <id> --file rec.cu8 --rate 2.4e6 --param key=value --save-images out/
cargo run --release -p rusty-air-sdr-cli -- --mode adsb --file rec.cu8 --rate 2400000
cargo run --release -p rusty-air-sdr-cli -- --mode fm --file rec.cu8 --rate 2400000 --offset 500000
cargo run --release -p rusty-air-sdr-cli -- --list-rtl
cargo run --release -p rusty-air-sdr-cli -- --mode fm --rtl-usb 0 --center 100e6 --duration 30
```

The default build has all modes. For a single-board computer there is a small build with 14 modes (FM, NFM, AM, SSB, ADS-B, AIS, APRS, POCSAG, ACARS, DMR, P25, TETRA),
and you can select the mode groups that you want. The releases have `-lite` archives for Linux, also for 32-bit ARM (armv7). See [docs/BUILD_FEATURES.md](docs/BUILD_FEATURES.md).

```
cargo build --profile small --no-default-features --features lite -p rusty-air-sdr-cli   # the programs are in target/small/
```

Sources: built-in test signal of each mode, IQ files (`.cu8 .cs8 .cs16/.ci16 .cu16 .cf32/.fc32`, two-channel WAV, SigMF), rtl_tcp and an RTL-SDR on USB (own driver, no librtlsdr; Windows: install WinUSB with Zadig).

## Tuning by ear and by sight

For amateur voice, start with **LSB** on 40 or 80 m, or **USB** on 20 m. In the mode settings choose **Voice** and **Normal**. Put the red line just to the right of an LSB signal or just to the left of a USB signal. Use **−10 Hz** and **+10 Hz** until the voice sounds natural. **Narrow** helps with nearby interference. **Wide** lets through more of the voice.

* Choose **Spectrum → Clean spectrum** (on a phone, **Display → Clean spectrum**) for a steadier trace and a fast blue waterfall. It sets automatic levels and FFT size, averages the trace over 0.15 s and resets waterfall settings. On a desktop at 912 kS/s or above, Automatic uses 65,536 bins. Low power uses 8,192.
* **Spectrum → Use middle 80%** shows up to 80% of a live radio’s bandwidth inside its usable filter edges. For example, at 912 kS/s an Airspy HF+ can report a clean span of 725.04 kHz. The centre arrow can sit slightly off centre, especially with **Tune beside**. **Clean spectrum** turns this setting on for Airspy. It stays on across restarts and applies to other live radios too. **Full view** (on a phone, **All**) zooms back out inside these limits. Clear **Use middle 80%** to see the edges again. IQ files keep their full range available.
* **Zoom to filter** brings the channel into view. Drag the handles on the spectrum to match the signal. Voice sidebands have independent low and high cuts. AM and FM move both edges together. CW and Simplex FM use preset widths.
* Drag the frequency scale, or drag the spectrum or waterfall with the right or middle mouse button, to pan through the capture. On a phone, drag with one finger. At the edge, continuing to drag moves a live radio to new frequencies. A recording stops there. The waterfall keeps the captured band in memory, so you can pan back to a short transmission even after it ends.
* When you pan while zoomed in, the picture moves through samples already in memory. Near the edge the radio moves in larger steps, leaving room to scroll in either direction. The step depends on zoom, drag speed and the space needed to keep your channel audible. Releasing the mouse leaves the radio where it is if the view already fits. At full width, small movements are combined for up to 80 ms.
* If your station leaves the screen, select **Show channel** to return to it at the same zoom. You keep listening to the station until it reaches the edge of the radio's band.
* During a drag the spectrum can use shorter FFTs for quicker updates. At 912 kS/s these previews use 8,192 samples (about 9 ms). Full resolution returns automatically. If you outrun the radio, the dial keeps moving and the trace stays within the samples received.
* While zoomed in, older waterfall rows follow the spectrum as far as their recorded frequencies allow. Each row stops scrolling at its own edge. At full width, retuning leaves older rows in place, even when **Tune beside** changes sides. Hover over an older signal to see its original frequency, or click or tap it to tune there.
* To record while panning, choose **Auto** under **Record IQ** and turn on **SigMF** to save the tuning changes. On a desktop with an Airspy HF+ at 912 kS/s, Auto saves 32-bit floating-point IQ. Forcing an 8-bit format can lose weak signals.
* **Band plan** shows the typical uses of each range above the spectrum. Click or tap it for details. Choose your region or import a plan under **Data → Band plans**. The wavelength below the tuned frequency is calculated in free space. The band name is approximate, so 7.100 MHz shows 42.22 m in the 40 m band.
* **Memory** keeps frequencies and modes. Click the star to save a new memory, or mark an existing one as a favourite. With **Labels** on, click a gold name on the spectrum to recall it and stop following calls. Closely spaced memories share a list.
* **Follow calls** starts **Whole span**. In USB, LSB, AM, narrow FM and Simplex FM, the receiver listens for activity across the capture and waits through short pauses before moving. Noise and data can trigger it. Sideband frequencies are estimates and may need fine tuning. Switch it off to stay on one channel.

When you stop reception, change radios or close the app, RustyAirSDR asks the driver to turn off antenna power (bias tee) and the RF amplifier before releasing the radio. Restarting reception on the same radio restores your choices. If a device disconnects or the driver fails, the app cannot confirm that power is off.

## Share live receiver audio

1. Open **Network → Audio stream**. On a phone, open **More** first.
2. Choose a local port (default **8877**). Select **Generate password** or enter at least 12 characters, then select **Start sharing**.
3. Start reception. **Open player** opens the listen-only page on this computer. Select **Copy password**, enter it in the browser and press **Play stream**. The full-screen button shows the audio visualizer by itself. Click or tap to leave full screen.
4. Select **Mute this device only** to silence local playback. The top-bar mute controls the same setting. Each browser has its own volume control.

The player listens only on `127.0.0.1`. It streams mono audio over WebSocket and has no tuning controls. It shares up to four audio slots with the remote API, which can stay off. The port is remembered. Sharing and the password are cleared when the app closes.

For a temporary [Cloudflare Quick Tunnel](https://developers.cloudflare.com/tunnel/get-started/quick-tunnels/), **Copy tunnel command** puts the command for your chosen port on the clipboard. Run it yourself on the same computer. With the default port, use

```sh
cloudflared tunnel --url http://127.0.0.1:8877
```

Share the printed HTTPS link and send the password separately. Use **Stop sharing** to disconnect listeners and close the local port. Press Ctrl+C in the terminal to end the tunnel.

## Finding digital voice calls

1. While receiving, click **Identify all** to check up to 12 strong signals in one capture. The app tries up to eight matching decoders per signal. Look for a frame count. A short burst can look like FM or fall between captures. Use **Identify tuned** for a weak signal, or **Wide search → Monitor continuously** to watch for new ones.
2. Once you know the mode is **NXDN**, choose it and turn on **Follow calls**. This starts **Whole span** and looks for clear voice across the captured frequencies. A site announcement alone leaves the dial where it is.
3. For a trunked system, check **Decodes** for a voice assignment (`VCALL_ASSGN`) or a site with `control_carrier=true`. The receiver can find that control channel within the span and follow its grants. **Scan → Trunking follower** shows the calls and channel numbers. If a grant gives only a number, the receiver may need to hear the matching voice channel before it can follow a later grant. To follow grants on the tuned channel only, turn off **Whole span**.
4. In **Calls**, use **Play** to hear a finished call while its audio is still buffered. **Stop** returns to live sound. Use **Save** to keep the audio on disk. A call heard only as metadata has no audio to replay. NXDN speech needs the [AMBE+2 codec](docs/CODECS.md).

## Android and small screens

The same program runs on Android, with a phone layout (tabs at the bottom, touch gestures on the spectrum) and USB radios
through the USB service of Android. A narrow window on the desktop gets the same layout. Build:
`rusty-air-sdr/android/build-apk.sh`. See [docs/ANDROID.md](docs/ANDROID.md).

## Modes

The first modes of the port, as an example of the layers (all modes: [PORT_STATUS.md](PORT_STATUS.md)):

| Mode | Receiver | Protocol layer |
|---|---|---|
| FM broadcast | stereo, pilot PLL, de-emphasis, RDS PI / PS / RT | own |
| NFM, AM, USB, LSB | noise squelch, AGC, 300-3000 Hz audio | own |
| AIS | two channels, GMSK burst decoder with MLSE fallback | `rust/rusty_air_sdr_proto` |
| APRS | AFSK 1200 with a bank of slicers | `rust/rusty_air_sdr_ax25` |
| ADS-B | 2 MS/s, 4 MS/s interpolated slicer, CPR tracker | `rust/rusty_air_sdr_adsb` |
| POCSAG | 512 / 1200 / 2400 Bd, both polarities, BCH | `rust/rusty_air_sdr_pager` |
| ACARS | AM-MSK 2400 Bd, strict CRC repair | `rust/rusty_air_sdr_acars` |

Each mode has a test-signal generator and tests that send it through the receiver with noise, frequency and clock offsets.
That test shows that a mode runs; it does not show that the mode reads its standard correctly (the receiver and the generator can share a mistake).
[PORT_STATUS.md](PORT_STATUS.md) lists all modes of the C++ app, which are ported and how far each is proven (`python3 tools/port_status.py` writes it).

Digital voice (TETRA, DMR, P25, NXDN, dPMR, D-STAR, Yaesu Fusion) plays through the speech codec plug-ins that you build yourself,
the same files as the C++ app uses. OnAir ships no patented codec: see [docs/CODECS.md](docs/CODECS.md).
Plugins add modes, speech codecs and signals for Identify without a new build: see [docs/PLUGINS.md](docs/PLUGINS.md).

## Adding a mode

Modes are found through a registry (`crates/rusty-air-sdr-modes/src/registry.rs`); the engine, the CLI and the app never match on a mode.
A mode is identified by `ModeId("dmr")`, a short stable key, and described by a `ModeInfo` (name, group, rates, bandwidth, audio, search words).

1. Make one folder `crates/rusty-air-sdr-modes/src/<module>/` with `mod.rs`. In it, the receiver (`impl Receiver`, its `mode()` returns the id) and,
   if possible, a generator, and
   `pub const MODES: &[ModeDef] = &[ModeDef { info: ModeInfo { id: ModeId("dmr"), group: "Two-way Radio", .. }, receiver: || Box::new(DmrRx::new()), generator: Some(|| Box::new(DmrGen::new())) }];`.
   `group` is one of `rusty_air_sdr_core::GROUPS` (the headings of `../MODES.md`).
2. Receivers report decodes, audio, images (`ImageOut`, latest per key), running text (`TextOut`) and tables (`TableOut`) through `RxOutput`;
   their own settings through `params()` / `set_param()`; `set_tuning()` gives the absolute frequency.
3. The integrator adds `pub mod <module>;` to `crates/rusty-air-sdr-modes/src/lib.rs` and `crate::<module>::MODES,` to `MODULES` in `registry.rs`.
   The registry tests then check the id is unique, the info is sane, and the generator's output goes through the receiver without a panic.
`crates/rusty-air-sdr-cli/tests/e2e_file.rs` writes each test signal into a 2.4 MS/s cu8 file at an offset and decodes it through the whole engine.

## Platform (not modes)

The plan for the rest of the app (radio drivers, store, scanner, map, network, tools, ham, transmit) is in
[docs/PLATFORM_PLAN.md](docs/PLATFORM_PLAN.md); the rules for a package agent are in [docs/PLATFORM_AGENT_BRIEF.md](docs/PLATFORM_AGENT_BRIEF.md).
The shared hooks: `Receiver::flush`, `RxOutput::retune`, `Station` (File > Station), `SourceKind::Device` (`rusty-air-sdr-sdr`), the `Sink` trait,
engine taps (`rusty_air_sdr_engine::tap`) and the decode injector, and the platform panel registry (`crates/rusty-air-sdr-app/src/panels/`).

## Check

```
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --profile ci           # the program: crates/ and modes/ (the profile that CI uses)
(cd ../rust && cargo test --workspace)        # the protocol crates: a workspace of their own
```

`cargo test --workspace` in this folder builds the protocol crates of `../rust/` but does not run their tests: run both
commands. CI runs both on Linux, Windows and macOS and writes the count of tests of each to the summary of the run
(`../tools/test_summary.sh`), so no count is written here to go out of date. On 2026-12-10 the sources had about 3,400
test functions in this folder and about 240 in `../rust/`.

Do not run `cargo fmt --all` here: it also formats the path dependencies in `../rust`. Run `cargo fmt` in each crate folder.

A code file has at most 512 lines (count with `wc -l`). When a file gets longer, move code into submodules (`foo.rs` becomes
`foo/mod.rs` and parts such as `foo/parser.rs`, `foo/tests.rs`) and keep the public paths with `pub use`.
`python3 tools/check_line_limit.py` lists the code files in all folders of the repository (`rusty-air-sdr/`, `rust/`, `tools/` ...; not `legacy/`) that are too long and exits 1 if it finds one.

## Licence

GPL-3.0-or-later, with the attribution term of [ADDITIONAL-TERMS.md](../ADDITIONAL-TERMS.md). The About screen and the top bar show:
"Based on OnAir by Kristijonas Adomaitis - https://on-air.dev". The About screen also shows the credit for the OnAir contributors
(`rusty_air_sdr_core::CONTRIBUTORS_CREDIT`). The links of the fork (project, issues, releases) are `rusty_air_sdr_core::FORK_URL`, `ISSUES_URL` and
`RELEASES_URL`; use them for new links. Do not add links to the upstream servers.
