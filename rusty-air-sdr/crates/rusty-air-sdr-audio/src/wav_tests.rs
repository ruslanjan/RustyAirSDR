// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the WAV writer and reader.

use super::*;
use std::io::Cursor;

#[test]
fn write_and_read_back() {
    let dir = std::env::temp_dir().join(format!("rusty-air-sdr-wav-{}", std::process::id()));
    let p = dir.join("a.wav");
    let mut w = WavWriter::create(&p, 8000, 2).unwrap();
    let x: Vec<f32> = (0..16000)
        .map(|i| ((i / 2) as f32 * 0.01).sin() * 0.5)
        .collect();
    w.write_f32(&x).unwrap();
    assert_eq!(w.frames(), 8000);
    w.finish().unwrap();
    let a = read_wav(&p).unwrap();
    assert_eq!((a.rate, a.channels, a.frames()), (8000, 2, 8000));
    for (u, v) in x.iter().zip(&a.samples) {
        assert!((u - v).abs() < 1.0 / 16000.0);
    }
    let h = wav_info(&p).unwrap();
    assert!((h.seconds() - 1.0).abs() < 1e-9);
    assert_eq!(std::fs::metadata(&p).unwrap().len(), 44 + 32000);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn header_is_true_while_writing() {
    let mut w = WavWriter::new(Cursor::new(Vec::new()), 1000, 1).unwrap();
    w.write_i16(&[1; 1500]).unwrap(); // more than a second: synced
    let bytes = w.out.get_ref().clone();
    assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 3000);
}

#[test]
fn a_failed_sync_leaves_a_true_header() {
    let dir = std::env::temp_dir().join(format!("rusty-air-sdr-wav-cut-{}", std::process::id()));
    let p = dir.join("a.wav");
    let mut w = WavWriter::create(&p, 1000, 1).unwrap();
    w.write_i16(&[7; 1500]).unwrap();
    w.sync_file().unwrap();
    // this second goes into the cache with a new header, then the sync fails
    w.write_i16(&[8; 1200]).unwrap();
    // and this stays in the buffer until the drop
    w.out.write_all(&[9; 100]).unwrap();
    w.cut();
    let bytes = std::fs::read(&p).unwrap();
    assert_eq!(bytes.len(), 44 + 3000);
    assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 3000);
    assert!(bytes[44..].chunks(2).all(|b| b == [7, 0]));
    drop(w);
    let bytes = std::fs::read(&p).unwrap();
    assert!(bytes.len() == 3044 && bytes[44..].chunks(2).all(|b| b == [7, 0]));
    assert_eq!(wav_info(&p).unwrap().data_len, 3000);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn clip_and_nan() {
    assert_eq!(to_i16(2.0), 32767);
    assert_eq!(to_i16(-2.0), -32767);
    assert_eq!(to_i16(f32::NAN), 0);
}

#[test]
fn reads_float_and_odd_chunks() {
    // a LIST chunk of odd size before data, float samples
    let mut v = Vec::new();
    v.extend_from_slice(b"RIFF\0\0\0\0WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&3u16.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&48000u32.to_le_bytes());
    v.extend_from_slice(&192000u32.to_le_bytes());
    v.extend_from_slice(&4u16.to_le_bytes());
    v.extend_from_slice(&32u16.to_le_bytes());
    v.extend_from_slice(b"LIST\x03\0\0\0abc\0");
    v.extend_from_slice(b"data");
    v.extend_from_slice(&8u32.to_le_bytes());
    v.extend_from_slice(&0.5f32.to_le_bytes());
    v.extend_from_slice(&f32::NAN.to_le_bytes());
    let len = v.len() as u64;
    let h = parse_header(&mut Cursor::new(&v), len).unwrap();
    assert!(h.float);
    let s = decode(&v[h.data_start as usize..], &h);
    assert_eq!(s, vec![0.5, 0.0]);
}

#[test]
fn bad_files_do_not_panic() {
    for data in [
        &b""[..],
        b"RIFF",
        b"RIFF\0\0\0\0WAVE",
        b"RIFF\0\0\0\0WAVEdata\xff\xff\xff\xff",
    ] {
        assert!(parse_header(&mut Cursor::new(data), data.len() as u64).is_err());
    }
}

#[test]
fn nth_names() {
    assert_eq!(
        nth_path(Path::new("/a/b.wav"), 1),
        PathBuf::from("/a/b.wav")
    );
    assert_eq!(
        nth_path(Path::new("/a/b.wav"), 3),
        PathBuf::from("/a/b_3.wav")
    );
    assert_eq!(nth_path(Path::new("/a/b"), 2), PathBuf::from("/a/b_2"));
}
