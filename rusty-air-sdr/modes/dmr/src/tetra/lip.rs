// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The TETRA Location Information Protocol (ETSI TS 100 392-18-1, SDS protocol identifier 0x0A): the short location
//! report (PDU type 0) and the long location report (PDU type 1, extension 3) with their position, speed, heading,
//! altitude and the reason for sending. After core/src/tetra/tetra_sds.cpp.

/// A bounds-checked reader of one bit per byte: a read past `end` marks it failed and gives 0.
pub(super) struct Rd<'a> {
    pub b: &'a [u8],
    pub p: usize,
    pub end: usize,
    pub bad: bool,
}

impl<'a> Rd<'a> {
    pub fn new(b: &'a [u8], p: usize, end: usize) -> Self {
        Rd {
            b,
            p,
            end: end.min(b.len()),
            bad: false,
        }
    }
    pub fn get(&mut self, n: usize) -> u64 {
        if self.bad || self.p + n > self.end {
            self.bad = true;
            return 0;
        }
        let mut v = 0u64;
        for i in 0..n {
            v = v << 1 | u64::from(self.b[self.p + i] & 1);
        }
        self.p += n;
        v
    }
    pub fn left(&self) -> usize {
        if self.bad {
            0
        } else {
            self.end.saturating_sub(self.p)
        }
    }
}

/// One location report.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lip {
    /// 0 short report, 1 long report.
    pub long: bool,
    /// Location shape of a long report (0 no location, 1 point, ... 10 point and position error).
    pub shape: u8,
    pub lat: f64,
    pub lon: f64,
    /// The report holds a position (a long report with shape 0 does not).
    pub has_pos: bool,
    /// Horizontal speed in km/h.
    pub speed_kmh: Option<f64>,
    /// Vertical speed in km/h, up positive.
    pub vert_kmh: Option<f64>,
    /// Direction of travel, degrees from north.
    pub heading_deg: Option<u32>,
    pub alt_m: Option<f64>,
    /// Horizontal position uncertainty or position error, metres.
    pub error_m: Option<f64>,
    /// Reason for sending (table 6.103 of TS 100 392-18-1).
    pub reason: Option<u8>,
    /// Time elapsed since the fix (0 < 5 s, 1 < 5 min, 2 < 30 min, 3 unknown).
    pub time_elapsed: Option<u8>,
    /// Time of position: day, hour, minute, second (UTC).
    pub time_of_pos: Option<(u8, u8, u8, u8)>,
    /// The terminal that reports (type 5 element "location message reference"/"terminal or location identification").
    pub terminal_issi: Option<u32>,
    pub status: Option<u16>,
}

const ERR_M: [f64; 8] = [2.0, 20.0, 200.0, 2000.0, 20000.0, 200000.0, 1000000.0, -1.0];

fn signed(v: u64, n: u32) -> i64 {
    if v & (1 << (n - 1)) != 0 {
        v as i64 - (1i64 << n)
    } else {
        v as i64
    }
}

fn speed(k: u64) -> Option<f64> {
    match k {
        127 => None,
        0..=28 => Some(k as f64),
        _ => Some(16.0 * 1.038f64.powi(k as i32 - 13)),
    }
}

fn horiz_unc_m(k: u64) -> Option<f64> {
    (k < 63).then(|| 5.0 * 1.2f64.powi(k as i32) - 4.0)
}

fn altitude_m(v: u64) -> Option<f64> {
    match v {
        1..=1201 => Some(-200.0 + (v - 1) as f64),
        1202..=1926 => Some(1000.0 + 2.0 * (v - 1201) as f64),
        1927..=2047 => Some(2450.0 + 75.0 * (v - 1926) as f64),
        _ => None,
    }
}

fn point(r: &mut Rd, o: &mut Lip) {
    let lo = signed(r.get(25), 25);
    let la = signed(r.get(24), 24);
    o.lon = lo as f64 * 360.0 / f64::from(1 << 25);
    o.lat = la as f64 * 180.0 / f64::from(1 << 24);
}

