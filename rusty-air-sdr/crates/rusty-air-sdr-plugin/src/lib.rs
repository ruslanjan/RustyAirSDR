// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Plugins of RustyAirSDR (`rusty-air-sdr/docs/PLUGINS.md`).
//!
//! A plugin is a folder with a manifest (`plugin.toml`) and, when it has
//! code, one WebAssembly file. A plugin can add:
//! * modes: receivers that get the IQ samples of the channel and report
//!   decodes, text, tables, images and audio ([`WasmReceiver`]);
//! * speech codecs: decoders for coded voice frames ([`WasmDecoder`]);
//! * signatures: rows of the signal identifier (data only, no code).
//!
//! The code of a plugin is not native code: it is a WebAssembly module in
//! a sandbox. On x86-64 and ARM64 a JIT compiler runs it (`wasmtime`), on
//! the other targets an interpreter (`wasmi`); see [`Runtime`]. The same
//! file runs on Windows, Linux, macOS, ARM boards and Android. A plugin
//! cannot read files, use the network or touch the memory of the program,
//! and a plugin that fails or hangs is stopped without harm to the
//! program. This crate has no `unsafe` code.
//!
//! The app and the CLI call [`install_system`] one time at the start,
//! before they use the mode list.

#![forbid(unsafe_code)]

/// The log target of the lines that a plugin writes and of the warnings about its calls,
/// the same for each runtime (`docs/PLUGINS.md`, "Test your plugin").
pub const LOG_TARGET: &str = "rusty_air_sdr_plugin";

pub mod codec;
pub mod manage;
pub mod manifest;
mod known;
pub mod mode;
mod output;
pub mod paths;
mod replace;
mod report;
mod runtime;
mod set;
mod slots;
pub mod state;
mod stops;

pub use codec::WasmDecoder;
pub use manifest::{ABI, Manifest};
pub use mode::{STOPPED, WasmReceiver};
pub use paths::{PluginDir, system_dirs, user_plugin_dir};
pub use runtime::{Code, RUNTIME_ENV, Runtime};
pub use report::{Refused, codec_line, expected_problems, report};
pub use set::{Kind, Plugin, PluginSet, Rejected, Skipped, install_system, installed, read_manifest};
pub use state::State;
pub use stops::{last_stop, stop_count};
