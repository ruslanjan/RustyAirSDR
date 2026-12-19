#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
"""Writes the tables of the Rust DRA decoder (modes/hdr/src/cdr/dra/*_tables.rs, books.rs) from the C decoder dradec.c.

    python3 gen_tables.py <dradec.c> <floats.txt> <out dir>

dradec.c is the decoder of maliwen2015/ffmpeg_cavs_dra (MIT as published there); floats.txt is what dump_floats.c (next to this
script) prints when it is compiled with that dradec.c. The integers (Huffman tables) are read from the C source; every float comes
from the compiled C program, printed with 9 significant digits, so each Rust f32 literal is the C value bit for bit.

The Huffman codebooks are not copied as the C lookup tables (21 596 entries) but as their codewords: (length, code) for each symbol.
The script rebuilds the C lookup tables from the codewords and stops if a single entry differs, and the Rust decoder builds the
same tables the same way (huff.rs; its test compares a hash of them with the one printed here).
"""
import re
import struct
import sys

HEAD = """// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
// Values from the DRA decoder dradec.c of maliwen2015/ffmpeg_cavs_dra (MIT, Copyright (c) 2021 maliwen2015), written by
// rusty-air-sdr/tools/dra/gen_tables.py. Do not edit by hand.
"""


def read_books(src):
    arr = {n: [int(x) for x in b.replace("\n", " ").split(",") if x.strip()]
           for n, _, b in re.findall(r"static const short\s+(\w+)\[(\d+)\]\s*=\s*\{([^}]*)\};", src)}
    ptr = {n: [x.strip() for x in b.split(",") if x.strip()]
           for n, _, b in re.findall(r"static const short\*\s*(\w+)\[(\d+)\]\s*=\s*\{([^}]*)\};", src)}
    books = []
    for name, body in re.findall(r"static const DRAHuffmanCodebook\s+(\w+)\s*=\s*\{([^}]*)\};", src):
        f = [x.strip() for x in body.split(",")]
        idx, nc, dim, size, l0, l1 = map(int, f[:6])
        t0 = arr[f[6]]
        t1 = [arr[p] for p in ptr[f[7]]] if f[7] != "NULL" else []
        code = {}
        for p, e in enumerate(t0):
            if e == -1:
                continue
            if e < -1:
                for q, e2 in enumerate(t1[-(e + 2)]):
                    if e2 != -1:
                        n = (e2 >> 9) + l0
                        code.setdefault(e2 & 511, set()).add((n, (p << (n - l0)) | (q >> (l1 - (e2 >> 9)))))
            else:
                n = e >> 9
                code.setdefault(e & 511, set()).add((n, p >> (l0 - n)))
        assert sorted(code) == list(range(size)), name
        assert all(len(v) == 1 for v in code.values()), name
        words = [next(iter(code[s])) for s in range(size)]
        g0, g1 = build(words, l0, l1)
        assert g0 == t0 and g1 == t1, f"{name}: the codewords do not give the C tables back"
        books.append((idx, nc, dim, size, l0, l1, words, g0, g1))
    assert [b[0] for b in books] == list(range(1, 28))
    return books


def build(words, l0, l1):
    """The two-level lookup tables of dradec.c from the codewords (the same steps as huff.rs)."""
    g0 = [-1] * (1 << l0)
    g1 = []
    pre = sorted({c >> (n - l0) for n, c in words if n > l0})
    for p in pre:
        g0[p] = -(2 + len(g1))
        g1.append([-1] * (1 << l1))
    for s, (n, c) in enumerate(words):
        if n <= l0:
            for q in range(1 << (l0 - n)):
                g0[(c << (l0 - n)) + q] = (n << 9) | s
        else:
            r = n - l0
            t = g1[pre.index(c >> r)]
            for q in range(1 << (l1 - r)):
                t[((c & ((1 << r) - 1)) << (l1 - r)) + q] = (r << 9) | s
    return g0, g1


