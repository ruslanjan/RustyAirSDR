# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
"""Call panel and audio playback. See docs/complexity/call-panel.md."""
CHECKED = {
    "app/src/widgets/calls/mod.rs": {
        ("deref", 0xc73be5b2): ("1", "1"),
        ("deref_mut", 0xe1581905): ("1", "1"),
        ("with_desk", 0xd6fe5c16): ("1", "1"),
        ("clear", 0x3cb3e699): ("1+R+Y", "1"),
        ("show_mode", 0x0037e9d3): ("1", "1"),
        ("visible", 0xdec0b19b): ("FilterT", "FilterM"),
        ("report_rows", 0x5dd75669): ("ReportT", "ReportM"),
    },
    "app/src/widgets/calls/ui.rs": {
        ("calls_dir", 0xe4e23145): ("W", "W"),
        ("start_text", 0x8eaa12af): ("1", "1"),
        ("length_text", 0xea2c21a1): ("1", "1"),
        ("length_of", 0x68dac489): ("1", "1"),
        ("state_color", 0x19eb144e): ("1", "1"),
        ("export", 0x54e6d154): ("ReportT+I", "ReportM+J"),
        ("ui", 0x7c0ea252): ("FrameT", "FrameM"),
        ("tools", 0x49d11840): ("ToolT", "ToolM"),
        ("list_note", 0x99d11f01): ("1+R+W+I", "W+J"),
        ("recorder_tools", 0x0ff7067d): ("W+I", "W+J"),
        ("sound_cell", 0xe4f4b02a): ("W+H+I", "W+H+J"),
        ("listen_row", 0xdeb544ab): ("1+G+R+W+L+I", "W+L+J"),
        ("details", 0x7bdbd349): ("DetailT", "DetailM"),
        ("listenable", 0x7809ee11): ("W", "1"),
        ("elsewhere_text", 0x5b4c44a9): ("W", "W"),
    },
    "app/src/widgets/calls/phone.rs": {
        ("phone_ui", 0x88533d89): ("FrameT", "FrameM"),
        ("phone_row", 0xf9e2ae6e): ("RowT", "RowM"),
    },
    "app/src/widgets/calls/timeline.rs": {
        ("tetra_view", 0xc7758e0a): ("1", "1"),
        ("show_timeline", 0x17cdcdee): ("1", "1"),
        ("timeline_button", 0xb52a807b): ("1+R+I", "1+J"),
        ("draw_timeline", 0x30881861): ("LaneT", "LaneM"),
    },
    "app/src/widgets/calls/replay.rs": {
        ("drop", 0xaee06f0a): ("1", "1"),
        ("active", 0x7b2b889a): ("1", "1"),
        ("stop", 0x954f1ad8): ("1", "1"),
        ("start", 0xc51a460a): ("W+I", "W+J"),
        ("update", 0x579570bc): ("W+I", "W+J"),
        ("clip", 0xcb3610cf): ("W", "1"),
        ("play_button", 0x8ba258ac): ("1+I", "1+J"),
        ("replay_status", 0x22e05a87): ("log(R+2)+G+W+I", "W+J"),
        ("play", 0xde343a6a): ("1+N+F+B+I", "1+M+Q+J"),
        ("render", 0xd046bc60): ("1+N+F+I", "1+M+J"),
    },
}
