# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
"""Recording library. See docs/complexity/library-bounds.md for model and dimensions."""
CHECKED = {
    "app/src/panels/audio/rec_library.rs": {
        ("length_text", 0x0446b30e): ("1", "1"),
        ("rate_text", 0xdfcc0a2a): ("1", "1"),
        ("center_text", 0x5da19268): ("1", "1"),
        ("files_now", 0x5dd4cc9c): ("P", "P"),
        ("now_seen", 0x507ee263): ("1", "1"),
        ("note_id", 0xa345ea9e): ("P", "1"),
        ("new", 0x3ebdbfe3): ("1", "1"),
        ("reload", 0x2709801): ("ScanT+ReplaceT+TagsT+I", "ScanM+ReplaceM+TagsM+J"),
        ("look_for_files", 0x9fa7f4b5): ("ScanT+ReplaceT", "ScanM+ReplaceM"),
        ("read_tags", 0x62e0697e): ("TagsT", "TagsM"),
        ("note_field", 0x21ab7052): ("P*log(B+2)+I", "P+log(B+2)+J"),
        ("table", 0x03d5a745): ("1+V*P*log(B+2)+I", "1+V*P+log(B+2)+J"),
        ("phone_rows", 0x1add7436): ("1+V*P+P*log(B+2)+I", "P+log(B+2)+J"),
        ("earlier_line", 0xe614ac8e): ("1+I", "1+J"),
        ("id", 0x7ad4d20e): ("1", "1"),
        ("title", 0x6af43b95): ("1", "1"),
        ("group", 0x392d962d): ("1", "1"),
        ("window_size", 0x623e60cd): ("1", "1"),
        ("ui", 0xfe8bc479): ("ScanT+ReplaceT+TagsT+FilterT+V*P*log(B+2)+I", "ScanM+ReplaceM+TagsM+FilterM+V*P+J"),
    },
    "app/src/panels/audio/rec_library/catalog.rs": {
        ("mode_of", 0xa283fcc6): ("P", "P"),
        ("candidate", 0x687c84a2): ("P", "P"),
        ("probe_row", 0x9bbd5fe2): ("P+H", "P+K"),
        ("list_recordings", 0xcda3f626): ("ScanT", "ScanM"),
        ("latest", 0xc6cf5fc8): ("P*(1+C*log(C+2))+A*H", "P*(1+C)+K"),
        ("take_old_names", 0xe1e6f9dc): ("1+R*(P*log(B+2)+L)", "(1+R)*P+log(B+2)"),
        ("replace", 0xaf6d7eab): ("ReplaceT", "ReplaceM"),
        ("len", 0x5e251724): ("1", "1"),
        ("notes_changed", 0x9b9a81c7): ("1", "1"),
        ("filter", 0x281e3b28): ("FilterT", "FilterM"),
        ("shown", 0x007fd1ad): ("1", "1"),
    },
}