def fnv(data, h=0xCBF29CE484222325):
    """64-bit FNV-1a (the Rust tests compute the same)."""
    for x in data:
        h = ((h ^ x) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def table_hash(books):
    d = bytearray()
    for b in books:
        for v in b[7]:
            d += struct.pack("<h", v)
        for t in b[8]:
            for v in t:
                d += struct.pack("<h", v)
    return fnv(d)


def rows(vals, per, fmt):
    return "\n".join("    " + " ".join(fmt(v) + "," for v in vals[i:i + per]) for i in range(0, len(vals), per))


def read_floats(path):
    t, cur = {}, None
    for line in open(path):
        p = line.split()
        if line[0].isalpha():
            cur = p[0]
            t[cur] = [p[1:]] if cur.startswith("IFAC") else []
            continue
        t[cur].append(p[0])
    return t


def flit(s):
    v = float(s)
    return "0.0" if v == 0 else s.replace("e+00", "").replace("e+0", "e").replace("e-0", "e-")


def f32(s):
    return struct.unpack("<f", struct.pack("<f", float(s)))[0]


def main():
    src = open(sys.argv[1], encoding="latin-1").read()
    fl = read_floats(sys.argv[2])
    out = sys.argv[3]
    books = read_books(src)
    b = [HEAD, "\n//! The 27 Huffman codebooks of DRA: for each symbol its codeword length and code (see huff.rs).\n\n",
         "use super::huff::Book;\n\n",
         f"/// 64-bit FNV-1a of the C lookup tables (little-endian i16, books 1 to 27, level 0 then the level 1 tables).\n"
         f"#[cfg(test)]\npub const C_TABLE_FNV: u64 = 0x{table_hash(books):016X};\n\n"]
    for idx, nc, dim, size, l0, l1, words, _, _ in books:
        b.append(f"pub static B{idx}: Book = Book {{ num_codes: {nc}, dim: {dim}, size: {size}, l0: {l0}, l1: {l1},\n")
        b.append("  len: &[\n" + rows([n for n, _ in words], 32, str) + "\n  ],\n")
        b.append("  code: &[\n" + rows([c for _, c in words], 16, str) + "\n  ],\n};\n")
    open(f"{out}/books.rs", "w").write("".join(b))

    # MDCT: only the first N/4 pre/post twiddles are used; FFT twiddles of the 64- and 512-point FFTs
    m = [HEAD, "\n//! Twiddle factors of the IMDCTs (2048 and 256) and of their complex FFTs (512 and 64 points), as dradec.c has them.\n\n"]
    for name, key, n in (("SINCOS_2048", "MDCT2048", 512), ("SINCOS_256", "MDCT256", 64), ("TW_512", "TW512", 512), ("TW_64", "TW64", 64)):
        v = fl[key][:2 * n]
        m.append(f"pub static {name}: [[f32; 2]; {n}] = [\n")
        m.append("\n".join("    " + " ".join(f"[{flit(v[i])}, {flit(v[i + 1])}]," for i in range(j, min(j + 8, 2 * n), 2))
                           for j in range(0, 2 * n, 8)) + "\n];\n")
    open(f"{out}/mdct_tables.rs", "w").write("".join(m))

    # windows: six curves and one flat value make all 13 tables (checked here, and again in the Rust tests by hash)
    w = {k: [f32(x) for x in fl[k]] for k in ("LL2L", "LL2S", "SS2S", "SS2B", "SB2B")}
    seg = {"LONG_RISE": w["LL2L"][:1024], "LONG_FALL": w["LL2L"][1024:], "SHORT_RISE": w["SS2S"][:128],
           "SHORT_FALL": w["SS2S"][128:], "BRIEF_RISE": w["SS2B"][48:80], "BRIEF_FALL": w["SS2B"][176:208]}
    segs = {"LONG_RISE": fl["LL2L"][:1024], "LONG_FALL": fl["LL2L"][1024:], "SHORT_RISE": fl["SS2S"][:128],
            "SHORT_FALL": fl["SS2S"][128:], "BRIEF_RISE": fl["SS2B"][48:80], "BRIEF_FALL": fl["SS2B"][176:208]}
    flat = fl["LL2S"][1100]
    v = [HEAD, "\n//! Window curves, the flat level and the quantiser step sizes of dradec.c.\n\n",
         f"/// The flat top of every window but LONG_LONG2LONG and SHORT_SHORT2SHORT (32768 times the square root of 2).\npub const FLAT: f32 = {flit(flat)};\n\n"]
    for name, vals in segs.items():
        v.append(f"pub static {name}: [f32; {len(vals)}] = [\n" + rows([flit(x) for x in vals], 8, str) + "\n];\n")
    for name, key in (("QSTEP", "QSTEP"), ("QSTEP_JIC", "QSTEPJIC")):
        v.append(f"pub static {name}: [f32; {len(fl[key])}] = [\n" + rows([flit(x) for x in fl[key]], 8, str) + "\n];\n")
    for kind, name in (("L", "BAND_EDGES_LONG"), ("S", "BAND_EDGES_SHORT")):
        tabs = []
        for i in range(13):
            m = re.search(r"g_stDRAFreqBand%sEdge%02d\[\]\s*=\s*\{([^}]*)\}" % (kind, i), src)
            vals = [int(x) for x in m.group(1).split(",") if x.strip()]
            num = int(re.search(r"\{(\d+),\s*g_stDRAFreqBand%sEdge%02d\}" % (kind, i), src).group(1))
            assert num == len(vals) and vals[0] == 0, (kind, i)
            tabs.append(vals)
        v.append(f"\n/// Edges of the step-size bands ({'long' if kind == 'L' else 'short'} windows) for each sample rate index.\n")
        v.append(f"pub static {name}: [&[u16]; 13] = [\n" + "\n".join("    &[" + ", ".join(map(str, t)) + "]," for t in tabs) + "\n];\n")
    d = bytearray()
    names = ["LL2L", "LL2S", "LS2L", "LS2S", "LL2B", "LB2L", "LB2B", "LS2B", "LB2S", "SS2S", "SS2B", "SB2B", "SB2S"]
    for k in names:
        for x in fl[k]:
            d += struct.pack("<f", float(x))
    v.append(f"\n/// 64-bit FNV-1a of the 13 window tables of dradec.c in its own order (g_pDRAWinCoeffesTables, little-endian f32).\n"
             f"#[cfg(test)]\npub const C_WINDOW_FNV: u64 = 0x{fnv(d):016X};\n")
    open(f"{out}/win_tables.rs", "w").write("".join(v))
    assert len(seg["LONG_RISE"]) == 1024
    print("ifac", fl["IFAC512"], fl["IFAC64"])


if __name__ == "__main__":
    main()
