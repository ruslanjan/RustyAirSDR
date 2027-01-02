# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
"""Index Rust function bodies and expose open cost terms. See docs/complexity/function-audit.md."""
from argparse import ArgumentParser
from bisect import bisect_right
from collections import Counter, defaultdict
from pathlib import Path
import re
import zlib

from algorithm_inventory import packages
from service_bounds import CHECKED as SERVICE_CHECKED
from worker_bounds import CHECKED as WORKER_CHECKED
from dsp_bounds import CHECKED as DSP_CHECKED
from core_bounds import CHECKED as CORE_CHECKED
from engine_bounds import CHECKED as ENGINE_CHECKED
from decode_bounds import CHECKED as DECODE_CHECKED
from library_bounds import CHECKED as LIBRARY_CHECKED
from modes_bounds import CHECKED as MODES_CHECKED
from store_bounds import CHECKED as STORE_CHECKED
from call_panel_bounds import CHECKED as PANEL_CHECKED
from tetra_bounds import CHECKED as TETRA_CHECKED
from codec_bounds import CHECKED as CODEC_CHECKED
from recorder_bounds import CHECKED as RECORDER_CHECKED
from speech_bounds import CHECKED as SPEECH_CHECKED
from gesture_bounds import CHECKED as GESTURE_CHECKED
from monitor_bounds import CHECKED as MONITOR_CHECKED
from radio_bounds import CHECKED as RADIO_CHECKED
from source_bounds import CHECKED as SOURCE_CHECKED
from audio_bounds import CHECKED as AUDIO_CHECKED
from wide_bounds import CHECKED as WIDE_CHECKED
from display_bounds import CHECKED as DISPLAY_CHECKED
from picker_bounds import CHECKED as PICKER_CHECKED
from wide_panel_bounds import CHECKED as WIDE_PANEL_CHECKED
from scan_panel_bounds import CHECKED as SCAN_PANEL_CHECKED
from receiver_bounds import CHECKED as RECEIVER_CHECKED
from panel_bounds import CHECKED as CONTROL_CHECKED
from flow_bounds import CHECKED as FLOW_CHECKED
from voice_bounds import CHECKED as VOICE_CHECKED

MANUAL = {path: (doc, entries)
          for source, doc in [(SERVICE_CHECKED, "service-bounds.md"),
                              (WORKER_CHECKED, "services.md"),
                              (CORE_CHECKED, "core-bounds.md"),
                              (ENGINE_CHECKED, "engine-bounds.md"),
                              (DECODE_CHECKED, "decode-bounds.md"),
                              (LIBRARY_CHECKED, "library-bounds.md"),
                              (MODES_CHECKED, "modes-bounds.md"),
                              (STORE_CHECKED, "store-bounds.md"),
                              (PANEL_CHECKED, "call-panel.md"),
                              (CONTROL_CHECKED, "panel-bounds.md"),
                              (RECEIVER_CHECKED, "receiver-bounds.md"),
                              (SCAN_PANEL_CHECKED, "scan-panel-bounds.md"),
                              (WIDE_PANEL_CHECKED, "wide-panel-bounds.md"),
                              (PICKER_CHECKED, "picker-bounds.md"),
                              (TETRA_CHECKED, "tetra-bounds.md"),
                              (CODEC_CHECKED, "codec-bounds.md"),
                              (RECORDER_CHECKED, "recorder-bounds.md"),
                              (SPEECH_CHECKED, "speech-bounds.md"),
                              (GESTURE_CHECKED, "gesture-bounds.md"),
                              (MONITOR_CHECKED, "monitor-bounds.md"),
                              (RADIO_CHECKED, "radio-bounds.md"),
                              (SOURCE_CHECKED, "source-bounds.md"),
                              (AUDIO_CHECKED, "audio-bounds.md"),
                              (WIDE_CHECKED, "wide-bounds.md"),
                              (DISPLAY_CHECKED, "display-bounds.md"),
                              (FLOW_CHECKED, "flow-bounds.md"),
                              (VOICE_CHECKED, "voice-bounds.md"),
                              (DSP_CHECKED, "dsp-bounds.md")]
          for path, entries in source.items()}

