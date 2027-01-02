// SPDX-License-Identifier: GPL-3.0-or-later

//! One request per local connection. No discovery, retries, or public listener.
//! The fixed service/version prefix is checked before dispatch in both directions.
use serde::{Serialize, de::DeserializeOwned};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::num::NonZeroU16;
use std::time::{Duration, Instant};

const IO: Duration = Duration::from_secs(5);

pub struct Protocol {
    pub magic: [u8; 4],
    pub max_request: usize,
    pub max_reply: usize,
    pub timeout: Duration,
}

pub fn configured_port(name: &str) -> Result<Option<NonZeroU16>, String> {
    std::env::var_os(name)
        .map(|value| {
            value
                .to_str()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| format!("{name} must be a port from 1 to 65535"))
        })
        .transpose()
}

fn remaining(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|t| !t.is_zero())
        .ok_or(io::ErrorKind::TimedOut.into())
}

fn fill(socket: &mut TcpStream, mut dst: &mut [u8], deadline: Instant) -> io::Result<()> {
    while !dst.is_empty() {
        socket.set_read_timeout(Some(remaining(deadline)?))?;
        let n = socket.read(dst)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        dst = &mut dst[n..];
    }
    Ok(())
}

impl Protocol {
    fn read(&self, socket: &mut TcpStream, limit: usize, timeout: Duration) -> io::Result<Vec<u8>> {
        let end = Instant::now() + timeout;
        let mut header = [0; 8];
        fill(socket, &mut header, end)?;
        let size = u32::from_le_bytes(header[4..].try_into().unwrap()) as usize;
        if header[..4] != self.magic || size > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "wrong service, version or frame size",
            ));
        }
        let mut bytes = vec![0; size];
        fill(socket, &mut bytes, end)?;
        Ok(bytes)
    }

    fn write(&self, socket: &mut TcpStream, body: &[u8], limit: usize) -> io::Result<()> {
        if body.len() > limit || body.len() > u32::MAX as usize {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "frame too large",
            ));
        }
        let end = Instant::now() + IO;
        for mut src in [&self.magic[..], &(body.len() as u32).to_le_bytes(), body] {
            while !src.is_empty() {
                socket.set_write_timeout(Some(remaining(end)?))?;
                let n = socket.write(src)?;
                if n == 0 {
                    return Err(io::ErrorKind::WriteZero.into());
                }
                src = &src[n..];
            }
        }
        Ok(())
    }

    /// Blocking. Call only from a worker.
    pub fn request<T: DeserializeOwned>(&self, port: NonZeroU16, body: &[u8]) -> Result<T, String> {
        let send = || -> io::Result<Vec<u8>> {
            let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port.get()));
            let mut socket = TcpStream::connect_timeout(&addr, IO)?;
            socket.set_nodelay(true)?;
            self.write(&mut socket, body, self.max_request)?;
            self.read(&mut socket, self.max_reply, self.timeout)
        };
        let bytes = send().map_err(|e| format!("Local service on port {port}: {e}"))?;
        serde_json::from_slice::<Result<T, String>>(&bytes)
            .map_err(|e| format!("Invalid service reply: {e}"))?
    }

    fn handle<T: Serialize>(
        &self,
        mut socket: TcpStream,
        run: &impl Fn(&[u8]) -> Result<T, String>,
    ) -> io::Result<()> {
        let input = self.read(&mut socket, self.max_request, IO)?;
        let mut reply = serde_json::to_vec(&run(&input))?;
        if reply.len() > self.max_reply {
            reply = serde_json::to_vec(&Result::<(), _>::Err("service result too large"))?;
        }
        self.write(&mut socket, &reply, self.max_reply)
    }

    /// Serial admission bounds concurrent memory and avoids a thread per connection.
    pub fn serve<T: Serialize>(
        &self,
        port: u16,
        run: impl Fn(&[u8]) -> Result<T, String>,
    ) -> io::Result<()> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        println!("{}", listener.local_addr()?);
        io::stdout().flush()?;
        for stream in listener.incoming() {
            let stream = match stream {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::Interrupted
                            | io::ErrorKind::ConnectionAborted
                            | io::ErrorKind::ConnectionReset
                    ) =>
                {
                    continue;
                }
                other => other?,
            };
            if let Err(e) = self.handle(stream, &run) {
                eprintln!("Dropped request: {e}");
            }
        }
        Ok(())
    }
}

/// Command-line entry point shared by the standalone services.
pub fn run(name: &str, serve: fn(u16) -> io::Result<()>) -> io::Result<()> {
    let mut args = std::env::args().skip(1);
    let arg = args.next();
    let usage = format!("Usage: {name} PORT [--managed] (0 selects a free loopback port)");
    if matches!(arg.as_deref(), Some("-h" | "--help")) {
        println!("{usage}");
        println!("With --managed, the service exits when the launcher closes its stdin pipe.");
        println!("Based on OnAir by Kristijonas Adomaitis - https://on-air.dev");
        println!("OnAir contributors: https://github.com/adswill/OnAir/blob/main/CONTRIBUTORS.md");
        return Ok(());
    }
    let managed = args.next();
    let port = arg
        .and_then(|s| s.parse().ok())
        .filter(|_| matches!(managed.as_deref(), None | Some("--managed")))
        .filter(|_| args.next().is_none())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, usage))?;
    if managed.is_some() {
        // Only the launcher has the write end. EOF also covers a launcher
        // crash, including while the server is blocked in accept().
        std::thread::Builder::new()
            .name("service-owner".into())
            .spawn(|| {
                let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
                std::process::exit(0);
            })?;
    }
    serve(port)
}

#[cfg(test)]
mod tests {
    use super::*;
    const TEST: Protocol = Protocol {
        magic: *b"TST1",
        max_request: 4,
        max_reply: 128,
        timeout: IO,
    };

    #[test]
    fn rejects_wrong_versions_oversize_and_truncated_frames_before_dispatch() {
        for header in [
            *b"TST2\0\0\0\0",
            *b"TST1\xff\xff\xff\xff",
            *b"TST1\x01\0\0\0",
        ] {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            client.write_all(&header).unwrap();
            drop(client);
            assert!(
                TEST.handle(listener.accept().unwrap().0, &|_| -> Result<(), String> {
                    panic!()
                })
                .is_err()
            );
        }
    }

    #[test]
    fn stalled_response_times_out() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = NonZeroU16::new(listener.local_addr().unwrap().port()).unwrap();
        let short = Protocol {
            timeout: Duration::from_millis(40),
            ..TEST
        };
        assert!(short.request::<()>(port, b"").is_err());
    }
}
