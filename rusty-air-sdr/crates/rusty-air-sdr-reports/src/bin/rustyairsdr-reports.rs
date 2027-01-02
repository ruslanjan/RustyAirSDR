// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

fn main() -> std::io::Result<()> {
    rusty_air_sdr_ipc::run(env!("CARGO_BIN_NAME"), rusty_air_sdr_reports::serve)
}