COLUMNS = "source line column end_line name category inputs time_O peak_M status loops costs dependencies review"
IDENT = re.compile(r"(?:r#)?[^\W\d]\w*")
# Opaque string tokens keep delimiters, macros and apparent declarations inside them inert.
TOKEN = re.compile(
    r'\s+|//[^\n]*|/\*|(?:br|cr|r)(?P<fence>#{0,255})"|(?:b|c)?"(?:\\.|[^"\\])*"'
    r"|b?'(?:\\(?:x[\da-fA-F]{2}|u\{[\da-fA-F_]+\}|.)|[^'\\\n])'"
    r"|(?:r#)?[^\W\d]\w*|(?:\d[\w]*(?:\.\d[\w]*)?)|::|->|=>|\.\.=|\.{2}|.", re.S
)
PAIR = {"(": ")", "{": "}", "[": "]"}
COMMENTS = re.compile(r"/\*|\*/")


def lex(source):
    tokens, offsets, pairs, stack = [], [], {}, []
    pos = 0
    while pos < len(source):
        match = TOKEN.match(source, pos)
        token, start, pos = match[0], pos, match.end()
        if token.isspace() or token.startswith("//"):
            continue
        if token == "/*":
            depth = 1
            for part in COMMENTS.finditer(source, pos):
                depth += 1 if part[0] == "/*" else -1
                if not depth:
                    pos = part.end()
                    break
            else:
                raise ValueError("unterminated comment")
            continue
        if match["fence"] is not None:
            end = '"' + match["fence"]
            pos = source.index(end, pos) + len(end)
            token = source[start:pos]
        if token in PAIR:
            stack.append(len(tokens))
        elif token in PAIR.values():
            if not stack or PAIR[tokens[stack[-1]]] != token:
                raise ValueError(f"unbalanced {token} at character {start}")
            opening = stack.pop()
            pairs[opening], pairs[len(tokens)] = len(tokens), opening
        tokens.append(token)
        offsets.append(start)
    if stack:
        raise ValueError(f"unclosed {tokens[stack[-1]]} at character {offsets[stack[-1]]}")
    starts = [0] + [m.end() for m in re.finditer("\n", source)]
    lines = [bisect_right(starts, offset) for offset in offsets]
    return tokens, pairs, lines, [o - starts[n - 1] + 1 for o, n in zip(offsets, lines)]


def after_name(tokens, pairs, i):
    """Skip generic parameters, including Fn(...) bounds, before the input list."""
    angle = 0
    while i < len(tokens):
        t = tokens[i]
        if not angle and t != "<":
            return i
        if t in PAIR:
            i = pairs[i]
        else:
            angle += (t == "<") - (t == ">")
        i += 1
    return i


def functions(tokens, pairs):
    for i, t in enumerate(tokens[:-2]):
        if t != "fn":
            continue
        name = i + 1 + (tokens[i+1] == "$")
        if not IDENT.fullmatch(tokens[name]):
            continue  # anonymous fn pointer
        args = after_name(tokens, pairs, name + 1)
        if args >= len(tokens) or tokens[args] != "(":
            raise ValueError(f"unrecognised signature at token {i}: {tokens[i:i+8]}")
        j = pairs[args] + 1
        while j < len(tokens) and tokens[j] not in ("{", ";"):
            if tokens[j] == "<":
                j = after_name(tokens, pairs, j)
            else:
                j = pairs[j] + 1 if tokens[j] in PAIR else j + 1
        if j == len(tokens):
            raise ValueError(f"missing body at token {i}")
        yield i, ("$" if name > i + 1 else "") + tokens[name], args, j, pairs.get(j, j)


