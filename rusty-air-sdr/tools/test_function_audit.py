# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
"""Run with python -B tools/test_function_audit.py."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from function_audit import COLUMNS, package_rows, rows


def parse(source, path="src/lib.rs"):
    return [dict(zip(COLUMNS.split(), row, strict=True)) for row in rows(source, path, "demo")[0]]


class AuditTests(unittest.TestCase):
    def test_comments_literals_raw_identifiers_and_lifetimes(self):
        rust = '''
        /* fn fake() {} /* } */ */
        // fn fake2() {}
        const S: &str = r###"fn fake3() { } "###;
        fn r#match<'a>(s: &'a str) -> &'a str {
            let c = '}';
            let _ = "fn fake4() { ";
            s
        }
        '''
        row, = parse(rust)
        self.assertEqual(row["name"], "r#match")
        self.assertEqual(row["line"], 5)
        self.assertEqual(row["end_line"], 9)

    def test_declarations_bindings_templates_and_inline_methods(self):
        items = parse("""
        trait T { fn f<T: Fn(u8) -> u8>(f: T); }
        impl T for X { type Output = X; fn add(self) {} fn sub(self) {} }
        macro_rules! modes { ($n:ident) => { fn $n() {} } }
        type Callback = unsafe extern "C" fn(*mut u8);
        """)
        self.assertEqual([r["name"] for r in items], ["f", "add", "sub", "$n"])
        self.assertEqual(items[0]["status"], "declaration")
        self.assertNotEqual(items[1]["column"], items[2]["column"])
        self.assertIn("macro-template", items[-1]["dependencies"])

    def test_nested_tests_and_modules(self):
        items = parse("""
        #[test] fn a() { fn helper() { loop {} } }
        #[cfg(test)] impl X { fn helper() {} }
        #[cfg(test)] mod abc { fn helper() {} }
        #[cfg(not(test))] fn production() {}
        """)
        self.assertEqual([r["category"] for r in items], ["test"] * 4 + ["production-candidate"])
        self.assertEqual(items[0]["loops"], "-")
        self.assertEqual(items[1]["loops"], "loop@2")

    def test_out_of_line_test_helpers(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "src").mkdir()
            (root / "src/lib.rs").write_text('#[cfg(test)] #[path="abc.rs"] mod only;')
            (root / "src/abc.rs").write_text('#[path="other.rs"] mod special; fn helper() {}')
            (root / "src/other.rs").write_text("fn another() {}")
            results = list(package_rows("demo", root, "examples"))
            self.assertEqual([r[5] for r in results], ["test", "test"])

    def test_open_terms_and_evidence_for_nested_costs(self):
        r, = parse("""fn f<T: Ord>(data: &mut Vec<T>) {
            for p in data.iter() { while more(p) { f(data); } }
            data.sort(); log!(data);
        }""")
        self.assertEqual(r["inputs"], "data:&mut Vec<T>")
        self.assertEqual(r["time_O"], "O(1+L+C+X)")
        self.assertEqual(r["peak_M"], "O(F+A+P)")
        self.assertIn("possible-recursion", r["dependencies"])
        self.assertIn("macro", r["dependencies"])
        self.assertIn("order:sort@3", r["costs"])
        self.assertEqual(r["loops"], "for@2,while@2")

    def test_unknown_or_indirect_work_never_closed(self):
        for r in parse("""
        fn drop_it<T>(x: T) {}
        fn op(x: Scalar) -> Scalar { x + x }
        fn get(s: &Widget) -> usize { s.len() }
        fn map(s: &[u8]) -> Vec<u8> { s.iter().copied().collect() }
        fn invert(n: u8) -> u8 { other(n) }
        fn shadow() -> u32 { u32() }
        #[my_proc_macro] fn hidden() {}
        """):
            self.assertEqual(r["status"], "open")
            self.assertIn("X", r["time_O"])

    def test_primitive_whitelist(self):
        scalar, size, clone = parse("""
        fn mask(x: u8) -> u8 { x & 0x01 }
        fn size(a: &[u16]) -> usize { a.len() }
        fn copy(a: &[u16]) -> Vec<u16> { a.to_vec() }
        """)
        self.assertEqual(scalar["status"], "scalar-expression")
        self.assertEqual(size["status"], "slice-size")
        self.assertEqual((clone["time_O"], clone["peak_M"]), ("O(1+|a|)", "O(1+|a|)"))

    def test_manual_review_reopens_when_source_changes(self):
        path = "crates/rusty-air-sdr-calls/src/lib.rs"
        src = "pub fn find(&self, id:u64)->Option<&Call>{self.calls.get(self.row_index(id)?)}"
        self.assertEqual(parse(src, path)[0]["status"], "manual-local")
        self.assertEqual(parse(src.replace("row_index", "other"), path)[0]["status"], "open")

    def test_duplicate_method_names_have_independent_costs(self):
        path = "crates/rusty-air-sdr-decodes/src/text.rs"
        src = (Path(__file__).resolve().parents[1] / path).read_text(encoding="utf8")
        def text_methods(source):
            return [r["status"] for r in parse(source, path) if r["name"] == "text"]
        self.assertEqual(text_methods(src), ["manual-local", "manual-local"])
        changed = src.replace("&self.data[self.start..]", "&self.data[..]")
        self.assertEqual(text_methods(changed), ["open", "manual-local"])

    def test_display_review_scope(self):
        from function_audit import display_path
        root = "crates/rusty-air-sdr-app/src/widgets/"
        for suffix in ["waterfall.rs", "spectrum/axis.rs", "spectrum_avg.rs",
                       "waterfall/columns.rs", "view.rs", "auto_levels.rs", "band_edges.rs"]:
            self.assertTrue(display_path(root + suffix))
        self.assertTrue(display_path(root + "decodes/another.rs"))
        self.assertTrue(display_path("crates/rusty-air-sdr-app/src/panels/audio/rec_library/another.rs"))
        self.assertTrue(display_path("crates/rusty-air-sdr-app/src/panels/audio/call_rec.rs"))
        voice = "crates/rusty-air-sdr-voice/src/"
        for path in ("program.rs", "models.rs", "captions/mod.rs", "transcript/other.rs",
                     "segmenter/file.rs", "transcribe/another.rs", "tap.rs", "conversation.rs",
                     "callsign/mod.rs", "clips/other.rs", "monitor/other.rs"):
            self.assertTrue(display_path(voice + path))
        self.assertFalse(display_path(voice + "unreviewed.rs"))
        for path in ("app/plot_mouse/another.rs", "app/mobile/width.rs", "widgets/tuner.rs",
                     "app/plot_mouse.rs", "app/status.rs", "cpu_windows.rs", "panels/tune_rf.rs"):
            self.assertTrue(display_path("crates/rusty-air-sdr-app/src/" + path))
        self.assertTrue(display_path(root + "calls/view.rs"))
        self.assertTrue(display_path("modes/dmr/src/tetra/channel.rs"))
        self.assertFalse(display_path(root + "unreviewed/view.rs"))
        self.assertFalse(display_path("crates/rusty-air-sdr-dsp/src/spectrum.rs"))

    def test_raw_string_changes_are_visible_to_review(self):
        from function_audit import lex
        self.assertNotEqual(lex('r#"first"#')[0], lex('r#"second"#')[0])

    def test_unclosed_source_fails_visibly(self):
        with self.assertRaises(ValueError):
            parse("fn bad() {")


if __name__ == "__main__":
    unittest.main()