/// The text of a reason for sending, or "" for one without a name.
pub fn reason_text(r: u8) -> &'static str {
    const T: [&str; 33] = [
        "powered on",
        "powered off",
        "emergency",
        "push-to-talk",
        "status",
        "transmit inhibit on",
        "transmit inhibit off",
        "system access (TMO)",
        "DMO on",
        "enter service",
        "service loss",
        "cell reselection",
        "low battery",
        "connected to car kit",
        "disconnected from car kit",
        "transfer initialisation",
        "arrival at destination",
        "arrival at a defined location",
        "approaching a defined location",
        "SDS type 1 entered",
        "user application",
        "lost location",
        "regained location",
        "leaving point",
        "ambience listening",
        "start of temporary reporting",
        "return to normal reporting",
        "call setup type 1",
        "call setup type 2",
        "positioning device on",
        "positioning device off",
        "",
        "response to immediate request",
    ];
    match r {
        0..=32 => T[r as usize],
        129 => "maximum reporting interval",
        130 => "maximum reporting distance",
        _ => "",
    }
}

/// The name of a long report's location shape.
pub fn shape_text(s: u8) -> &'static str {
    const T: [&str; 11] = [
        "no location",
        "point",
        "circle",
        "ellipse",
        "point with altitude",
        "circle with altitude",
        "ellipse with altitude",
        "circle with altitude and uncertainty",
        "ellipse with altitude and uncertainty",
        "arc",
        "point and position error",
    ];
    T.get(s as usize).copied().unwrap_or("")
}

fn short(r: &mut Rd) -> Option<Lip> {
    if r.left() < 76 || r.get(2) != 0 {
        return None;
    }
    let mut o = Lip {
        time_elapsed: Some(r.get(2) as u8),
        ..Lip::default()
    };
    point(r, &mut o);
    let e = ERR_M[r.get(3) as usize];
    o.error_m = (e >= 0.0).then_some(e);
    o.speed_kmh = speed(r.get(7));
    let d = r.get(4);
    // 16 points of the compass, 15: north-north-west
    o.heading_deg = Some((d as f64 * 22.5).round() as u32);
    let add_type = r.get(1);
    let data = r.get(8) as u8;
    if add_type == 0 {
        o.reason = Some(data);
    }
    o.has_pos = !r.bad && o.lat.abs() <= 90.0 && o.lon.abs() <= 180.0;
    o.has_pos.then_some(o)
}

