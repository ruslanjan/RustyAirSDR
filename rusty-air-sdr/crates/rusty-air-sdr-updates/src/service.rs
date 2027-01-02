// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Release, fetch, newest_release, parse_version};
use rusty_air_sdr_ipc::{Protocol, configured_port};
use std::time::Duration;

const API: Protocol = Protocol {
    magic: *b"UPD1",
    max_request: 0,
    max_reply: 4096,
    timeout: Duration::from_secs(25),
};

fn lookup() -> Result<Option<Release>, String> {
    newest_release(&fetch()?)
}

// Keep the destination under the client's control even with a stray local listener.
fn release((tag, prerelease): (String, bool)) -> Result<Release, String> {
    if tag.len() > 128
        || !tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".+-_".contains(&b))
        || parse_version(&tag).is_none()
    {
        return Err("Invalid release tag".into());
    }
    Ok(Release {
        url: format!("{}/tag/{tag}", rusty_air_sdr_core::RELEASES_URL),
        tag,
        prerelease,
    })
}

pub fn latest() -> Result<Option<Release>, String> {
    match configured_port("RUSTYAIRSDR_UPDATES_PORT")? {
        None => lookup(),
        Some(port) => latest_at(port),
    }
}

fn latest_at(port: std::num::NonZeroU16) -> Result<Option<Release>, String> {
    API.request::<Option<(String, bool)>>(port, &[])?
        .map(release)
        .transpose()
}

pub fn serve(port: u16) -> std::io::Result<()> {
    API.serve(port, |_| Ok(lookup()?.map(|r| (r.tag, r.prerelease))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_protocol_with_no_external_requests() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = std::num::NonZeroU16::new(listener.local_addr().unwrap().port()).unwrap();
        let worker = std::thread::spawn(move || {
            for response in [
                r#"{"Ok":["v0.2.60",false]}"#,
                r#"{"Ok":null}"#,
                r#"{"Ok":["v1-../",true]}"#,
                r#"{"Err":"offline"}"#,
            ] {
                let (mut socket, _) = listener.accept().unwrap();
                let mut request = [0; 8];
                socket.read_exact(&mut request).unwrap();
                assert_eq!(&request, b"UPD1\0\0\0\0");
                socket.write_all(b"UPD1").unwrap();
                socket
                    .write_all(&(response.len() as u32).to_le_bytes())
                    .unwrap();
                socket.write_all(response.as_bytes()).unwrap();
            }
        });
        assert_eq!(latest_at(port).unwrap().unwrap().tag, "v0.2.60");
        assert_eq!(latest_at(port), Ok(None));
        assert!(latest_at(port).is_err());
        assert_eq!(latest_at(port), Err("offline".into()));
        worker.join().unwrap();
    }

    #[test]
    fn client_owns_destination() {
        for tag in ["v1.2-/../other", "v1.2-?redirect", "v1.2-#file", "dev"] {
            assert!(release((tag.to_owned(), false)).is_err());
        }
        let r = release(("v0.2.60-rc1".into(), true)).unwrap();
        assert_eq!(
            r.url,
            "https://github.com/ruslanjan/RustyAirSDR/releases/tag/v0.2.60-rc1"
        );
        assert!(r.prerelease);
    }
}