def attributes(tokens, pairs, i):
    attrs = []
    while i:
        i -= 1
        if tokens[i] in (";", "{", "}", "=>"):
            break
        if tokens[i] == "]":
            i = pairs[i]
            if i and tokens[i-1] == "#":
                attrs.append("".join(tokens[i+1:pairs[i]]))
        elif tokens[i] == ")":
            i = pairs[i]
    return attrs


def scopes(tokens, pairs):
    """Source-level test and macro intervals, plus out-of-line module imports."""
    tests, macros, modules = [], [], []
    for i, word in enumerate(tokens[:-2]):
        if word == "macro_rules" and tokens[i+1] == "!" and i+3 in pairs:
            macros.append((i+3, pairs[i+3]))
        elif word in {"impl", "trait", "extern"} and "cfg(test)" in attributes(tokens, pairs, i):
            j = i + 1
            while j < len(tokens) and tokens[j] not in {"{", ";"}:
                j += 1
            if j < len(tokens) and tokens[j] == "{":
                tests.append((j, pairs[j]))
        elif word == "mod" and IDENT.fullmatch(tokens[i+1]):
            attrs = attributes(tokens, pairs, i)
            test = "cfg(test)" in attrs or any(a < i < b for a, b in tests)
            if tokens[i+2] == "{" and test:
                tests.append((i+2, pairs[i+2]))
            elif tokens[i+2] == ";":
                path = next((v[6:-1] for v in attrs if v.startswith('path="')), None)
                modules.append((tokens[i+1], path, test))
    return tests, macros, modules


PRIMITIVE = r"(?:[ui](?:8|16|32|64|128|size)|f(?:32|64)|bool|char)"
SIMPLE = re.compile(rf"([a-z_]\w*):({PRIMITIVE}|&(?:str|\[{PRIMITIVE}\]))")
LITERAL = re.compile(rf"(?:0x[0-9a-fA-F_]+|\d[\d_]*(?:\.\d[\d_]*)?)(?:{PRIMITIVE})?")
OPS = set("(){}+-*/%^&|!<>=") | {"if", "else", "return", "true", "false", "as"}


def closed(inputs, result, body):
    """Narrow conditional bounds, assuming standard primitive type and inherent method resolution."""
    args = {}
    for param in inputs.rstrip(",").split(",") if inputs else ():
        match = SIMPLE.fullmatch(param)
        if not match or match[1] in args:
            return
        args[match[1]] = match[2]
    if not re.fullmatch(rf"(?:->(?:{PRIMITIVE}|\(\)|Vec<{PRIMITIVE}>))?", result):
        return
    if len(body) == 5 and body[1] == "." and body[3:] == ["(", ")"]:
        name, method = body[0], body[2]
        if args.get(name, "").startswith("&"):
            if method in {"len", "is_empty"}:
                return "O(1)", "O(1)", "slice-size"
            if method == "to_vec" and args[name].startswith("&["):
                return f"O(1+|{name}|)", f"O(1+|{name}|)", "copy-primitive-slice"
    if any(arg.startswith("&") for arg in args.values()) or "Vec" in result:
        return
    if all(t in OPS or t in args or LITERAL.fullmatch(t) or re.fullmatch(PRIMITIVE, t) for t in body):
        return "O(1)", "O(1)", "scalar-expression"


DRIVERS = {
    "order": "sort sort_unstable sort_by sort_unstable_by sort_by_key sort_unstable_by_key sort_by_cached_key",
    "search": "find find_map binary_search binary_search_by binary_search_by_key partition_point contains position rposition",
    "iteration": "fold try_fold reduce map filter filter_map enumerate flat_map for_each sum product iter into_iter iter_mut chunks windows any all collect rev zip",
    "growth": "push push_str push_back push_front append extend extend_from_slice reserve resize with_capacity clone to_owned to_vec to_string collect vec format",
    "movement": "remove insert drain retain copy_from_slice copy_within rotate_left rotate_right split_off",
    "wait": "join lock read write recv send sleep wait read_exact write_all await",
}
GROUPS = {key: set(names.split()) for key, names in DRIVERS.items()}
CONTROL = set("if else fn match while for return loop in as let pub unsafe move impl mut dyn extern".split())


