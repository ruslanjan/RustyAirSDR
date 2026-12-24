// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! What the user is told about a plugin that is not used, is used in part only, or stopped: each message
//! is one line and says what to do.

mod common;

use common::{TempDir, codec_manifest, mode_manifest, wat_module, wat_plugin};
use rusty_air_sdr_core::{Complex32, Receiver, RxOutput};
use rusty_air_sdr_plugin::manage::install;
use rusty_air_sdr_plugin::{Kind, Plugin, PluginDir, PluginSet, report};
use std::path::Path;

fn load(dir: &Path) -> PluginSet {
    PluginSet::load(vec![PluginDir { path: dir.to_path_buf(), source: "test" }])
}

fn ok_wasm() -> Vec<u8> {
    wat_plugin(r#"(func (export "rusty_air_sdr_mode_process") (param i32 i32))"#)
}

#[test]
fn a_mode_that_the_mode_list_refused_is_a_problem_of_its_plugin() {
    let t = TempDir::new("refused");
    let ok = ok_wasm();
    t.plugin("a", &mode_manifest("alpha").replace("[[mode]]\nid = \"alpha\"", "[[mode]]\nid = \"dmr\""), Some(&ok));
    t.plugin("b", &mode_manifest("beta"), Some(&ok));
    t.plugin("c", "abi = 1\nid = \"gamma\"\n[[modes]]\nid = \"x\"\n", None);
    let set = load(&t.0);
    assert_eq!(set.plugins.len(), 3);
    let refused = [("dmr".to_owned(), "the program has a mode with this id".to_owned())];
    let of = |n: usize| (set.problems(&set.plugins[n], &refused), set.adds_nothing(&set.plugins[n], &refused));
    assert_eq!(of(0), (vec!["The mode \"dmr\" is not used: the program has a mode with this id.".to_owned()], true));
    assert_eq!(of(1), (vec![], false));
    let (problems, nothing) = of(2);
    assert!(nothing && problems[0].contains("no [[mode]]") && problems[1].contains("\"modes\" is not known"), "{problems:?}");
    let text = report(&set, &refused);
    assert!(text.contains("alpha  - alpha") && text.contains("it adds nothing\n    warning: The mode \"dmr\""), "{text}");
    assert!(!text.contains("modes: dmr") && text.contains("modes: beta"), "{text}");
}

#[test]
fn a_codec_that_an_earlier_plugin_has_is_a_problem() {
    let t = TempDir::new("codec-twice");
    let wasm = wat_plugin(
        r#"(func (export "rusty_air_sdr_codec_open") (param i32) (result i32) (i32.const 0))
           (func (export "rusty_air_sdr_codec_decode") (param i32 i32 i32 i32) (result i32) (i32.const 0))"#,
    );
    t.plugin("a", &codec_manifest("one"), Some(&wasm));
    t.plugin("b", &codec_manifest("two").replace("[[codec]]\nid = \"two\"", "[[codec]]\nid = \"one\""), Some(&wasm));
    let set = load(&t.0);
    assert!(set.problems(&set.plugins[0], &[]).is_empty());
    assert_eq!(set.problems(&set.plugins[1], &[]), ["The codec \"one\" is not used: the plugin one has it too."]);
    assert!(set.adds_nothing(&set.plugins[1], &[]));
}

/// A developer builds again and installs the same version: that is another plugin than the loaded one.
#[test]
fn a_changed_plugin_is_seen_also_with_the_same_version() {
    let (src, user) = (TempDir::new("changed-src"), TempDir::new("changed"));
    let dir = src.plugin("p", &mode_manifest("alpha"), Some(&ok_wasm()));
    let broken = src.plugin("q", &mode_manifest("beta"), Some(&ok_wasm()));
    std::fs::create_dir_all(user.0.join("beta")).unwrap();
    std::fs::write(user.0.join("beta/plugin.toml"), "abi = 1\n").unwrap();
    install(&dir, &user.0).unwrap();
    let set = load(&user.0);
    assert!(!set.plugins[0].changed() && !set.rejected[0].changed());
    // the same files again: no change
    install(&dir, &user.0).unwrap();
    assert!(!set.plugins[0].changed());
    std::fs::write(dir.join("p.wasm"), wat_plugin(r#"(func (export "rusty_air_sdr_mode_process") (param i32 i32) (nop))"#)).unwrap();
    install(&dir, &user.0).unwrap();
    assert!(set.plugins[0].changed());
    install(&broken, &user.0).unwrap();
    assert!(set.rejected[0].changed(), "a refused plugin was repaired");
}

#[test]
fn a_plugin_at_a_wrong_place_is_reported_with_what_to_do() {
    let t = TempDir::new("places");
    std::fs::write(t.0.join("plugin.toml"), "abi = 1\nid = \"x\"\n").unwrap();
    t.plugin("zip/deep", &mode_manifest("deep"), Some(&ok_wasm()));
    for d in ["notes", ".hidden", ".alpha.part"] {
        std::fs::create_dir_all(t.0.join(d)).unwrap();
    }
    let set = load(&t.0);
    let r: Vec<_> = set.rejected.iter().map(|r| (r.dir.file_name().unwrap().to_str().unwrap(), r.kind)).collect();
    assert_eq!(r, [("plugin.toml", Kind::Misplaced), ("notes", Kind::NoPlugin), ("zip", Kind::Misplaced)]);
    assert!(set.rejected[0].why.contains("Make a folder for the plugin"));
    assert!(set.rejected[2].why.contains("one folder too deep. Move the folder"), "{}", set.rejected[2].why);
    let text = report(&set, &[]);
    assert!(text.contains("  note: ") && !text.contains("hidden") && !text.contains(".part"), "{text}");
}

fn each_message_says_what_to_do() {
    let t = TempDir::new("messages");
    let why = |manifest: &str, wasm: Option<&[u8]>| {
        t.plugin("p", manifest, wasm);
        let why = load(&t.0).rejected[0].why.clone();
        assert!(!why.contains('\n') && why.len() < 1000, "{why}");
        why
    };
    let has = |why: String, parts: &[&str]| parts.iter().for_each(|p| assert!(why.contains(p), "{p:?} in {why}"));
    has(why("id = \"p\"\n", None), &["abi is missing", "Write the line abi = 1"]);
    has(why("abi = 7\nid = \"p\"\n", None), &["abi = 7", "newer version of the program"]);
    has(why("abi = 1\nid = \n", None), &["plugin.toml, line 2: "]);
    let m = mode_manifest("p");
    has(why(&format!("{m}group = \"Radio\"\n"), None), &["group \"Radio\"", "Use one of: ", "Two-way Radio", "Plugins"]);
    let param = "[[mode.param]]\nkey = \"k\"\nkind = \"int\"\ndefault = 20\nmin = 1\nmax = 9\n";
    has(why(&format!("{m}{param}"), None), &["default: \"20\"", "from 1 to 9"]);
    has(why(&m, Some(b"<html>\n<body>\n")), &["not a WebAssembly module", "Build the plugin again"]);
    has(why(&m, Some(b"\0asm\x0d\0\x01\0")), &["component", "wasm32-unknown-unknown"]);
    has(why(&m, Some(b"\0asm\x01\0\0\0\xff\xff\xff")), &["not valid"]);
    let wasi = wat_module(r#"(import "wasi_snapshot_preview1" "fd_write" (func (param i32 i32 i32 i32) (result i32)))"#);
    has(why(&m, Some(&wasi)), &["did not start", "WASI function fd_write", "wasm32-unknown-unknown"]);
    let foreign = wat_module(r#"(import "env" "system" (func (param i32)))"#);
    has(why(&m, Some(&foreign)), &["the function system (import module env)"]);
    let newer = wat_module(r#"(import "rusty_air_sdr" "sing" (func (param i32)))"#);
    has(why(&m, Some(&newer)), &["did not start", "sing"]);
}

/// The reason after the first sample, of a plugin with this code.
fn stop_reason(manifest: &str, wasm: &[u8]) -> String {
    let t = TempDir::new("reason");
    let p = Plugin::load(&t.plugin("p", manifest, Some(wasm))).unwrap();
    let mut rx = p.receiver(0).unwrap();
    rx.process(&[Complex32::new(1.0, 0.0); 16], &mut RxOutput::default());
    rx.error().to_owned()
}

fn the_last_error_line_and_the_memory_limit_are_in_the_reason() {
    let module = |body: &str| {
        wat_module(&format!(
            r#"(import "rusty_air_sdr" "log" (func $log (param i32 i32 i32)))
               (memory (export "memory") 2) (data (i32.const 16) "no table")
               (func (export "rusty_air_sdr_abi") (result i32) (i32.const 1))
               (func (export "rusty_air_sdr_alloc") (param i32) (result i32) (i32.const 4096))
               (func (export "rusty_air_sdr_mode_open") (param i32 f64) (result i32) (i32.const 0))
               (func (export "rusty_air_sdr_mode_process") (param i32 i32) {body})"#
        ))
    };
    let m = mode_manifest("p");
    let say = "(call $log (i32.const LEVEL) (i32.const 16) (i32.const 8))";
    let why = stop_reason(&m, &module(&format!("{} (unreachable)", say.replace("LEVEL", "0"))));
    assert!(why.contains("trap") && why.ends_with("Its last error message: no table"), "{why}");
    let why = stop_reason(&m, &module(&format!("{} (unreachable)", say.replace("LEVEL", "1"))));
    assert!(!why.contains("no table"), "only an error is the reason: {why}");
    let grow = "(drop (memory.grow (i32.const 100))) (unreachable)";
    let limit = "reached its limit of 4 MB (memory_mb";
    let why = stop_reason(&m.replace("wasm =", "memory_mb = 4\nwasm ="), &module(grow));
    assert!(why.contains(limit), "{why}");
    let why = stop_reason(&m, &module(grow));
    assert!(!why.contains("limit"), "32 MB is enough: {why}");
}

const LIB: &str = "use rusty_air_sdr_plugin_sdk::{Iq, Mode, export_mode};
struct P;
impl Mode for P {
    fn open(_: u32, _: f64) -> Option<Self> { Some(P) }
    fn process(&mut self, iq: &[Iq]) {
        assert!(iq.len() > 100, \"only {} samples\", iq.len());
    }
}
export_mode!(P);
";

/// The SDK gives the message of a Rust panic to the program, with the standard library and without it. A source
/// that was made before the feature `std` builds as it is, also one with a panic handler of its own.
fn a_rust_panic_gives_its_message() {
    let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/sdk/rust");
    let own = "#![no_std]\n#[panic_handler] fn stop(_: &core::panic::PanicInfo<'_>) -> ! { core::arch::wasm32::unreachable() }\n";
    for (features, head, message) in [
        (", features = ['std']", "", true),
        (", features = ['panic-handler']", "#![no_std]\n", true),
        ("", "", false),
        ("", own, false),
    ] {
        let t = TempDir::new("panic");
        std::fs::create_dir_all(t.0.join("src")).unwrap();
        let cargo = format!(
            "[package]\nname = 'p'\nversion = '0.1.0'\nedition = '2024'\n[lib]\ncrate-type = ['cdylib']\n[dependencies]\n\
             rusty-air-sdr-plugin-sdk = {{ path = '{}'{features} }}\n[profile.release]\npanic = 'abort'\n[workspace]\n",
            sdk.display()
        );
        std::fs::write(t.0.join("Cargo.toml"), cargo).unwrap();
        std::fs::write(t.0.join("src/lib.rs"), format!("{head}{LIB}")).unwrap();
        if !common::build_wasm(&t.0, &t.0.join("target")) {
            return;
        }
        let wasm = std::fs::read(t.0.join("target/wasm32-unknown-unknown/release/p.wasm")).unwrap();
        if !message {
            assert!(stop_reason(&mode_manifest("p"), &wasm).starts_with("it stopped with a trap"), "{head}");
            continue;
        }
        let line = if head.is_empty() { 6 } else { 7 };
        let place = Path::new("src").join("lib.rs");
        let want = format!("it panicked at {}:{line}: only 16 samples", place.display());
        assert_eq!(stop_reason(&mode_manifest("p"), &wasm), want, "{features}");
    }
}

on_each_runtime!(
    each_message_says_what_to_do
    the_last_error_line_and_the_memory_limit_are_in_the_reason
    a_rust_panic_gives_its_message
);

#[test]
fn a_name_that_another_plugin_has_names_that_plugin() {
    let t = TempDir::new("same-name");
    let ok = ok_wasm();
    let named = |id: &str| format!("{}name = \"My beacon\"\n", mode_manifest(id));
    let first = t.plugin("a", &named("alpha"), Some(&ok));
    t.plugin("b", &named("beta"), Some(&ok));
    let set = load(&t.0);
    let refused = [("beta".to_owned(), "a plugin has a mode with the name \"My beacon\"".to_owned())];
    assert_eq!(set.problems(&set.plugins[0], &refused), [""; 0]);
    let text = "The mode \"beta\" is not used: the plugin alpha has a mode with the name \"My beacon\". Give it another name in plugin.toml.";
    assert_eq!(set.problems(&set.plugins[1], &refused), [text]);

    // the same is known before the start, from the manifest
    let coming = |text: &str, built_in: Option<&str>| {
        let m = rusty_air_sdr_plugin::manifest::parse(text).unwrap();
        rusty_air_sdr_plugin::expected_problems(&m, Some(&set), |id, _| (Some(id) == built_in).then(|| "the program has it".to_owned()))
    };
    assert!(coming(&named("new"), None)[0].starts_with("The plugin alpha has a mode with the name \"My beacon\" too"));
    assert!(coming(&mode_manifest("alpha").replace("id = \"alpha\"\nwasm", "id = \"new\"\nwasm"), None)[0].starts_with("The plugin alpha has the mode id \"alpha\" too"));
    assert_eq!(coming(&mode_manifest("dmr"), Some("dmr")), ["The mode \"dmr\" is not used: the program has it."]);
    assert!(coming(&format!("{}lable = \"x\"\n", mode_manifest("fine")), None)[0].contains("\"lable\" is not known"));
    // another version of the same plugin is no double
    let same = std::fs::read_to_string(first.join("plugin.toml")).unwrap();
    assert_eq!(coming(&same, None).len(), 1, "only beta has the name too");
}

#[test]
fn the_last_stop_of_a_plugin_is_kept_for_this_run() {
    let t = TempDir::new("stops");
    let wasm = wat_plugin(r#"(func (export "rusty_air_sdr_mode_process") (param i32 i32) unreachable)"#);
    t.plugin("a", &mode_manifest("stops_here"), Some(&wasm));
    let set = load(&t.0);
    let p = &set.plugins[0];
    assert_eq!((rusty_air_sdr_plugin::last_stop("stops_here"), set.problems(p, &[]).len()), (None, 0));
    let count = rusty_air_sdr_plugin::stop_count();
    let mut rx = p.receiver(0).unwrap();
    rx.process(&[Complex32::new(1.0, 0.0); 16], &mut RxOutput::default());
    assert!(!rx.error().is_empty());
    // a retry that starts does not remove it
    rx.reset();
    assert!(rx.error().is_empty() && rusty_air_sdr_plugin::stop_count() > count);
    let stop = rusty_air_sdr_plugin::last_stop("stops_here").unwrap();
    assert!(stop.starts_with("mode stops_here stopped: "), "{stop}");
    assert!(set.problems(p, &[])[0].starts_with("Its mode stops_here stopped: "));
}
