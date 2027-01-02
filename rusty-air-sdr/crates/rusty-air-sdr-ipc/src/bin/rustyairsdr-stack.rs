// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Run the local services beside one desktop session. Each child binds its
//! own port before announcing it, so concurrent sessions can coexist.

use std::io::{self, BufRead, BufReader, Read};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::Path;
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const SERVICES: [(&str, &str); 3] = [
    ("rustyairsdr-analysis", "RUSTYAIRSDR_ANALYSIS_PORT"),
    ("rustyairsdr-updates", "RUSTYAIRSDR_UPDATES_PORT"),
    ("rustyairsdr-reports", "RUSTYAIRSDR_REPORTS_PORT"),
];

// Dropping a std::process::Child alone leaves it running. Keep a guard
// from spawn onwards, including during a failed or stalled startup.
struct Service(Child);

impl Drop for Service {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn address(pipe: impl Read) -> io::Result<SocketAddrV4> {
    let mut line = String::new();
    BufReader::new(pipe.take(64)).read_line(&mut line)?;
    line.strip_suffix('\n')
        .and_then(|s| s.trim_end_matches('\r').parse::<SocketAddrV4>().ok())
        .filter(|a| *a.ip() == Ipv4Addr::LOCALHOST && a.port() != 0)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid service address"))
}

fn sibling(launcher: &Path, name: &str) -> Command {
    Command::new(launcher.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
}

fn start(mut command: Command) -> io::Result<(Service, SocketAddrV4)> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut service = Service(
        command
            .args(["0", "--managed"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let pipe = service
        .0
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("missing service pipe"))?;
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("service-ready".into())
        .spawn(move || {
            let _ = tx.send(address(pipe));
        })?;
    let addr = rx
        .recv_timeout(Duration::from_secs(10))
        .map_err(|e| match e {
            mpsc::RecvTimeoutError::Timeout => {
                io::Error::new(io::ErrorKind::TimedOut, "service startup timed out")
            }
            mpsc::RecvTimeoutError::Disconnected => io::Error::other("service startup failed"),
        })??;
    Ok((service, addr))
}

fn main() -> io::Result<ExitCode> {
    let mut args = std::env::args_os().skip(1).peekable();
    let first = args.peek().and_then(|s| s.to_str());
    if matches!(first, Some("-h" | "--help")) {
        println!("Usage: rustyairsdr-stack [--check | [--] APP_ARGS...]");
        println!("Starts local analysis, update and CSV services for the desktop app.");
        println!(
            "Use on a trusted computer. Services accept unauthenticated loopback connections."
        );
        println!("--check starts and stops all three listeners without opening the app.");
        println!("Based on OnAir by Kristijonas Adomaitis - https://on-air.dev");
        println!("OnAir contributors: https://github.com/adswill/OnAir/blob/main/CONTRIBUTORS.md");
        return Ok(ExitCode::SUCCESS);
    }
    let check = first == Some("--check");
    if check || first == Some("--") {
        args.next();
    }
    if check && args.peek().is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--check takes no arguments",
        ));
    }
    let launcher = std::env::current_exe()?;
    let mut app = sibling(&launcher, "rustyairsdr");
    let mut services = Vec::new();
    for (name, key) in SERVICES {
        let (service, addr) = start(sibling(&launcher, name))
            .map_err(|e| io::Error::new(e.kind(), format!("Cannot start {name}. {e}")))?;
        services.push((name, service));
        app.env(key, addr.port().to_string());
        println!("{name} listening on {addr}");
    }
    for (name, service) in &mut services {
        if let Some(status) = service.0.try_wait()? {
            return Err(io::Error::other(format!(
                "{name} exited during startup ({status})"
            )));
        }
    }
    if check {
        return Ok(ExitCode::SUCCESS);
    }
    let status = app
        .args(args)
        .status()
        .map_err(|e| io::Error::new(e.kind(), format!("Cannot start rustyairsdr. {e}")))?;
    Ok(status
        .code()
        .and_then(|s| u8::try_from(s).ok())
        .unwrap_or(1)
        .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_a_complete_local_endpoint() {
        for input in ["127.0.0.1:47123\n", "127.0.0.1:47123\r\n"] {
            assert_eq!(address(input.as_bytes()).unwrap().port(), 47123);
        }
        for input in [
            "",
            "127.0.0.1:0\n",
            "0.0.0.0:47\n",
            "127.0.0.1:47",
            "127.0.0.1:65536\n",
        ] {
            assert!(address(input.as_bytes()).is_err());
        }
        assert!(address(format!("127.0.0.1:47{}\n", "\r".repeat(80)).as_bytes()).is_err());
    }
}
