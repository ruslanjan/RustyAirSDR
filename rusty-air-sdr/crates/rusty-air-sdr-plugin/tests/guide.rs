// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The guide `docs/PLUGINS.md` must stay true: its manifests are correct, and the plugin that it
//! prints builds, installs and runs as printed.

mod common;

use common::TempDir;
use rusty_air_sdr_core::{Complex32, Receiver, RxOutput};
use rusty_air_sdr_plugin::Plugin;
use rusty_air_sdr_plugin::manage::install;
use rusty_air_sdr_plugin::manifest::parse;
use std::path::Path;

const GUIDE: &str = include_str!("../../../docs/PLUGINS.md");
const GIT: &str = "git = \"https://github.com/ruslanjan/RustyAirSDR\"";

/// The code blocks of the guide of one language, with the last line of text before each.
fn blocks(language: &str) -> Vec<(&'static str, &'static str)> {
    let fence = format!("```{language}\n");
    GUIDE
        .split(fence.as_str())
        .collect::<Vec<_>>()
        .windows(2)
        .map(|w| (w[0].trim_end().lines().last().unwrap_or(""), w[1].split("```").next().unwrap()))
        .collect()
}

/// The contents of the file that the guide prints below the line `` `acme-loud/<name>`: ``.
fn file(language: &str, name: &str) -> &'static str {
    let title = format!("`acme-loud/{name}`:");
    blocks(language).iter().find(|b| b.0 == title).unwrap_or_else(|| panic!("no block {title}")).1
}

#[test]
fn the_manifests_of_the_guide_are_correct() {
    let manifests: Vec<_> = blocks("toml")
        .into_iter()
        .map(|b| b.1)
        .filter(|t| t.contains("abi = ") || t.starts_with("[[codec]]") || t.starts_with("[[signature]]"))
        .collect();
    assert_eq!(manifests.len(), 3, "the plugin, the codec and the signature");
    for t in manifests {
        // a part of a manifest gets the lines that each manifest has
        let head = if t.contains("abi = ") { "" } else { "abi = 1\nid = \"part\"\nwasm = \"p.wasm\"\n" };
        let m = parse(&format!("{head}{t}")).unwrap_or_else(|e| panic!("{e}\n{t}"));
        assert!(m.warnings.is_empty(), "{:?}", m.warnings);
        // released programs of interface version 1 take a default only as text
        let mut defaults = t.lines().filter_map(|l| l.strip_prefix("default = "));
        assert!(defaults.all(|d| d.starts_with('"')), "{t}");
    }
}

#[test]
fn each_field_of_the_guide_is_known() {
    let known = include_str!("../src/known.rs");
    let manifest = GUIDE.split("\n## 4. ").nth(1).unwrap().split("\n## 5. ").next().unwrap();
    let signature = GUIDE.split("\n## 8. ").nth(1).unwrap().split("\n## 9. ").next().unwrap();
    let mut n = 0;
    for row in manifest.lines().chain(signature.lines()).filter(|l| l.starts_with("| `")) {
        for field in row.split('|').nth(1).unwrap().split('`').skip(1).step_by(2) {
            assert!(known.contains(&format!("\"{field}\"")), "{field}");
            n += 1;
        }
    }
    assert!(n > 40, "{n} fields");
}

/// Writes the plugin `acme-loud` as printed into `dir`, with this `src/lib.rs`. The only change is the SDK: that of this
/// source tree, not the one on the network. False: this machine cannot build it.
fn build(dir: &Path, source: &str) -> bool {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let cargo = file("toml", "Cargo.toml");
    assert!(cargo.contains(GIT));
    let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/sdk/rust");
    std::fs::write(dir.join("Cargo.toml"), cargo.replace(GIT, &format!("path = '{}'", sdk.display()))).unwrap();
    std::fs::write(dir.join("plugin.toml"), file("toml", "plugin.toml")).unwrap();
    std::fs::write(dir.join("src/lib.rs"), source).unwrap();
    common::build_wasm(dir, &dir.join("target"))
}

/// A row of the table of SDK functions as a line that builds only when the function has exactly this signature.
fn signature_check(row: &str) -> String {
    let (name, rest) = row.split_once('(').unwrap();
    let (args, result) = rest.rsplit_once(')').unwrap();
    let owner = name.split("::").next().unwrap();
    let args = args.split(", ").map(|a| match a {
        "self" => owner.to_owned(),
        "&self" => format!("&{owner}"),
        "&mut self" => format!("&mut {owner}"),
        a => a.split_once(": ").unwrap().1.to_owned(),
    });
    format!("    let _: fn({}){result} = {name};\n", args.collect::<Vec<_>>().join(", "))
}

