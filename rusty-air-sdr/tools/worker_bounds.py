# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
"""Reviewed detector and release operations. See docs/complexity/services.md."""
CHECKED = {
    "analysis/src/transponders.rs": {
        ("default", 0x290edbe3): ("1", "1"),
        ("snap_roll_off", 0x056c42a2): ("1", "1"),
        ("to_db", 0xfe34f6e2): ("1", "1"),
        ("detect_transponders", 0x5e8d8e5d): ("D", "1+N+S+R"),
    },
    "analysis/src/lib.rs": {
        ("validate", 0xbdf2f788): ("1", "1"),
        ("analyze", 0xf43977bd): ("D", "1+N+S+R"),
        ("handle", 0x16ccc20f): ("D", "1+N+S+R"),
        ("serve", 0xdc518420): ("1+Q*(D+B)", "1+N+S+R+B"),
        ("detect", 0xc502f1fd): ("D+B+E", "1+N+S+R+B+E"),
        ("supports", 0x2d8934ee): ("1", "1"),
        ("busy", 0x59be9858): ("1", "1"),
        ("result", 0xe34518c6): ("1", "1"),
        ("start", 0x88513818): ("1+N+I", "1+N+J"),
        ("poll", 0x4944f94c): ("1", "1"),
    },
    "analysis/src/bin/rustyairsdr-analysis.rs": {
        ("main", 0x38c4d005): ("1+E+Q*(D+B)", "1+E+N+S+R+B"),
    },
    "updates/src/lib.rs": {
        ("running_version", 0x407e4270): ("1+V", "1+V"),
        ("parse_version", 0xed1e8b8e): ("1+V", "1+V"),
        ("part_key", 0xfd613116): ("1", "1"),
        ("newer", 0x2ff96000): ("1+V", "1"),
        ("newest_release", 0x4c146f7e): ("U", "1+H"),
        ("verdict", 0x3f547ee0): ("1+V", "1+V"),
        ("default", 0x9f590929): ("1", "1"),
        ("status", 0x9c3eb77a): ("1+Z", "1+Z"),
        ("start", 0x20c3de96): ("1+I", "1+J"),
        ("fetch", 0x9dea6df4): ("1+H+F", "1+H+G"),
    },
    "updates/src/service.rs": {
        ("lookup", 0xb89b4005): ("U+F", "1+H+G"),
        ("release", 0x13cca0d8): ("1", "1"),
        ("latest", 0x64e9ef03): ("U+F+B+E", "1+H+G+B+E"),
        ("latest_at", 0x5e42cabb): ("1+B", "1+B"),
        ("serve", 0xb4d0ba54): ("1+Q*(U+F+B)", "1+H+G+B"),
    },
    "updates/src/bin/rustyairsdr-updates.rs": {
        ("main", 0xfd3cf367): ("1+E+Q*(U+F+B)", "1+E+H+G+B"),
    },
}
