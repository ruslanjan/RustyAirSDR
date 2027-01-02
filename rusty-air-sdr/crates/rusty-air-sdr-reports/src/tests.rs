// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

use super::*;

#[test]
fn call_order_and_quoting_survive_wire_round_trip() {
    let mut first: CallRow = Default::default();
    first[0] = "2026-01-01T09:03:02.001Z".into();
    first[1] = "tetra".into();
    first[2] = "Red, green".into();
    first[10] = "She said \"yes\".\r\nNext".into();
    first[11] = "café".into();
    let rows = [first, Default::default()];
    let want = concat!(
        "start_utc,mode,name,from,to,length_s,events,state,errors_pct,keep,note,tags\n",
        "2026-01-01T09:03:02.001Z,tetra,\"Red, green\",,,,,,,,\"She said \"\"yes\"\".\r\nNext\",café\n",
        ",,,,,,,,,,,\n"
    );
    assert_eq!(calls_csv(&rows), want);
    assert_eq!(render(&encode(b'C', rows.iter()).unwrap()).unwrap(), want);
    assert_eq!(render(b"C[]").unwrap(), HEADER);
    assert_eq!(calls_csv(&[]), HEADER);
}

#[test]
fn table_order_empty_rows_and_unicode_survive_wire_round_trip() {
    let tables = [
        Arc::new(TableOut {
            key: "internal-key".into(),
            title: "Radio \"A\"".into(),
            columns: vec!["a,b".into(), "Δ".into()],
            rows: vec![vec!["one\r".into(), "two\n".into()], vec![]],
        }),
        Arc::new(TableOut {
            title: "B".into(),
            ..TableOut::default()
        }),
    ];
    let want = "\"Radio \"\"A\"\"\"\n\"a,b\",Δ\n\"one\r\",\"two\n\"\n\n\nB\n\n";
    let wire = encode_tables(&tables).unwrap();
    assert!(!std::str::from_utf8(&wire).unwrap().contains("internal-key"));
    assert_eq!(tables_csv(&tables), want);
    assert_eq!(render(&wire).unwrap(), want);
    assert_eq!(render(b"T[]").unwrap(), "");
    assert_eq!(tables_csv(&[]), "");
}

#[test]
fn reject_invalid_kinds_and_partial_rows() {
    for payload in [
        &b""[..],
        b"X[]",
        b"C[[]]",
        b"C[]x",
        b"T[1]",
        b"T[[\"missing rows\",[]]]",
        b"C[[\"\\u0000\"]]",
        b"T[\xff]",
    ] {
        assert!(render(payload).is_err());
    }
}

#[test]
fn client_stops_before_opening_a_socket_for_oversize_export() {
    let mut row: CallRow = Default::default();
    row[0] = "x".repeat(API.max_request);
    assert!(encode(b'C', [row].iter()).unwrap_err().contains("4 MiB"));
    let mut body = Request(vec![]);
    body.write_all(&vec![0; API.max_request]).unwrap();
    assert!(body.write_all(&[1]).is_err());
    assert_eq!(body.0.len(), API.max_request);
}