fn long(r: &mut Rd) -> Option<Lip> {
    if r.get(2) != 1 || r.get(4) != 3 {
        return None; // PDU type 1, extension 3: long location report
    }
    let mut o = Lip {
        long: true,
        ..Lip::default()
    };
    match r.get(2) {
        0 => {}
        1 => o.time_elapsed = Some(r.get(2) as u8),
        2 => {
            let (d, h, m, s) = (r.get(5), r.get(5), r.get(6), r.get(6));
            if (1..=31).contains(&d) && h <= 23 && m <= 59 && s <= 59 {
                o.time_of_pos = Some((d as u8, h as u8, m as u8, s as u8));
            }
        }
        _ => return None, // reserved time type
    }
    let shape = r.get(4) as u8;
    o.shape = shape;
    let alt = |r: &mut Rd, o: &mut Lip| {
        r.get(1); // altitude type: above the WGS84 ellipsoid or above sea level
        o.alt_m = altitude_m(r.get(11));
    };
    let conf = |r: &mut Rd| {
        r.get(3);
    };
    match shape {
        0 => {}
        1 => point(r, &mut o),
        2 => {
            point(r, &mut o);
            o.error_m = horiz_unc_m(r.get(6));
        }
        3 | 6 | 8 => {
            point(r, &mut o);
            o.error_m = horiz_unc_m(r.get(6)); // semi-major axis
            r.get(6); // semi-minor axis
            r.get(8); // angle
            if shape >= 6 {
                alt(r, &mut o);
            }
            if shape == 8 {
                r.get(3); // altitude uncertainty
            }
            conf(r);
        }
        4 => {
            point(r, &mut o);
            alt(r, &mut o);
        }
        5 => {
            point(r, &mut o);
            o.error_m = horiz_unc_m(r.get(6));
            alt(r, &mut o);
        }
        7 => {
            point(r, &mut o);
            o.error_m = horiz_unc_m(r.get(6));
            alt(r, &mut o);
            r.get(3);
        }
        9 => {
            point(r, &mut o);
            r.get(16); // inner radius
            o.error_m = Some(2.0 * r.get(16) as f64); // outer radius
            r.get(8);
            r.get(8);
            conf(r);
        }
        10 => {
            point(r, &mut o);
            let e = ERR_M[r.get(3) as usize];
            o.error_m = (e >= 0.0).then_some(e);
        }
        _ => return None, // reserved shape
    }
    let vt = r.get(3);
    const VBITS: [usize; 8] = [0, 7, 10, 15, 21, 15, 21, 32];
    if r.left() < VBITS[vt as usize] {
        return None;
    }
    if vt != 0 {
        o.speed_kmh = speed(r.get(7));
        if matches!(vt, 2 | 4 | 6 | 7) {
            r.get(3);
        }
        if matches!(vt, 3 | 4 | 7) {
            let sign = r.get(1);
            o.vert_kmh = speed(r.get(7)).map(|v| if sign == 1 { -v } else { v });
            if vt != 3 {
                r.get(3);
            }
        }
        if vt >= 5 {
            o.heading_deg = Some(((r.get(8) as f64 * 360.0 / 256.0).round() as u32) % 360);
            if vt >= 6 {
                r.get(3);
            }
        }
    }
    r.get(1); // acknowledgement request
    let add_type = r.get(1);
    let add = r.get(8) as u8;
    if r.bad {
        return None;
    }
    if add_type == 0 {
        o.reason = Some(add);
    }
    // type 5 elements: identifier 5, length 6 (0: a 7 bit extension counts octets from 8), the data
    while r.left() >= 11 {
        let id = r.get(5);
        let mut len = r.get(6) as usize;
        if len == 0 {
            len = (r.get(7) as usize + 7) * 8;
        }
        if r.bad || len > r.left() {
            break;
        }
        let next = r.p + len;
        let mut e = Rd::new(r.b, r.p, next);
        match id {
            // terminal or location identification: type 1 = SSI
            17 if len >= 28 && e.get(4) == 1 => o.terminal_issi = Some(e.get(24) as u32),
            15 if len >= 16 => o.status = Some(e.get(16) as u16),
            _ => {}
        }
        r.p = next;
    }
    o.has_pos = shape != 0 && o.lat.abs() <= 90.0 && o.lon.abs() <= 180.0;
    Some(o)
}

/// A LIP PDU from bit `p` to `end` of `b`: a short or a long location report. None for any other LIP PDU or a cut one.
pub fn parse(b: &[u8], p: usize, end: usize) -> Option<Lip> {
    let mut r = Rd::new(b, p, end);
    match b.get(p..p + 2)? {
        [0, 0] => short(&mut r),
        [0, 1] => long(&mut r),
        _ => None,
    }
}

