// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! SigMF recordings (<https://sigmf.org>): a `.sigmf-meta` JSON file beside a
//! `.sigmf-data` file of raw samples.

use crate::format::IqFormat;
use rusty_air_sdr_core::{Error, Result};
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};

/// What a `.sigmf-meta` file says.
#[derive(Debug, Clone, PartialEq)]
pub struct SigmfMeta {
    pub format: IqFormat,
    /// `core:sample_rate` (global, else the first capture's).
    pub rate: Option<f64>,
    /// `core:frequency` of the first capture.
    pub center: Option<f64>,
    /// `core:sample_start` of the first capture.
    pub sample_start: u64,
    /// `core:header_bytes`.
    pub header_bytes: u64,
    /// `core:trailing_bytes`.
    pub trailing_bytes: u64,
    /// `core:description`.
    pub description: Option<String>,
    /// `core:dataset` (a data file under another name).
    pub dataset: Option<String>,
}

fn num(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64).filter(|x| x.is_finite())
}

fn count(v: Option<&Value>) -> u64 {
    match num(v) {
        Some(x) if x > 0.0 => x.min(u64::MAX as f64) as u64,
        _ => 0,
    }
}

/// Parses the text of a `.sigmf-meta` file.
pub fn parse_meta(text: &str) -> Result<SigmfMeta> {
    let root: Value = serde_json::from_str(text)
        .map_err(|e| Error::Format(format!("not a valid SigMF meta file: {e}")))?;
    let global = root
        .get("global")
        .filter(|g| g.is_object())
        .ok_or_else(|| Error::Format("SigMF meta has no \"global\" section".into()))?;
    let dt = global
        .get("core:datatype")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Format("SigMF meta has no core:datatype".into()))?;
    let format = IqFormat::from_sigmf_datatype(dt).ok_or_else(|| {
        Error::Unsupported(format!(
            "SigMF datatype \"{dt}\" is not supported (complex cf32, ci16, cu16, ci8, cu8 are)"
        ))
    })?;
    let first = root
        .get("captures")
        .and_then(|c| c.get(0))
        .filter(|c| c.is_object());
    let rate = num(global.get("core:sample_rate"))
        .or_else(|| num(first.and_then(|c| c.get("core:sample_rate"))))
        .filter(|r| *r > 0.0);
    let center = num(first.and_then(|c| c.get("core:frequency")));
    Ok(SigmfMeta {
        format,
        rate,
        center,
        sample_start: count(first.and_then(|c| c.get("core:sample_start"))),
        header_bytes: count(global.get("core:header_bytes")),
        trailing_bytes: count(global.get("core:trailing_bytes")),
        description: global
            .get("core:description")
            .and_then(Value::as_str)
            .map(str::to_owned),
        dataset: global
            .get("core:dataset")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

/// The text of a minimal `.sigmf-meta` file for a recording.
pub fn meta_text(
    format: IqFormat,
    rate: f64,
    center: Option<f64>,
    description: Option<&str>,
) -> String {
    let mut global = serde_json::Map::new();
    global.insert("core:datatype".into(), format.sigmf_datatype().into());
    global.insert("core:sample_rate".into(), rate.into());
    global.insert("core:version".into(), "1.0.0".into());
    global.insert("core:recorder".into(), "RustyAirSDR".into());
    if let Some(d) = description {
        global.insert("core:description".into(), d.into());
    }
    let mut cap = serde_json::Map::new();
    cap.insert("core:sample_start".into(), 0.into());
    if let Some(f) = center {
        cap.insert("core:frequency".into(), f.into());
    }
    let root = serde_json::json!({
        "global": global,
        "captures": [cap],
        "annotations": [],
    });
    serde_json::to_string_pretty(&root).unwrap_or_default()
}

/// True for a path that ends with `.sigmf-meta` or `.sigmf-data` (case ignored).
pub fn is_sigmf_path(p: &Path) -> bool {
    matches!(ext_lower(p).as_deref(), Some("sigmf-meta" | "sigmf-data"))
}

fn ext_lower(p: &Path) -> Option<String> {
    p.extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
}

/// Given either file of a SigMF pair, returns (meta path, data path if the
/// caller named it).
pub fn pair_of(p: &Path) -> (PathBuf, Option<PathBuf>) {
    if ext_lower(p).as_deref() == Some("sigmf-data") {
        (p.with_extension("sigmf-meta"), Some(p.to_path_buf()))
    } else {
        (p.to_path_buf(), None)
    }
}

/// The sample format of a `.sigmf-data` file that has no `.sigmf-meta` beside
/// it, or an empty one (`None`: `p` is another file, or it has one). Older versions wrote the
/// meta file at the end of a recording, so it is missing when the app was
/// ended before. The format is told from the first samples.
pub fn without_meta(p: &Path) -> Option<IqFormat> {
    if ext_lower(p).as_deref() != Some("sigmf-data") || !p.is_file() || has_meta(p) {
        return None;
    }
    let mut head = Vec::new();
    let read = std::fs::File::open(p).and_then(|f| f.take(1 << 16).read_to_end(&mut head));
    Some(read.map_or(IqFormat::Cs8, |_| guess_format(&head)))
}

/// `data` has a `.sigmf-meta` beside it that is not empty.
pub fn has_meta(data: &Path) -> bool {
    has_text(&data.with_extension("sigmf-meta")) || has_text(&data.with_extension("SIGMF-META"))
}

/// A full storage can leave an empty file, or one with zeros only.
fn has_text(p: &Path) -> bool {
    std::fs::read(p).map_or_else(|e| e.kind() != std::io::ErrorKind::NotFound, |b| b.iter().any(|c| *c != 0))
}

/// Which of the four formats of the recorder `head` is in. cf32 has only
/// small finite numbers. For the others: a signal is rarely at the end of the
/// range, so the bytes 112..144 (the ends of a signed byte) are rare in cs8,
/// frequent in cu8 (the middle there), and in cs16 as frequent as any other
/// value in the low bytes but rare in the high ones. Else cs8.
fn guess_format(head: &[u8]) -> IqFormat {
    let (words, _) = head.as_chunks::<4>();
    let small = |x: f32| x == 0.0 || (1e-9..=16.0).contains(&x.abs());
    if !words.is_empty() && words.iter().all(|w| small(f32::from_le_bytes(*w))) && head.iter().any(|b| *b != 0) {
        return IqFormat::Cf32 { big_endian: false };
    }
    let part = |first: usize, step: usize, is: fn(u8) -> bool| {
        let n = head.iter().skip(first).step_by(step).filter(|b| is(**b)).count();
        n as f64 / (head.len() / step).max(1) as f64
    };
    let signed_end = |b: u8| (112..144).contains(&b);
    let unsigned_end = |b: u8| !(16..240).contains(&b);
    // the samples of an 8-bit radio have empty low bytes in cs16
    let empty = |first| part(first, 2, |b| b == 0);
    if empty(0) > 0.99 && empty(1) < 0.9 {
        return IqFormat::Ci16 { big_endian: false };
    }
    let (low, high) = (part(0, 2, signed_end), part(1, 2, signed_end));
    if low > 0.06 && high < 0.5 * low {
        return IqFormat::Ci16 { big_endian: false };
    }
    if part(0, 1, signed_end) > part(0, 1, unsigned_end) {
        return IqFormat::Cu8;
    }
    IqFormat::Cs8
}

/// Finds the data file of a meta file: `core:dataset` beside it, else the
/// `.sigmf-data` of the same name.
pub fn find_data(meta_path: &Path, meta: &SigmfMeta) -> Result<PathBuf> {
    if let Some(ds) = &meta.dataset {
        let p = Path::new(ds);
        let p = if p.is_absolute() {
            p.to_path_buf()
        } else {
            meta_path.parent().unwrap_or(Path::new("")).join(p)
        };
        if p.is_file() {
            return Ok(p);
        }
    }
    for ext in ["sigmf-data", "SIGMF-DATA"] {
        let p = meta_path.with_extension(ext);
        if p.is_file() {
            return Ok(p);
        }
    }
    Err(Error::Format(format!(
        "no IQ data file for {} (expected .sigmf-data or global core:dataset)",
        meta_path.display()
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_typical_meta() {
        let t = r#"{"global":{"core:datatype":"ci16_be","core:sample_rate":2048000,"core:description":"test",
                    "core:header_bytes":16},
                   "captures":[{"core:sample_start":10,"core:frequency":1.09e9}],"annotations":[]}"#;
        let m = parse_meta(t).unwrap();
        assert_eq!(m.format, IqFormat::Ci16 { big_endian: true });
        assert_eq!(m.rate, Some(2_048_000.0));
        assert_eq!(m.center, Some(1.09e9));
        assert_eq!(m.sample_start, 10);
        assert_eq!(m.header_bytes, 16);
        assert_eq!(m.description.as_deref(), Some("test"));
    }

    #[test]
    fn rate_from_capture_and_errors() {
        let m = parse_meta(
            r#"{"global":{"core:datatype":"cu8"},"captures":[{"core:sample_rate":1e6}]}"#,
        )
        .unwrap();
        assert_eq!(m.rate, Some(1e6));
        assert_eq!(m.center, None);
        assert!(matches!(parse_meta("{"), Err(Error::Format(_))));
        assert!(matches!(parse_meta("{}"), Err(Error::Format(_))));
        assert!(matches!(
            parse_meta(r#"{"global":{}}"#),
            Err(Error::Format(_))
        ));
        assert!(matches!(
            parse_meta(r#"{"global":{"core:datatype":"rf32_le"}}"#),
            Err(Error::Unsupported(_))
        ));
        let m = parse_meta(r#"{"global":{"core:datatype":"cf32_le","core:sample_rate":-5},"captures":[{"core:sample_start":-3}]}"#).unwrap();
        assert_eq!(m.rate, None);
        assert_eq!(m.sample_start, 0);
    }

    #[test]
    fn meta_round_trip() {
        let t = meta_text(IqFormat::Cs8, 2.4e6, Some(162e6), Some("AIS"));
        let m = parse_meta(&t).unwrap();
        assert_eq!(m.format, IqFormat::Cs8);
        assert_eq!(m.rate, Some(2.4e6));
        assert_eq!(m.center, Some(162e6));
    }

    #[test]
    fn a_data_file_without_meta_tells_its_format() {
        use rusty_air_sdr_core::Complex32;
        let all = [IqFormat::Cu8, IqFormat::Cs8, IqFormat::Ci16 { big_endian: false }, IqFormat::Cf32 { big_endian: false }];
        // a weak and a strong signal with some noise
        for level in [0.05f32, 0.3, 0.8] {
            let mut r = 1u32;
            let mut noise = || {
                r = r.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (r >> 8) as f32 / (1 << 24) as f32 - 0.5
            };
            let x: Vec<Complex32> = (0..8192)
                .map(|i| Complex32::from_polar(level, i as f32 * 0.37) + Complex32::new(noise(), noise()) * (0.3 * level))
                .collect();
            for f in all {
                let mut b = Vec::new();
                f.encode(&x, &mut b);
                assert_eq!(guess_format(&b), f, "level {level}");
            }
            // the samples of a radio with 8 bits
            let coarse: Vec<Complex32> = x.iter().map(|z| Complex32::new((z.re * 128.0).round() / 128.0, (z.im * 128.0).round() / 128.0)).collect();
            for f in all {
                let mut b = Vec::new();
                f.encode(&coarse, &mut b);
                assert_eq!(guess_format(&b), f, "8 bits, level {level}");
            }
        }
        assert_eq!(guess_format(&[]), IqFormat::Cs8);
        assert_eq!(guess_format(&[0; 4096]), IqFormat::Cs8);
    }

    #[test]
    fn pair() {
        let (m, d) = pair_of(Path::new("/x/rec.sigmf-data"));
        assert_eq!(m, Path::new("/x/rec.sigmf-meta"));
        assert_eq!(d.as_deref(), Some(Path::new("/x/rec.sigmf-data")));
        assert!(is_sigmf_path(Path::new("a.SIGMF-META")));
    }
}
