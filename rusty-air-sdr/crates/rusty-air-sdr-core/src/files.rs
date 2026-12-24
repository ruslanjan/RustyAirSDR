// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Writing files so that a full storage, a crash or a power cut does not
//! damage what they held before.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Write a file whole or not at all: the data goes to a temporary file in
/// the same folder and to the disk, then that file replaces the old one.
/// After an error the old file is as it was. Each call has its own temporary
/// file, so two writers of one file cannot mix their data.
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    // a link stays a link: the file that it points to is replaced
    let linked = std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink());
    let target = if linked { std::fs::canonicalize(path)? } else { path.to_owned() };
    let dir = target.parent().filter(|d| !d.as_os_str().is_empty());
    if let Some(dir) = dir {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = target.as_os_str().to_owned();
    tmp.push(format!(".{}-{}.tmp", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
    let tmp = PathBuf::from(tmp);
    let res = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        // a private file stays private
        #[cfg(unix)]
        if let Ok(old) = std::fs::metadata(&target) {
            let _ = f.set_permissions(old.permissions());
        }
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, &target)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return res;
    }
    // the new name of the file must be on the disk too; not every file system can do this
    #[cfg(unix)]
    if let Some(d) = dir.and_then(|d| std::fs::File::open(d).ok()) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// The temporary files of saves that did not get their name
/// (`app.ron.<process>-<n>.tmp`): a crash, a power cut, or Android ended the
/// app first.
pub fn unfinished(path: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else { return Vec::new() };
    let start = format!("{}.", name.to_string_lossy());
    let ours = |n: &str| n.strip_prefix(&start).is_some_and(|r| r.ends_with(".tmp") && r.starts_with(|c: char| c.is_ascii_digit()));
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| ours(&e.file_name().to_string_lossy())).map(|e| e.path()).collect()
}

/// Removes the temporary files of `path` that no running save can still use.
pub fn remove_unfinished(path: &Path) {
    for p in unfinished(path) {
        // a time to come: the clock was wrong
        let age = std::fs::metadata(&p).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        if age.is_none_or(|a| a.as_secs() >= 60) {
            let _ = std::fs::remove_file(&p);
        }
    }
}

/// Read a file, and try again for half a second when it is there but another
/// program holds it (common on Windows).
pub fn read_patiently(path: &Path) -> std::io::Result<Vec<u8>> {
    for _ in 0..5 {
        match std::fs::read(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => std::thread::sleep(std::time::Duration::from_millis(100)),
            r => return r,
        }
    }
    std::fs::read(path)
}

/// Add one line (without its line break) to the end of a text file, which is
/// made when it is missing. When an earlier write was cut inside a line, that
/// line is ended first, so only the cut line is lost and not this one.
pub fn append_line(path: &Path, line: &[u8]) -> std::io::Result<()> {
    let mut f = std::fs::OpenOptions::new().create(true).read(true).append(true).open(path)?;
    let mut buf = Vec::with_capacity(line.len() + 2);
    if f.metadata()?.len() > 0 {
        let mut last = [0u8; 1];
        f.seek(SeekFrom::End(-1))?;
        f.read_exact(&mut last)?;
        if last[0] != b'\n' {
            buf.push(b'\n');
        }
    }
    buf.extend_from_slice(line);
    buf.push(b'\n');
    f.write_all(&buf)
}

/// Keep a damaged file under a second name, `<name>.corrupt`, before a save
/// replaces it. The file itself stays: until a save works, the next start
/// finds the same file. None when that did not work.
pub fn set_aside(path: &Path) -> Option<PathBuf> {
    let same = |to: &Path| matches!((std::fs::read(path), std::fs::read(to)), (Ok(a), Ok(b)) if a == b);
    let name = |end: &str| {
        let mut to = path.as_os_str().to_owned();
        to.push(end);
        PathBuf::from(to)
    };
    // an earlier damaged file is not replaced, but there are not more than three
    let names = [name(".corrupt"), name(".corrupt-2"), name(".corrupt-3")];
    let to = names.iter().find(|n| !n.exists() || same(n)).unwrap_or(&names[2]);
    if to.exists() {
        if same(to) {
            return Some(to.clone());
        }
        std::fs::remove_file(to).ok()?;
    }
    // a second name needs no free space; not every file system has them
    if std::fs::hard_link(path, to).is_err()
        && let Err(_) = std::fs::copy(path, to)
    {
        let _ = std::fs::remove_file(to);
        return None;
    }
    Some(to.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rusty-air-sdr-files-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn names(d: &Path) -> Vec<String> {
        let mut v: Vec<_> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[test]
    fn a_failed_write_keeps_the_old_file() {
        let d = dir("fail");
        let p = d.join("a.json");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"two");
        // the rename fails: a folder is in the place of the file
        let q = d.join("b.json");
        std::fs::create_dir_all(q.join("x")).unwrap();
        assert!(write_atomic(&q, b"data").is_err());
        assert_eq!(names(&d), ["a.json", "b.json"], "no temporary file is left");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn writers_of_one_file_do_not_mix_their_data() {
        let d = dir("many");
        let p = d.join("a.json");
        std::thread::scope(|s| {
            for n in 0..8u8 {
                let p = &p;
                s.spawn(move || (0..20).for_each(|_| write_atomic(p, &vec![b'0' + n; 50_000]).unwrap()));
            }
        });
        let got = std::fs::read(&p).unwrap();
        assert!(got.len() == 50_000 && got.iter().all(|b| *b == got[0]));
        assert_eq!(names(&d), ["a.json"]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_and_the_permissions_stay() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("link");
        let (real, link) = (d.join("real"), d.join("link"));
        std::fs::write(&real, "old").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_atomic(&link, b"new").unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read(&real).unwrap(), b"new");
        assert_eq!(std::fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_line_after_a_cut_line_is_not_lost() {
        let d = dir("lines");
        let p = d.join("a.jsonl");
        append_line(&p, b"{\"a\":1}").unwrap();
        std::fs::write(&p, "{\"a\":1}\n{\"a\":").unwrap();
        append_line(&p, b"{\"a\":3}").unwrap();
        append_line(&p, b"{\"a\":4}").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{\"a\":1}\n{\"a\":\n{\"a\":3}\n{\"a\":4}\n");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_bad_file_is_kept() {
        let d = dir("aside");
        let p = d.join("a.json");
        assert!(set_aside(&p).is_none());
        std::fs::write(&p, "bad").unwrap();
        assert_eq!(set_aside(&p), Some(d.join("a.json.corrupt")));
        assert_eq!(set_aside(&p), Some(d.join("a.json.corrupt")), "the same file has one copy");
        // the save after it does not change the copy, and the next damaged file has its own
        write_atomic(&p, b"good").unwrap();
        assert_eq!(std::fs::read(d.join("a.json.corrupt")).unwrap(), b"bad");
        assert_eq!(set_aside(&p), Some(d.join("a.json.corrupt-2")));
        assert_eq!(names(&d), ["a.json", "a.json.corrupt", "a.json.corrupt-2"]);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