#[cfg(test)]
pub(super) mod build {
    //! Writers of the reports, for the tests.
    pub fn put(b: &mut Vec<u8>, v: u64, n: usize) {
        for i in (0..n).rev() {
            b.push(((v >> i) & 1) as u8);
        }
    }
    fn point(b: &mut Vec<u8>, lat: f64, lon: f64) {
        put(
            b,
            ((lon * f64::from(1 << 25) / 360.0).round() as i64 & ((1 << 25) - 1)) as u64,
            25,
        );
        put(
            b,
            ((lat * f64::from(1 << 24) / 180.0).round() as i64 & ((1 << 24) - 1)) as u64,
            24,
        );
    }
    /// Short report: error code, speed code, direction code (0..15), reason.
    pub fn short(lat: f64, lon: f64, err: u64, spd: u64, dir: u64, reason: u64) -> Vec<u8> {
        let mut b = vec![];
        put(&mut b, 0, 2);
        put(&mut b, 0, 2);
        point(&mut b, lat, lon);
        put(&mut b, err, 3);
        put(&mut b, spd, 7);
        put(&mut b, dir, 4);
        put(&mut b, 0, 1);
        put(&mut b, reason, 8);
        b
    }
    /// Long report, shape 5 (circle with altitude), time of position, velocity type 5 (speed and direction),
    /// and a terminal identification element with the SSI.
    #[allow(clippy::too_many_arguments)]
    pub fn long(
        lat: f64,
        lon: f64,
        hpu: u64,
        alt: u64,
        spd: u64,
        dir8: u64,
        reason: u64,
        ssi: Option<u64>,
    ) -> Vec<u8> {
        let mut b = vec![];
        put(&mut b, 1, 2);
        put(&mut b, 3, 4);
        put(&mut b, 2, 2);
        put(&mut b, 13, 5);
        put(&mut b, 9, 5);
        put(&mut b, 30, 6);
        put(&mut b, 15, 6);
        put(&mut b, 5, 4);
        point(&mut b, lat, lon);
        put(&mut b, hpu, 6);
        put(&mut b, 0, 1);
        put(&mut b, alt, 11);
        put(&mut b, 5, 3);
        put(&mut b, spd, 7);
        put(&mut b, dir8, 8);
        put(&mut b, 0, 1);
        put(&mut b, 0, 1);
        put(&mut b, reason, 8);
        if let Some(s) = ssi {
            put(&mut b, 17, 5);
            put(&mut b, 28, 6);
            put(&mut b, 1, 4);
            put(&mut b, s, 24);
        }
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_report() {
        let b = build::short(54.68916, 25.2798, 1, 40, 4, 0);
        let l = parse(&b, 0, b.len()).unwrap();
        assert!(!l.long && l.has_pos);
        assert!((l.lat - 54.68916).abs() < 1e-5 && (l.lon - 25.2798).abs() < 2e-5);
        assert_eq!(
            (l.error_m, l.heading_deg, l.reason),
            (Some(20.0), Some(90), Some(0))
        );
        let v = l.speed_kmh.unwrap();
        assert!((v - 16.0 * 1.038f64.powi(27)).abs() < 1e-9);
        // southern and western hemispheres
        let b = build::short(-33.8688, -151.2093, 0, 5, 15, 2);
        let l = parse(&b, 0, b.len()).unwrap();
        assert!((l.lat + 33.8688).abs() < 1e-5 && (l.lon + 151.2093).abs() < 2e-5);
        assert_eq!((l.speed_kmh, l.heading_deg), (Some(5.0), Some(338)));
        // cut short: nothing
        assert!(parse(&b, 0, 70).is_none());
    }

    #[test]
    fn long_report() {
        let b = build::long(51.5007, -0.1246, 10, 1201 + 35, 20, 64, 4, Some(2_345_678));
        let l = parse(&b, 0, b.len()).unwrap();
        assert!(l.long && l.has_pos);
        assert_eq!(l.shape, 5);
        assert!((l.lat - 51.5007).abs() < 1e-5 && (l.lon + 0.1246).abs() < 2e-5);
        assert_eq!(l.alt_m, Some(1070.0));
        assert_eq!(
            (l.speed_kmh, l.heading_deg, l.reason),
            (Some(20.0), Some(90), Some(4))
        );
        assert_eq!(l.terminal_issi, Some(2_345_678));
        assert_eq!(l.time_of_pos, Some((13, 9, 30, 15)));
        let e = l.error_m.unwrap();
        assert!((e - (5.0 * 1.2f64.powi(10) - 4.0)).abs() < 1e-9);
        // without the element, and cut inside the fixed part
        let b = build::long(10.0, 20.0, 0, 0, 0, 0, 0, None);
        let l = parse(&b, 0, b.len()).unwrap();
        assert_eq!((l.terminal_issi, l.alt_m), (None, None));
        assert!(parse(&b, 0, b.len() - 4).is_none());
    }
}
