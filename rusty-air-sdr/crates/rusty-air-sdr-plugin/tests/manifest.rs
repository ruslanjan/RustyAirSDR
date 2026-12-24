// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The checks of `plugin.toml`: the values that it accepts, and the messages for its author.

mod common;

use common::{TempDir, mode_manifest, wat_plugin};
use rusty_air_sdr_core::ParamKind;
use rusty_air_sdr_plugin::manifest::{check_value, parse};
use rusty_air_sdr_plugin::{PluginDir, PluginSet};

fn setting(lines: &str) -> Result<String, String> {
    let text = format!("{}[[mode.param]]\nkey = \"x\"\n{lines}\n", mode_manifest("a"));
    parse(&text).map(|m| m.modes[0].params[0].default.clone())
}

#[test]
fn a_default_is_a_number_a_bool_or_text() {
    let ok = |lines: &str| setting(lines).unwrap();
    assert_eq!(ok("kind = \"float\"\ndefault = 0.25"), "0.25");
    assert_eq!(ok("kind = \"float\"\ndefault = 10"), "10");
    assert_eq!(ok("kind = \"float\"\ndefault = 1e200"), "1e200");
    assert_eq!(ok("kind = \"float\"\ndefault = \"0.25\""), "0.25");
    assert_eq!(ok("kind = \"int\"\ndefault = -3"), "-3");
    assert_eq!(ok("kind = \"bool\"\ndefault = true"), "true");
    assert_eq!(ok("kind = \"bool\"\ndefault = \"false\""), "false");
    assert_eq!(ok("kind = \"choice\"\noptions = [\"1200\", \"2400\"]\ndefault = 2400"), "2400");
    let e = setting("kind = \"int\"\ndefault = 0.5").unwrap_err();
    assert!(e.contains("default: \"0.5\" is not permitted. Give a whole number"), "{e}");
    assert!(setting("kind = \"text\"\ndefault = [1]").unwrap_err().contains("give text, a number, true or false"));
}

/// The name must be a file of the plugin folder on each system.
#[test]
fn the_wasm_name_is_a_file_name_on_each_system() {
    let with = |name: &str| parse(&mode_manifest("a").replace("p.wasm", name)).map(|m| m.wasm);
    for ok in ["my plugin.wasm", "com.wasm", "com10.wasm", "console.wasm", "a.nul.wasm"] {
        assert_eq!(with(ok).as_deref(), Ok(ok));
    }
    for bad in ["C:x.wasm", "p.wasm:stream", "a/b.wasm", "..", "."] {
        assert!(with(bad).unwrap_err().contains("not a path"), "{bad}");
    }
    for bad in ["nul", "NUL.wasm", "con.x.wasm", "Aux .wasm", "com1.wasm", "LPT9.wasm"] {
        assert!(with(bad).unwrap_err().contains("device on Windows"), "{bad}");
    }
}

#[test]
fn a_refused_value_says_what_is_permitted() {
    let why = |k: &ParamKind, v: &str| check_value(k, v).unwrap_err();
    let float = |min: f64, max: f64| ParamKind::Float { min, max };
    assert_eq!(why(&float(3.0, 60.5), "99"), "\"99\" is not permitted. Give a number from 3 to 60.5");
    assert!(why(&float(0.0, 1e300), "-1").ends_with("Give a number, 0 or more"));
    assert!(why(&float(-1e300, 5.0), "9").ends_with("Give a number, 5 or less"));
    assert!(why(&float(-1e300, 1e300), "x").ends_with("Give a number"));
    assert!(why(&ParamKind::Int { min: 1, max: 4 }, "1.5").ends_with("Give a whole number from 1 to 4"));
    assert!(why(&ParamKind::Bool, "on").ends_with("Give true or false"));
    assert!(why(&ParamKind::Choice(vec!["a".into(), "b".into()]), "c").ends_with("Give one of: a, b"));
    assert!(why(&ParamKind::Text, &"x".repeat(300)).ends_with("Give at most 256 bytes of text"));
}

#[test]
fn a_field_that_is_not_known_gives_a_warning() {
    let text = format!(
        "colour = 1\n{}Band_Width = 5\n[[mode.param]]\nkey = \"x\"\noption = [\"a\"]\n[[modes]]\nid = \"b\"\n\
         [[signature]]\nname = \"s\"\nmodulation = \"fm\"\nrate = [1]\n",
        mode_manifest("a")
    );
    let m = parse(&text).unwrap();
    assert_eq!(m.modes.len(), 1);
    assert_eq!(
        m.warnings,
        [
            "the field \"colour\" is not known and is ignored.",
            "the field \"modes\" is not known and is ignored. Did you mean \"mode\"?",
            "mode 1: the field \"Band_Width\" is not known and is ignored. Did you mean \"bandwidth\"?",
            "mode 1: setting 1: the field \"option\" is not known and is ignored. Did you mean \"options\"?",
            "signature 1: the field \"rate\" is not known and is ignored. Did you mean \"rates\"?",
        ]
    );
    // the plugin loads, and the list of the plugins shows the warnings
    let t = TempDir::new("warn");
    t.plugin("a", &text, Some(&wat_plugin(r#"(func (export "rusty_air_sdr_mode_process") (param i32 i32))"#)));
    let set = PluginSet::load(vec![PluginDir { path: t.0.clone(), source: "test" }]);
    let report = rusty_air_sdr_plugin::report(&set, &[]);
    assert!(report.contains("    warning: plugin.toml: mode 1: the field \"Band_Width\""), "{report}");
    // when the misspelled field is necessary, the error names it
    let e = parse(&mode_manifest("a").replace("sample_rate", "samplerate")).unwrap_err();
    assert!(e.contains("sample_rate must be from") && e.contains("\"samplerate\" is not known"), "{e}");
}