def costs(body, lines, name, result, inputs, attrs, template):
    loops, sites, deps = [], defaultdict(list), set()
    for k, t in enumerate(body):
        if t in ("for", "while", "loop"):
            loops.append(f"{t}@{lines[k]}")
        if t == "await":
            deps.add("suspension")
            sites["await"].append(lines[k])
        if k+1 >= len(body) or not IDENT.fullmatch(t) or t in CONTROL:
            continue
        if body[k+1] == "!" and k+2 < len(body) and body[k+2] in PAIR:
            deps.add("macro")
        elif body[k+1] == "(" or body[k+1:k+3] == ["::", "<"]:
            deps.add("call")
            if t == name:
                deps.add("possible-recursion")
        else:
            continue
        sites[t].append(lines[k])
    if template:
        deps.add("macro-template")
    if deps <= {"call"} and not attrs and not loops:
        known = closed(inputs, result, body)
        if known and (not deps or known[2] in {"slice-size", "copy-primitive-slice"}):
            return (*known, "-", "-", "primitive-assumptions")
    deps.add("resolution+drop")
    if attrs:
        deps.add("attributes")
    evidence = []
    for site, locations in sites.items():
        groups = [g for g, words in GROUPS.items() if site in words]
        label = "+".join(groups) or "site"
        evidence.append(f"{label}:{site}@{','.join(map(str,locations))}")
    # All terms refer to the execution of ONE invocation. Unresolved effects
    # stay explicit even when the body contains no syntactic calls.
    terms = ["1"]
    if loops:
        terms.append("L")
    if sites:
        terms.append("C")
    terms.append("X")
    return ("O(" + "+".join(terms) + ")", "O(F+A+P)", "open",
            ",".join(loops) or "-", " ".join(evidence) or "-", ",".join(sorted(deps)))


def display(params):
    out = []
    for i, word in enumerate(params):
        if i and params[i-1][-1].isalnum() and (word[0].isalnum() or word.startswith("_")):
            out.append(" ")
        out.append(word)
    return "".join(out)


# Manually checked cases, assumptions and dimensions in function-audit.md.
# A changed token sequence reopens the row. A checksum is only a drift signal.
CHECKED = {
    "calls/src/lib.rs": {
        "row_index": (0x2a0f2398, "log(R+2)", "1"),
        "find": (0x15865ef5, "log(R+2)", "1"),
        "find_mut": (0xc4a3c95a, "log(R+2)", "1"),
        "active_encrypted": (0x9809ba14, "1+R", "1"),
        "trim": (0x81cbceaf, "(D+1)*(R+1)+Y", "1"),
    },
    "calls/src/desk.rs": {
        "update_rows": (0x0b502081, "1+R+Y", "1+R+Y"),
    },
    "calls/src/activity.rs": {
        "reception": (0x966c5a58, "1", "1"),
        "elapsed": (0xdf0f8844, "1", "1"),
        "of": (0x68254cf3, "1+P", "1"),
        "interval": (0xae1dec37, "1", "1"),
        "amplitude": (0xffa01725, "1+W*J", "1+W"),
    },
    "app/src/panels/audio/call_file.rs": {
        "remove_buf": (0xfc11c3b9, "1", "1"),
        "trim": (0x9409ed1c, "1+B*(B+K)", "1"),
        "held": (0x99721f36, "1+H+B*K", "1+B"),
        "heard": (0xf77c35ce, "1+H", "1+B"),
        "drop_call": (0x5765ecab, "1+B", "1"),
    },
}


