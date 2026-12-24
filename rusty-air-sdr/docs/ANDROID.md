# RustyAirSDR on Android

RustyAirSDR for Android is the same Rust program as on the desktop: the same engine, the same modes and the same egui
user interface, in a phone layout. It is not a port of the upstream Android app (Kotlin and Jetpack Compose on the C++
core, `legacy/android/`); that app is the reference for the features only.

State: the app compiles for Android, and CI makes an APK for each pull request. **No person has run the APK on a phone
yet.** The parts that need a phone for a test are in "Not tested yet" below.

![The phone layout: the Spectrum, Radio and More tabs](screenshot-phone.png)

## Install

1. Download `rustyairsdr-<version>-android-arm64.apk` from the [releases](https://github.com/ruslanjan/RustyAirSDR/releases),
   or the `rustyairsdr-android-arm64` artifact of a CI run of the "Rust" workflow.
2. Open the file on the phone and allow the installation.

The APK needs Android 8.0 or later and a 64-bit ARM phone.

An F-Droid build (no drivers that need closed vendor libraries, no update check) is described in [`FDROID.md`](FDROID.md).

## Radios

| Radio | How |
|---|---|
| RTL-SDR on USB | Connect the dongle with a USB OTG adapter. Android asks if RustyAirSDR may open it. On the **Radio** tab, set the source to the RTL-SDR and press Start. If Android shows its dialog at this time, allow access and press Start again. |
| HackRF, Airspy, Airspy HF+, RX888 on USB | The same steps; the source is the radio's driver. |
| `rtl_tcp` | On the **Radio** tab, set the source to rtl_tcp and type the host and the port. The server can be a computer on the network (`rtl_tcp -a 0.0.0.0`) or a driver app on the phone. |
| SpyServer, KiwiSDR, OpenWebRX, HPSDR, TCI | The source is the network radio's driver. |
| IQ recordings | **More > Open IQ file** lists the recordings of the app. For a file from another app or a computer, or from before a reinstall, use **Pick a file on the phone…** there. A SigMF recording is two files: a large one and a very small one with the same time. Hold one, tap the other, then tap Select. |

A dongle takes its power from the phone. If the phone does not find it, use a USB hub with its own power supply.

## The phone layout

The phone layout is on when the app runs on Android, and on the desktop when the window is narrower than 600 points or
lower than 480 points. **View > Phone layout** (Automatic, On, Off) changes this; on the phone, the View menu is on the
**More** tab.

- **Top bar:** Start/Stop, the frequency (tap the upper or the lower half of a digit to step it), the star, the mode, the
  mute button, the volume and the audio clean-up.
- **Tabs at the bottom:** Spectrum, Radio (source, gain, tuner, display), Modes, Decodes, and More (Transmit, Ham, Scan,
  Memory, Settings, the menus).
- **Fingers on the spectrum and the waterfall:**
  - a tap tunes;
  - a drag with one finger moves the view, and at the edge of the band it moves the radio's centre frequency;
  - a pinch zooms, and two fingers move the view;
  - a double tap shows the whole band;
  - a long press opens the menu.
- The `<` and `>` buttons tune one step. `−`, `+` and `All` zoom.

Only the page of the selected tab is drawn, so a phone has less work than a desktop window. **View > Power and system >
Low power** draws the screen 10 times per second.

## Files

The file dialogs of the desktop program do not exist on Android. The app has the file picker of the system for two
tasks: **Open IQ file > Pick a file on the phone…** and **Help > Voice codecs > Import .so or .zip…**. The picked file
(or the two files of a SigMF recording) is copied into the folder `picked` of the app (the older copies are deleted when a new recording is open), because the program reads files by
their path.

For all other tasks the app uses the folder `Download/RustyAirSDR` of the phone, which each file manager and a computer
on USB can open:

- `Recordings`: the IQ and audio recordings, `Recordings/Calls/<date>` (Record each call), `Recordings/Scan` and
  `Recordings/SSB conversations`; `Clips`: the audio clips; `Images`: the pictures of **Data > Images**; `Voice`: the calls of the voice monitor.
- "Save" (exports, pictures, lists) writes into `Download/RustyAirSDR` and shows the path. An earlier file of the same name stays: the
  new one gets `_2`, `_3` and so on.
- **Radio > Open folder** opens the recordings in the file manager. If the phone has none for a folder, the app opens the
  downloads, or copies the path.

Android 11 and later let the app write there without a permission. Android 8 to 10 ask for the storage permission at the
first recording or save, once per start of the app, after a text that says why; **Open folder** and **Open IQ file** ask
for it too. Until it is given, the files go to
`Android/data/io.github.ruslanjan.rustyairsdr/files`. Android 11 and later show an app only the files that it made: the
app does not list files that another app put into the folder, or its own files from before it was installed again (they
stay on the phone, the file manager shows them, and **Pick a file on the phone…** opens them). The notes of the Recording
library (`notes.json`) are closed to the app then too, so it keeps the new ones in `notes_2.json`. The files are not deleted when the app is removed.

At its start the app moves the recordings of older versions, and the files saved without the permission, to the new folder. A line at the bottom of the screen shows
it. The files of one recording move together. A file that cannot be moved (the storage is full) stays in its old place,
a message says so, and the next start tries again. The recordings folder can be changed in **Radio > Recorder…** to
another folder in `Download` or `Documents`; where the app cannot write, it uses the default folder and says so. "Open"
dialogs work for IQ recordings only (the list of **Open IQ file**). Settings, data and logs are in the internal storage
of the app. The log also goes to `logcat` with the tag `RustyAirSDR`.

### When a recording ends by itself

- The samples and the sound go to the file about once per second, and an IQ recording has its `.sigmf-meta` from its
  first second. When Android or a crash ends the app, the recording is good up to that second. Two kinds of recordings
  are in memory until they end, and are lost then: a call of **Record each call**, and an SSB conversation.
- When the user swipes the app away, the app closes all its files first (Android waits at most 4 seconds).
- When the storage is full, or the folder is moved or deleted, the recording stops. A message at the bottom of the screen
  and the Record section say so.
- A `.sigmf-data` file of an older version without `.sigmf-meta` is in the lists of recordings too: the rate and the
  frequency come from its name, the sample format from its first samples. For a "Channel only" recording the rate in the
  name is the one of the radio, so such a file plays at the wrong speed.

## Behind another app

While the app receives, records or transmits, a notification shows the mode and the frequency, and the app runs on when another app
is on the screen or the screen is off (`ReceiverService.java`, a foreground service). Its **Stop** button stops the
recordings, the sweep, the transmission and all receivers. The notification goes 2 seconds after the last work ends. When
nothing runs, the app needs no notification and Android can pause it.

- A transmission that the user started goes on too: a message to its end, a beacon or a contact on Ham > Operate from
  slot to slot until Stop. Push to talk ends when the app leaves the screen.
- Android 13 and later ask if the app may show notifications, at the first start, and again when you left without an
  answer. Without that permission the app runs on too, but
  only Android's own list of active apps shows it.
- If Android pauses the app all the same (some phones do, to save the battery), nothing is recorded in that time. The
  app then says for how many seconds, at the bottom of the screen and in the Record section, and the SigMF file gets a new
  capture with the time at which the recording goes on.
- The service holds a wake lock, so receiving with the screen off uses the battery.
- To swipe the app away ends it, as before.

## Windows

In the phone layout a window (Settings, About, a panel) is a sheet over the page: it has the size of the page, its
content scrolls, and its Close button stays on the screen. A tap on a tab of the tab row closes the sheets. The
Settings sheet has one column and a **Close settings** button.

## Voice codecs and plugins

The app ships no speech codec ([`CODECS.md`](CODECS.md)). On Android there are two ways to add one. The two need a
computer to build the file.

- A plugin (a WebAssembly module, [`PLUGINS.md`](PLUGINS.md)). This is the recommended way: one plugin file runs on
  each system. The plugin folder (`plugin.toml` and the `.wasm` file) must be in
  `Android/data/io.github.ruslanjan.rustyairsdr/files/plugins`. Android 11 and later hide `Android/data` from the file
  managers of the phone, so you need a computer: connect the phone with USB, select "File transfer" on the phone and copy
  the folder. If the computer does not show `Android/data`, use `adb` (USB debugging must be on):

  ```
  adb shell mkdir -p /sdcard/Android/data/io.github.ruslanjan.rustyairsdr/files/plugins
  adb push example_tone /sdcard/Android/data/io.github.ruslanjan.rustyairsdr/files/plugins/
  ```

  Start the app one time before the copy, and again after it. **More > Tools > Plugins** shows the folder, the state of
  each plugin and the reason when one is not used. To delete a plugin that you copied, delete its folder in the same
  way. The app does not look for plugins in
  `Download/RustyAirSDR`.
- Native files, as the upstream Android app accepts them: `libmbe-neo.so` or `libmbe.so` (they give DMR, NXDN, dPMR,
  P25, D-STAR and Yaesu voice), and the plug-ins `rusty-air-sdr-codec-<id>.so`, built for 64-bit ARM Android with the NDK, or
  a `.zip` of them. Push **More > Help > Voice codecs > Import .so or .zip…** and pick the file. A second way: copy
  the files or the zip into `Android/data/io.github.ruslanjan.rustyairsdr/files/codecs` and start the app again. The
  app checks each library (the name, 64-bit ARM, built for Android and not for desktop Linux) and copies the good ones
  read-only into its internal storage, because Android does not load program code from the shared storage. A line at
  the bottom of the screen tells which files were installed and which were refused, with the reason. Other files in a
  zip are ignored.
- The codec set of OnAir SDR for Android (`OnAir-codecs-android-arm64.zip`) imports without change. RustyAirSDR
  installs the eight `rusty-air-sdr-codec-<id>.so` plug-ins, `libmbe-neo.so` and `libmp3lame.so` (MP3 recording) from it. It
  does not load `libfaad.so`, `libfaad_hdc.so`, `libonair_dra.so`, `libfdk-aac.so` and `libcodec2.so`; the import
  names them as "not used".

[`CODECS.md`](CODECS.md), "Build the plug-ins for Android", tells how to build the files on a computer.

**More > Help > Voice codecs** shows the status of each codec.

## Build

Needs: the Android SDK (one platform and one build-tools version), the NDK, a JDK 11 or later, `zip`, and Rust with the Android target.

```sh
rustup target add aarch64-linux-android
export ANDROID_HOME=~/Android/Sdk            # the NDK is found in $ANDROID_HOME/ndk, or set ANDROID_NDK_HOME
rusty-air-sdr/android/build-apk.sh                # -> rusty-air-sdr/android/build/rustyairsdr-<version>.apk
adb install -r rusty-air-sdr/android/build/rustyairsdr-*.apk
```

The script has no Gradle step: `cargo` builds `librustyairsdr_android.so` (`crates/rusty-air-sdr-android`), `javac` and `d8`
build the Java classes (`android/java`: the activity with the file picker, and the service), `aapt2` links the manifest and the resources (`android/`), and `zipalign` and `apksigner`
finish the file. `ABIS="arm64-v8a x86_64"` adds the library for an emulator. `PROFILE=ci` builds faster (no LTO).

### Signing

Without a key, the script signs with a debug key that it makes in `android/build/`. Such an APK installs, but an APK
with another key cannot update it: remove the app first.

For releases, make one key and keep it (a lost key means that no update is possible):

```sh
keytool -genkeypair -keystore rustyairsdr-release.jks -alias rustyairsdr -keyalg RSA -keysize 4096 -validity 10000
```

Then add these repository secrets (Settings > Secrets and variables > Actions). The release workflow uses them:

| Secret | Value |
|---|---|
| `ANDROID_KEYSTORE_BASE64` | `base64 -w0 rustyairsdr-release.jks` |
| `ANDROID_KEYSTORE_PASSWORD` | the store password |
| `ANDROID_KEY_ALIAS` | `rustyairsdr` |
| `ANDROID_KEY_PASSWORD` | the key password (the store password is used if this is empty) |

For a local build, set `ANDROID_KEYSTORE` (the path of the file) and the same three other variables.

## How it works

- `crates/rusty-air-sdr-android` is the library of the APK. Android's `NativeActivity` loads it, and `rusty_air_sdr_app::android_main`
  runs the same window as the desktop program (`eframe` with the `android-native-activity` feature).
- **USB.** An Android app cannot read the USB bus. `rusty_air_sdr_source::usbhost` is the one place that lists and opens USB
  devices. On Android, `rusty-air-sdr-app/src/android/usb.rs` asks `UsbManager` through JNI: the device list, the permission
  dialog, and `openDevice`. The pure-Rust drivers (`nusb`) then run on the file descriptor of the connection. The
  drivers themselves did not change.
- **Without the window.** Behind another app `winit` gives `eframe` no frames. The event loop of `android/service.rs` then
  runs the receivers and the panels 10 times per second. `away.rs` decides when, and starts and ends the service.
- **Folders.** `android_main` points the data, state and temporary folders into the app's internal storage.
- **System bars.** The app leaves the status bar and the navigation bar free (`android::inset_panels`).

## Not tested yet (needs a phone)

- The USB permission dialog and the sample stream of an RTL-SDR through the file descriptor.
- Sound output (cpal uses AAudio).
- The screen keyboard in text fields.
- The size of the system bar insets (the app reads them from the window through JNI).
- Plugins and native codec files from the files folder.
- The file picker (the activity stops while the picker is open, and starts again after it).

## Limits

- On a desktop system each codec plug-in runs in a helper process, so a fault in it stops only that codec. An Android
  app cannot start a program from its data folder, so on Android the plug-ins and mbelib are loaded into the app (as
  in OnAir SDR for Android). A fault in a codec file stops the app.
- "Open" dialogs other than **Open IQ file** give no file on Android.
- When Android destroys the activity, the process of the app ends, and the next start of the app is a new process
  (`MainActivity.onDestroy`): the window loop of the native code runs only once in a process. The native code does
  not keep the activity of the start: the file picker, the USB service and the screen insets use the activity that
  is current at each call (`android/mod.rs`, `APP`).
- One APK for 64-bit ARM. 32-bit ARM is not built.
- All modes are in the library, so the APK is large. Cargo features for groups of modes can make it smaller (see the
  codebase audit).
- The update check and the crash report upload of the upstream Android app are not ported
  (`NOT_PORTED_SERVER_FEATURES.md`).
