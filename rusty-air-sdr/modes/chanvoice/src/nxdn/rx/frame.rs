// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Frame decoding of the NXDN receiver.

use super::*;

impl NxdnRx {
    /// One frame; true when a channel passed its CRC.
    pub(super) fn decode_frame(&mut self, ci: usize, f: FrameAt) -> bool {
        let c = &mut self.ch[ci];
        let sign = c.tr.sign();
        let baud = c.baud;
        let mut v = [0f32; FRAME_SYM];
        let mut lv = [0f32; FRAME_SYM];
        for k in 0..10 {
            v[k] = c.ring.interp(f.fs - c.sps * (9 - k) as f64);
            lv[k] = FSW[k] * sign;
        }
        for k in 0..PAYLOAD_SYM {
            v[10 + k] = c.ring.interp(f.fs + c.sps * (k + 1) as f64);
        }
        for k in 10..FRAME_SYM {
            lv[k] = hard4(f.cal.level(v[k])) as f32;
        }
        // a decision-directed fit over the whole frame
        let cal = {
            let g = fit_levels(&v, &lv);
            let r = g.a / f.cal.a;
            if r > 0.5 && r < 2.0 { g } else { f.cal }
        };
        c.tr.set_cal(cal);
        let mut pn = [0u8; PAYLOAD_SYM];
        lich::pn9(&mut pn);
        let mut s = [0f32; PAYLOAD_SYM];
        let mut mse = 0.0;
        for k in 0..PAYLOAD_SYM {
            let x = cal.level(v[10 + k]) * sign;
            let e = x - hard4(x) as f32;
            mse += e * e;
            s[k] = if pn[k] != 0 { -x } else { x };
        }
        mse /= PAYLOAD_SYM as f32;
        let snr = 10.0 * (5.0 / mse.max(1e-4)).log10();
        self.frames += 1;
        // LICH (one parity bit: the least reliable symbol is flipped)
        let mut lb = 0u8;
        for &x in &s[..8] {
            lb = (lb << 1) | u8::from(x < 0.0);
        }
        let mut l = lich::decode(lb);
        if l.is_none() {
            let wk = (0..8)
                .min_by(|&a, &b| s[a].abs().total_cmp(&s[b].abs()))
                .unwrap_or(0);
            if s[wk].abs() < 1.0 {
                l = lich::decode(lb ^ (0x80 >> wk));
            }
        }
        let lich_ok = l.is_some();
        let l = match l.or(self.lich_last) {
            Some(l) => l,
            None => return false,
        };
        self.lich_last = Some(l);
        let mut sb = [0f32; 348];
        for k in 0..174 {
            let x = s[8 + k];
            sb[2 * k] = (-x).clamp(-3.0, 3.0);
            sb[2 * k + 1] = (x.abs() - 2.0).clamp(-1.0, 1.0) * 2.0;
        }
        let mut any = false;
        let mut sacch_ok = false;
        let mut voice = 0u32;
        let mut frames: Vec<[u8; 72]> = Vec::new();
        let mut msgs: Vec<(Msg, i32, bool, bool)> = Vec::new();
        let mut msgs_scch: Option<[u8; 26]> = None;
        if l.rfct == 0 {
            let mut info = [0u8; 155];
            if chan::decode(Ch::Cac, &sb, &mut info).is_some_and(|d| d.ok) {
                any = true;
                let ran = bits_i32(&info[2..8]);
                self.ran = ran;
                let mut m = Msg::default();
                if msg::parse(&info[8..155], &mut m) {
                    msgs.push((m, ran, false, true));
                }
            }
        } else {
            let mut info = [0u8; 26];
            // a Type-D (IDAS) repeater sends its SCCH where the others send the SACCH
            let idas = l.rfct == 3;
            if idas && chan::decode(Ch::Scch, &sb[..60], &mut info).is_some_and(|d| d.ok) {
                any = true;
                sacch_ok = true;
                self.sf_ok = [false; 4];
                msgs_scch = Some(info);
            } else if idas {
                self.sf_ok = [false; 4];
            } else if chan::decode(Ch::Sacch, &sb[..60], &mut info).is_some_and(|d| d.ok) {
                any = true;
                sacch_ok = true;
                let st = bits_i32(&info[0..2]);
                let ran = bits_i32(&info[2..8]);
                self.ran = ran;
                if l.fct == 2 {
                    let part = (3 - st) as usize;
                    if part == 0 {
                        self.sf_ok = [false; 4];
                    }
                    self.sf[part].copy_from_slice(&info[8..26]);
                    self.sf_ok[part] = true;
                    if part == 3 && self.sf_ok.iter().all(|&o| o) {
                        let mut mb = [0u8; 72];
                        for p in 0..4 {
                            mb[18 * p..18 * p + 18].copy_from_slice(&self.sf[p]);
                        }
                        let mut m = Msg::default();
                        if msg::parse(&mb, &mut m) {
                            msgs.push((m, ran, true, false));
                        }
                        self.sf_ok = [false; 4];
                    }
                }
            } else {
                self.sf_ok = [false; 4];
            }
            // FACCH2 / UDCH (fct 1) fill the frame: no FACCH1 and no voice; voice only in a superframe (fct 2), the other
            // halves of fct 0 / 3 carry nothing for us (DSD-FME nxdn_frame.c LICH table)
            for h in 0..2 {
                if l.fct == 1 {
                    break;
                }
                let hb = &sb[60 + 144 * h..60 + 144 * (h + 1)];
                let facch = l.opt == 0 || (l.opt == 1 && h == 0) || (l.opt == 2 && h == 1);
                if facch {
                    let mut fi = [0u8; 80];
                    if chan::decode(Ch::Facch1, hb, &mut fi).is_some_and(|d| d.ok) {
                        any = true;
                        let mut m = Msg::default();
                        if msg::parse(&fi, &mut m) {
                            msgs.push((m, self.ran, false, false));
                        }
                    }
                } else if l.fct == 2 {
                    voice += 2;
                    // two AMBE+2 frames of 72 bits in the half (as the C++ nxdn_rx.cpp: a bit is 1 when its soft value is > 0)
                    for vf in 0..2 {
                        let mut vb = [0u8; 72];
                        for (i, b) in vb.iter_mut().enumerate() {
                            *b = u8::from(hb[72 * vf + i] > 0.0);
                        }
                        frames.push(vb);
                    }
                }
            }
        }
        for (m, ran, sf, cac) in msgs {
            self.on_msg(m, baud, ran, sf, cac);
        }
        if let Some(b) = msgs_scch {
            self.on_scch(&b[..25]);
        }
        // voice only from frames that are surely ours
        let sure = sacch_ok && lich_ok && !f.fly;
        if voice > 0
            && (sure
                || (self.call.is_some() && self.last_chain == Some(ci) && (sacch_ok || lich_ok)))
        {
            if self.call.is_none() {
                self.call = Some(Call {
                    src: -1,
                    dst: -1,
                    call_type: 1,
                    ran: self.ran,
                    baud,
                    start_s: self.now(),
                    late: true,
                    ..Call::default()
                });
            }
            if let Some(c) = &mut self.call {
                c.voice += voice;
                c.last_voice = self.n;
            }
            // an encrypted call (cipher type not 0) is never decoded
            if self.call.as_ref().is_some_and(|c| c.cipher == 0) {
                for vb in &frames {
                    if !self.voice.frame(&ambe72_plugin_frame(vb)) {
                        break;
                    }
                }
            }
        }
        if any {
            self.last_chain = Some(ci);
            self.snr_db = if self.snr_db == 0.0 {
                snr
            } else {
                0.8 * self.snr_db + 0.2 * snr
            };
        }
        any
    }

    /// The SCCH of a Type-D (Icom IDAS) repeater, in the place of the SACCH (layout as DSD-FME `NXDN_decode_scch`): a busy
    /// repeater message (INFO4) names the call's destination, and repeater 31 ends the call.
    fn on_scch(&mut self, b: &[u8]) {
        let sf = bits_i32(&b[0..2]);
        let rep1 = bits_i32(&b[3..8]);
        let id = bits_i32(&b[13..24]);
        let unit = b[24] & 1 != 0;
        // INFO4 that is no idle / halt / free repeater or site id message
        if sf != 0 || matches!(id, 2041 | 2044 | 2045 | 2046) || rep1 == 0 {
            return;
        }
        if rep1 == 31 {
            self.end_call(true);
            return;
        }
        if let Some(c) = &mut self.call
            && c.dst < 0
        {
            c.dst = id;
            c.call_type = if unit { 4 } else { 1 };
            self.tell_start();
        }
    }
}