def rows(source, path, doc, file_test=False):
    tokens, pairs, lines, columns = lex(source)
    tests, macros, modules = scopes(tokens, pairs)
    output = []
    defs = list(functions(tokens, pairs))
    for index, (i, name, args, start, end) in enumerate(defs):
        attrs = attributes(tokens, pairs, i)
        is_test = (file_test or any(a < i < b for a,b in tests)
                   or any(a in {"cfg(test)", "test", "bench"} or a.endswith("::test") for a in attrs))
        if is_test:
            tests.append((i, end))
        template = name.startswith("$") or any(a < i < b for a,b in macros)
        category = "test" if is_test else "production-candidate"
        params = tokens[args+1:pairs[args]]
        inputs = "".join(params)
        result = "".join(tokens[pairs[args]+1:start])
        if start == end:
            value = ("?", "?", "declaration", "-", "-", "implementation")
        else:
            body = tokens[start+1:end]
            locations = lines[start+1:end]
            # Do not charge an inner named function's body to its enclosing one.
            nested = index + 1
            while nested < len(defs) and defs[nested][0] < end:
                a, _, _, _, b = defs[nested]
                body[a-start-1:b-start] = [";"] * (b - a + 1)
                nested += 1
            value = costs(body, locations, name, result, inputs, attrs, template)
        short = path.removeprefix("crates/rusty-air-sdr-")
        checked = CHECKED.get(short, {}).get(name)
        review = doc + ".md"
        if short in MANUAL and not template and not is_test:
            stamp = zlib.crc32(" ".join(tokens[i:end+1]).encode())
            document, entries = MANUAL[short]
            bound = entries.get((name, stamp))
            if bound:
                work, memory = bound
                review = document
                value = (f"O({work})", f"O({memory})", "manual-local", *value[3:5], "see-" + review)
        if checked and not template and not is_test:
            stamp, work, memory = checked
            if zlib.crc32(" ".join(tokens[i:end+1]).encode()) == stamp:
                review = "function-audit.md"
                value = (f"O({work})", f"O({memory})", "manual-local", *value[3:5], "see-function-audit.md")
        output.append([path, lines[i], columns[i], lines[end], name, category,
                       display(params) or "-", *value, review])
    return output, modules


def package_rows(prefix, root, doc):
    by_file, imports, tests = {}, defaultdict(list), set()
    for path in sorted((root / "src").rglob("*.rs")):
        key = path.relative_to(root).as_posix()
        source = path.read_text(encoding="utf8")
        if (path.stem == "tests" or path.stem.endswith("_tests") or "tests" in path.relative_to(root).parts
                or re.search(r"(?m)^\s*#!\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]", source)):
            tests.add(path)
        try:
            by_file[path], modules = rows(source, prefix + "/" + key, doc)
        except ValueError as error:
            raise ValueError(f"{key}: {error}") from error
        for module, explicit, marked in modules:
            base = path.parent if path.stem in {"mod", "lib", "main"} else path.with_suffix("")
            files = [path.parent / explicit] if explicit else [base / (module + ".rs"), base / module / "mod.rs"]
            imports[path].extend(files)
            if marked:
                tests.update(files)
    # Test-only helper modules can themselves import other out-of-line helpers.
    pending = list(tests)
    while pending:
        for child in imports[pending.pop()]:
            if child not in tests:
                pending.append(child)
                tests.add(child)
    for path, items in by_file.items():
        if path in tests:
            for entry in items:
                entry[5] = "test"
        yield from items


