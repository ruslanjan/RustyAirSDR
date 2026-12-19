// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
// Copyright (C) 2003-2005 M. Bakker, Nero AG, http://www.nero.com (FAAD2: libfaad/cfft.c, mdct.c)
//
// dradec.c (maliwen2015/ffmpeg_cavs_dra, published as MIT) carries FAAD2's complex FFT (cfftb with passf2/passf4, cffti) and its IMDCT
// without their headers; this port follows that code operation for operation, so the samples are the C decoder's bit for bit. FAAD2 is
// GPL-2.0-or-later; this file keeps that licence (RustyAirSDR as a whole is GPL-3.0-or-later). FAAD2's notice: "Commercial non-GPL
// licensing of this software is possible. For more info contact Nero AG through Mpeg4AAClicense@nero.com."

//! The inverse MDCT of DRA (2048 and 256 points) on a backward complex FFT of N/4 points. FAAD2 computes the FFT twiddles with
//! `cos`/`sin` when it starts; here they are the values the C program computed (mdct_tables.rs), so no platform's maths library can
//! change a sample.

use super::mdct_tables::*;

type C = [f32; 2];

/// `(x1 c1 + x2 c2, x2 c1 - x1 c2)`: FAAD2's ComplexMult (no fused multiply-add, as the C reference is built).
#[inline(always)]
fn cmul(x1: f32, x2: f32, c1: f32, c2: f32) -> (f32, f32) {
    (x1 * c1 + x2 * c2, x2 * c1 - x1 * c2)
}

fn passf2(ido: usize, l1: usize, cc: &[C], ch: &mut [C], wa: &[C]) {
    debug_assert!(ido > 1, "the radix-2 pass with ido 1 is never reached for 64 or 512 points");
    for k in 0..l1 {
        let ah = k * ido;
        let ac = 2 * k * ido;
        for i in 0..ido {
            let (a, b) = (cc[ac + i], cc[ac + i + ido]);
            ch[ah + i] = [a[0] + b[0], a[1] + b[1]];
            let t2 = [a[0] - b[0], a[1] - b[1]];
            let (im, re) = cmul(t2[1], t2[0], wa[i][0], wa[i][1]);
            ch[ah + i + l1 * ido] = [re, im];
        }
    }
}

fn passf4(ido: usize, l1: usize, cc: &[C], ch: &mut [C], wa1: &[C], wa2: &[C], wa3: &[C]) {
    if ido == 1 {
        for k in 0..l1 {
            let ac = 4 * k;
            let ah = k;
            let (c0, c1, c2, c3) = (cc[ac], cc[ac + 1], cc[ac + 2], cc[ac + 3]);
            let t2 = [c0[0] + c2[0], c0[1] + c2[1]];
            let t1 = [c0[0] - c2[0], c0[1] - c2[1]];
            let t3 = [c1[0] + c3[0], c3[1] + c1[1]];
            let t4 = [c3[1] - c1[1], c1[0] - c3[0]];
            ch[ah] = [t2[0] + t3[0], t2[1] + t3[1]];
            ch[ah + 2 * l1] = [t2[0] - t3[0], t2[1] - t3[1]];
            ch[ah + l1] = [t1[0] + t4[0], t1[1] + t4[1]];
            ch[ah + 3 * l1] = [t1[0] - t4[0], t1[1] - t4[1]];
        }
        return;
    }
    for k in 0..l1 {
        let ac = 4 * k * ido;
        let ah = k * ido;
        for i in 0..ido {
            let (c0, c1, c2, c3) = (cc[ac + i], cc[ac + i + ido], cc[ac + i + 2 * ido], cc[ac + i + 3 * ido]);
            let t2 = [c0[0] + c2[0], c0[1] + c2[1]];
            let t1 = [c0[0] - c2[0], c0[1] - c2[1]];
            let t3 = [c1[0] + c3[0], c3[1] + c1[1]];
            let t4 = [c3[1] - c1[1], c1[0] - c3[0]];
            let x2 = [t1[0] + t4[0], t1[1] + t4[1]];
            let x4 = [t1[0] - t4[0], t1[1] - t4[1]];
            ch[ah + i] = [t2[0] + t3[0], t2[1] + t3[1]];
            let x3 = [t2[0] - t3[0], t2[1] - t3[1]];
            let (im, re) = cmul(x2[1], x2[0], wa1[i][0], wa1[i][1]);
            ch[ah + i + l1 * ido] = [re, im];
            let (im, re) = cmul(x3[1], x3[0], wa2[i][0], wa2[i][1]);
            ch[ah + i + 2 * l1 * ido] = [re, im];
            let (im, re) = cmul(x4[1], x4[0], wa3[i][0], wa3[i][1]);
            ch[ah + i + 3 * l1 * ido] = [re, im];
        }
    }
}

