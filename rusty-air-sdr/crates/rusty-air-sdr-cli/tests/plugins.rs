// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The exit code tells a script that a plugin failed (docs/PLUGINS.md, section 11).

use std::path::Path;
use std::process::{Command, Output};

/// A plugin with one mode; its `process` has this body.
fn plugin(data: &Path, id: &str, process: &str) {
    let dir = data.join("plugins").join(id);
    std::fs::create_dir_all(&dir).unwrap();
    let toml = format!(
        "abi = 1\nid = \"{id}\"\nwasm = \"p.wasm\"\n[[mode]]\nid = \"{id}\"\nsample_rate = 48000\n[[mode.param]]\nkey = \"level\"\nkind = \"int\"\ndefault = \"3\"\nmin = 1\nmax = 9\n"
    );
    std::fs::write(dir.join("plugin.toml"), toml).unwrap();
    let wasm = wat::parse_str(format!(
        r#"(module (memory (export "memory") 2)
        (global $top (mut i32) (i32.const 4096))
        (func (export "rusty_air_sdr_abi") (result i32) (i32.const 1))
        (func (export "rusty_air_sdr_alloc") (param $n i32) (result i32) (local $p i32)
          (local.set $p (global.get $top)) (global.set $top (i32.add (global.get $top) (local.get $n))) (local.get $p))
        (func (export "rusty_air_sdr_mode_open") (param i32 f64) (result i32) (i32.const 0))
        (func (export "rusty_air_sdr_mode_param") (param i32 i32 i32 i32) (result i32)
          (i32.eq (i32.load8_u (local.get 2)) (i32.const 55)))
        (func (export "rusty_air_sdr_mode_process") (param i32 i32) {process}))"#
    ));
    std::fs::write(dir.join("p.wasm"), wasm.unwrap()).unwrap();
}

#[test]
fn the_exit_code_says_that_a_plugin_stopped_or_refused_a_setting() {
    let data = std::env::temp_dir().join(format!("rusty-air-sdr-cli-plugins-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    plugin(&data, "acme_ok", "");
    plugin(&data, "acme_bad", "unreachable");
    let file = data.join("x.cf32");
    std::fs::write(&file, vec![0u8; 8 * 48_000]).unwrap();
    let run = |mode: &str, param: &str| -> (Option<i32>, String) {
        let o: Output = Command::new(env!("CARGO_BIN_EXE_rustyairsdr-cli"))
            .env("RUSTYAIRSDR_DATA_DIR", &data)
            .args(["--mode", mode, "--rate", "48000", "--param", param, "--file"])
            .arg(&file)
            .output()
            .unwrap();
        (o.status.code(), String::from_utf8_lossy(&o.stderr).into_owned())
    };
    let (code, err) = run("acme_ok", "level=5");
    assert_eq!(code, Some(0), "{err}");
    let (code, err) = run("acme_bad", "level=5");
    assert!(code == Some(1) && err.contains("a plugin failed: mode acme_bad stopped: "), "{code:?} {err}");
    // not in the limits, refused by the plugin itself, not a setting: nothing is decoded
    for param in ["level=12", "level=7", "lable=5"] {
        let (code, err) = run("acme_ok", param);
        assert!(code == Some(2) && err.contains(&format!("--param {param} is refused")) && !err.contains("of signal"), "{code:?} {err}");
    }
    let _ = std::fs::remove_dir_all(data);
}