#[test]
fn the_table_of_sdk_functions_is_exact_and_complete() {
    let table = GUIDE.split("| Function of the SDK |").nth(1).unwrap().split("\n\n").next().unwrap();
    let rows: Vec<&str> = table.lines().filter_map(|l| l.strip_prefix("| `")?.split('`').next()).collect();
    // each public function of the SDK that reports to the program is in the table
    let sdk = include_str!("../../../plugins/sdk/rust/src/lib.rs").split("/// The interface version, for the program.").next().unwrap();
    let public: Vec<&str> = sdk.lines().filter_map(|l| l.trim().strip_prefix("pub fn ")?.split('(').next()).collect();
    let named: Vec<&str> = rows.iter().map(|r| r.split('(').next().unwrap().rsplit("::").next().unwrap()).collect();
    assert!(public.len() == rows.len() && public.iter().all(|f| named.contains(f)), "{public:?} {named:?}");

    let checks: String = rows.iter().map(|r| signature_check(r)).collect();
    let calls = r##"
    decode("s").field("k", "v").at(54.7, 25.3).send();
    status("t", true, Some(1.0));
    text("log", "line\n");
    audio(&[0.0; 480], 48_000);
    table_define("t", "T", "A\tB");
    table_row("t", "1\t2");
    table_clear("t");
    table_row("t", "3\t4");
    assert!(image("p", "P", 1, 1, &[255; 4], false));
    for l in [Level::Error, Level::Warn, Level::Info, Level::Debug] { log(l, "line"); }
    if let Some(mut c) = HostCodec::open("none") { let _ = (c.sample_rate(), c.decode(&[0], &mut [0; 160])); }
"##;
    let source = format!(
        "use rusty_air_sdr_plugin_sdk::*;\nstruct All;\nimpl Mode for All {{\n  fn open(_: u32, _: f64) -> Option<Self> {{ Some(All) }}\n  \
         fn process(&mut self, _: &[Iq]) {{\n{checks}{calls}  }}\n}}\nexport_mode!(All);\n"
    );
    let t = TempDir::new("guide-sdk");
    let dir = t.0.join("acme-loud");
    if !build(&dir, &source) {
        return;
    }
    let user = TempDir::new("guide-sdk-user");
    install(&dir, &user.0).unwrap();
    let mut rx = Plugin::load(&user.0.join("acme_loud")).unwrap().receiver(0).unwrap();
    let mut out = RxOutput::default();
    rx.process(&[Complex32::new(0.5, 0.0); 64], &mut out);
    assert_eq!((rx.error(), rx.status().text.as_str()), ("", "t"));
    assert_eq!((out.decodes[0].position, out.decodes[0].fields.len()), (Some((54.7, 25.3)), 1));
    assert_eq!((out.text[0].text.as_str(), out.images.len(), out.audio.unwrap().samples.len()), ("line\n", 1, 480));
    assert_eq!(out.tables[0].rows, [["3", "4"]]);
}

#[test]
fn the_printed_plugin_builds_installs_and_runs() {
    let (t, user) = (TempDir::new("guide"), TempDir::new("guide-user"));
    let dir = t.0.join("acme-loud");
    if !build(&dir, file("rust", "src/lib.rs")) {
        return;
    }
    assert_eq!(install(&dir, &user.0).unwrap().id, "acme_loud");
    let p = Plugin::load(&user.0.join("acme_loud")).unwrap();
    let mut rx = p.receiver(0).unwrap();
    let mut out = RxOutput::default();
    // -10 dBFS: one decode when the signal comes, not one for each block
    let signal = vec![Complex32::new(0.316, 0.0); 3 * 4096];
    rx.process(&signal, &mut out);
    assert_eq!((rx.error(), out.decodes.len(), out.decodes[0].summary.as_str()), ("", 1, "signal on"));
    assert_eq!(out.decodes[0].fields[0], ("level_dbfs".to_owned(), "-10.0".to_owned()));
    rx.process(&vec![Complex32::new(0.01, 0.0); 4096], &mut out);
    assert_eq!((out.decodes.len(), rx.status().text.as_str()), (1, "no signal"));
    rx.process(&signal, &mut out);
    assert_eq!((out.decodes.len(), rx.status().text.as_str()), (2, "signal"));
    rx.set_param("threshold", "-5").unwrap();
    rx.process(&signal, &mut out);
    assert_eq!((out.decodes.len(), rx.status().text.as_str()), (2, "no signal"));
    assert!(rx.set_param("threshold", "1").is_err(), "0 dBFS is the most");
}
