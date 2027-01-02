# SPDX-License-Identifier: GPL-3.0-or-later
"""Rebuild the Rust source index. Never infer algorithm costs from syntax."""
from argparse import ArgumentParser
from collections import Counter
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]
DOC = ROOT / "docs" / "complexity"
REPORT = DOC / "packages.tsv"
GROUPS = {
    "radio": "ais-phy scan tools",
    "platform": "android app bladerf cli fobos libiio lime plugin remote rig sdr sdrplay soapy uhd vendor",
    "services": "analysis updates",
    "reports": "reports",
    "service-bounds": "calls ipc",
    "dsp-bounds": "dsp",
    "core-bounds": "core",
    "engine-bounds": "engine",
    "store-bounds": "store",
    "decode-bounds": "decodes",
    "codec-bounds": "codecs",
    "radio-bounds": "hydrasdr",
    "source-bounds": "source",
    "audio-bounds": "audio",
    "wide-bounds": "wide",
    "voice-bounds": "fec",
    "media": "ac4 codec-fake geo ham prop tx videogen voice",
    "modes-bounds": "modes",
}
SECTIONS = {n: doc for doc, names in GROUPS.items() for n in names.split()}
# A lexical index. Includes in-source tests, trait declarations and cfg branches.
# Does not expand macros or include generated, example or integration-test targets.
FN = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:(?:const|async|unsafe|default|extern(?:\s+\"[^\"]*\")?)\s+)*fn\s+((?:r#)?\w+)")
FLAGS = {
    "order": r"\.(?:sort\w*|select_nth\w*)\(",
    "move": r"\.(?:drain|remove|copy_within|rotate_left|insert)\(",
    "grow": r"\.(?:collect|clone|resize|extend|push|to_vec)\b|vec!\[",
    "wait": r"\.(?:join|recv|lock|read_exact|write_all)\(",
}
FLAGS = {k: re.compile(v) for k, v in FLAGS.items()}


def packages():
    for parent, prefix, section in [
        ("crates", "rusty-air-sdr-", None),
        ("modes", "", "receiver-modes"),
        ("../rust", "rusty_air_sdr_", "protocols"),
    ]:
        for manifest in sorted((ROOT / parent).glob("*/Cargo.toml")):
            directory = manifest.parent
            name = directory.name.removeprefix(prefix)
            doc = "voice-bounds" if section == "protocols" and name == "tetra" else section or SECTIONS[name]
            yield parent + "/" + directory.name, directory, doc


def validate_modes():
    data = ROOT / "crates/rusty-air-sdr-modes/data/mode_outputs.tsv"
    expected = Counter(line.split("\t")[0] for line in data.read_text(encoding="utf8").splitlines()
                       if line.strip() and not line.startswith("#"))
    owners = (DOC / "modes.tsv").read_text(encoding="utf8").splitlines()[1:]
    actual = Counter(mode for line in owners for mode in line.split("\t")[1].split())
    if expected != actual or any(v != 1 for v in actual.values()):
        raise SystemExit(f"mode mismatch: missing {expected - actual}, extra {actual - expected}")
    rows = {line.split("\t")[0]: set(line.split("\t")[1].split()) for line in owners}
    packages = {p.parent.name for p in (ROOT / "modes").glob("*/Cargo.toml")}
    if set(rows) != packages | {"rusty-air-sdr-modes"} or len(rows) != len(owners):
        raise SystemExit("receiver owner missing or duplicated, review modes.tsv")
    for owner in packages:
        ports = (ROOT / "modes" / owner / "PORTED.tsv").read_text(encoding="utf8")
        ids = {line.split("\t")[-1].strip() for line in ports.splitlines() if line.strip()}
        if rows[owner] != ids.intersection(expected):
            raise SystemExit("review mode ownership for " + owner)
    return len(expected)


def inventory(symbols):
    lines = ["package\tfiles\tlines\tfn_lines\torder_lines\tmove_lines\tgrow_lines\twait_lines\treview"]
    totals = Counter()
    for path, directory, doc in packages():
        if not (DOC / (doc + ".md")).is_file():
            raise SystemExit("missing review: " + doc)
        counts = Counter()
        for source in sorted((directory / "src").rglob("*.rs")):
            counts["files"] += 1
            relative = source.relative_to(directory).as_posix()
            for number, line in enumerate(source.read_text(encoding="utf8").splitlines(), 1):
                counts["lines"] += 1
                if line.lstrip().startswith("//"):
                    continue
                if match := FN.match(line):
                    counts["fn"] += 1
                    if symbols:
                        symbols.write(f"{path}/{relative}\t{number}\t{match[1]}\n")
                for flag, pattern in FLAGS.items():
                    if pattern.search(line):
                        counts[flag] += 1
        totals.update(counts)
        metrics = [str(counts[k]) for k in ("files", "lines", "fn", *FLAGS)]
        lines.append("\t".join([path, *metrics, doc + ".md"]))
    print(f"{len(lines)-1} packages, {totals['files']} source files, {totals['fn']} fn lines")
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true", help="refresh packages.tsv")
    parser.add_argument("--symbols", type=Path, help="optional detailed TSV outside the index")
    args = parser.parse_args()
    print(validate_modes(), "unique catalog IDs")
    if args.symbols:
        with args.symbols.open("w", encoding="utf8", newline="\n") as out:
            out.write("source\tline\tname\n")
            text = inventory(out)
    else:
        text = inventory(None)
    if args.write:
        REPORT.write_text(text, encoding="utf8", newline="\n")
    elif REPORT.read_text(encoding="utf8") != text:
        raise SystemExit("source index changed, review costs and run with --write")
