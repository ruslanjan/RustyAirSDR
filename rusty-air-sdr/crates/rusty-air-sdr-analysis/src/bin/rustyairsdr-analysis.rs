// SPDX-License-Identifier: GPL-3.0-or-later

fn main() -> std::io::Result<()> {
    rusty_air_sdr_ipc::run(env!("CARGO_BIN_NAME"), rusty_air_sdr_analysis::serve)
}