def display_path(path):
    voice = path.removeprefix("crates/rusty-air-sdr-voice/src/")
    if voice != path and (voice in {"program.rs", "models.rs", "tap.rs", "conversation.rs"} or
                          voice.startswith(("captions/", "segmenter/", "transcribe/", "transcript/",
                                            "callsign/", "clips/", "monitor/"))):
        return True
    app = path.removeprefix("crates/rusty-air-sdr-app/src/")
    if app != path and (app in {"app/mobile/width.rs", "app/plot_mouse.rs", "app/status.rs",
                                "cpu_windows.rs", "widgets/tuner.rs", "panels/tune_rf.rs"} or
                        app.startswith(("app/plot_mouse/", "panels/audio/"))):
        return True
    if path.startswith("modes/dmr/src/tetra/"):
        return True
    prefix = "crates/rusty-air-sdr-app/src/widgets/"
    if not path.startswith(prefix):
        return False
    widget = path.removeprefix(prefix)
    return (widget.startswith(("spectrum", "waterfall", "decodes/", "calls/")) or
            widget in {"view.rs", "auto_levels.rs", "band_edges.rs"})


def audit(out, coverage=None, check=False):
    required = {"analysis", "audio", "calls", "codecs", "core", "dsp", "engine", "fec", "../rust/rusty_air_sdr_tetra", "hydrasdr", "ipc", "modes", "reports", "source", "store", "decodes", "updates", "wide"}
    gaps = set()
    tracked = set().union(RECORDER_CHECKED, SPEECH_CHECKED, MONITOR_CHECKED, TETRA_CHECKED,
                          PICKER_CHECKED, WIDE_PANEL_CHECKED, SCAN_PANEL_CHECKED, RECEIVER_CHECKED, CONTROL_CHECKED, PANEL_CHECKED,
                          RADIO_CHECKED, FLOW_CHECKED, LIBRARY_CHECKED, GESTURE_CHECKED)
    tracked.update(k for k in DECODE_CHECKED if k.startswith("app/"))
    missing = set(DISPLAY_CHECKED) | tracked
    if coverage:
        coverage.write("package\tproduction_candidates\tmanual\tprimitive_rule\topen\tdeclarations\ttests\n")
    counts, categories = Counter(), Counter()
    count_packages = 0
    if out:
        out.write(COLUMNS.replace(" ", "\t") + "\n")
    for prefix, root, doc in packages():
        count_packages += 1
        local = Counter()
        for item in package_rows(prefix, root, doc):
            key = item[0].removeprefix("crates/rusty-air-sdr-")
            if item[5] != "test" and (display_path(item[0]) or key in tracked):
                if item[9] == "manual-local":
                    missing.discard(key)
                elif item[9] != "declaration":
                    gaps.add(item[0])
            counts[item[9]] += 1
            local["test" if item[5] == "test" else item[9]] += 1
            categories[item[5]] += 1
            if out:
                out.write("\t".join(" ".join(str(v).split()) for v in item) + "\n")
        size = sum(local.values()) - local["test"]
        manual = local["manual-local"]
        unresolved = local["open"]
        decl = local["declaration"]
        primitive = size - manual - unresolved - decl
        if coverage:
            row = (prefix, size, manual, primitive, unresolved, decl, local["test"])
            coverage.write("\t".join(map(str, row)) + "\n")
        name = prefix.removeprefix("crates/rusty-air-sdr-")
        if name in required:
            required.remove(name)
            if not manual or manual + decl != size:
                gaps.add(name)
    print(count_packages, "packages,", sum(counts.values()), "function sites")
    print("Categories", dict(sorted(categories.items())))
    print("Status", dict(sorted(counts.items())))
    gaps.update(missing)
    if check and (gaps or required):
        raise SystemExit("Manual review missing for " + ", ".join(sorted(required.union(gaps))))


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, help="write detailed TSV, preferably outside the checkout")
    parser.add_argument("--coverage", type=Path, help="write per-package coverage as TSV")
    parser.add_argument("--check", action="store_true", help="require manual bounds in reviewed packages, app flow, recording library and display modules")
    args = parser.parse_args()
    from contextlib import ExitStack
    with ExitStack() as files:
        def destination(path):
            return files.enter_context(path.open("w", encoding="utf8", newline="\n")) if path else None

        audit(destination(args.output), destination(args.coverage), args.check)