/// FAAD2 cfftb (backward, not scaled) for the factorisations cffti finds: 512 = 2 4 4 4 4, 64 = 4 4 4.
fn cfftb(c: &mut [C], work: &mut [C], factors: &[usize], wa: &[C]) {
    let n = c.len();
    let mut na = false;
    let mut l1 = 1;
    let mut iw = 0;
    for &ip in factors {
        let l2 = ip * l1;
        let ido = n / l2;
        {
            let (src, dst): (&[C], &mut [C]) = if na { (&*work, &mut *c) } else { (&*c, &mut *work) };
            match ip {
                4 => passf4(ido, l1, src, dst, &wa[iw..], &wa[iw + ido..], &wa[iw + 2 * ido..]),
                2 => passf2(ido, l1, src, dst, &wa[iw..]),
                _ => unreachable!("radix {ip}"),
            }
        }
        na = !na;
        l1 = l2;
        iw += (ip - 1) * ido;
    }
    if na {
        c.copy_from_slice(work);
    }
}

pub struct Imdct {
    n: usize,
    z: Vec<C>,
    work: Vec<C>,
}

impl Imdct {
    /// `n` is 2048 or 256.
    pub fn new(n: usize) -> Self {
        assert!(n == 2048 || n == 256);
        Imdct { n, z: vec![[0.0; 2]; n / 4], work: vec![[0.0; 2]; n / 4] }
    }

    /// `x_in` has n/2 coefficients, `x_out` n samples (FAAD2 IMDCT, unwindowed).
    pub fn run(&mut self, x_in: &[f32], x_out: &mut [f32]) {
        let (n2, n4, n8) = (self.n / 2, self.n / 4, self.n / 8);
        let (sincos, tw, factors): (&[C], &[C], &[usize]) =
            if self.n == 2048 { (&SINCOS_2048, &TW_512, &[2, 4, 4, 4, 4]) } else { (&SINCOS_256, &TW_64, &[4, 4, 4]) };
        let z = &mut self.z;
        for k in 0..n4 {
            let (im, re) = cmul(x_in[2 * k], x_in[n2 - 1 - 2 * k], sincos[k][0], sincos[k][1]);
            z[k] = [re, im];
        }
        cfftb(z, &mut self.work, factors, tw);
        for k in 0..n4 {
            let x = z[k];
            let (im, re) = cmul(x[1], x[0], sincos[k][0], sincos[k][1]);
            z[k] = [re, im];
        }
        let (re, im) = (|c: C| c[0], |c: C| c[1]);
        let mut k = 0;
        while k < n8 {
            x_out[2 * k] = im(z[n8 + k]);
            x_out[2 + 2 * k] = im(z[n8 + 1 + k]);
            x_out[1 + 2 * k] = -re(z[n8 - 1 - k]);
            x_out[3 + 2 * k] = -re(z[n8 - 2 - k]);
            x_out[n4 + 2 * k] = re(z[k]);
            x_out[n4 + 2 + 2 * k] = re(z[1 + k]);
            x_out[n4 + 1 + 2 * k] = -im(z[n4 - 1 - k]);
            x_out[n4 + 3 + 2 * k] = -im(z[n4 - 2 - k]);
            x_out[n2 + 2 * k] = re(z[n8 + k]);
            x_out[n2 + 2 + 2 * k] = re(z[n8 + 1 + k]);
            x_out[n2 + 1 + 2 * k] = -im(z[n8 - 1 - k]);
            x_out[n2 + 3 + 2 * k] = -im(z[n8 - 2 - k]);
            x_out[n2 + n4 + 2 * k] = -im(z[k]);
            x_out[n2 + n4 + 2 + 2 * k] = -im(z[1 + k]);
            x_out[n2 + n4 + 1 + 2 * k] = re(z[n4 - 1 - k]);
            x_out[n2 + n4 + 3 + 2 * k] = re(z[n4 - 2 - k]);
            k += 2;
        }
    }
}
