// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The NXDN receiver: one FM front end and one frame tracker per symbol rate (2400 and 4800 symbols/s). The AMBE+2
//! voice frames of clear calls go to the user's `ambe2` codec plug-in (rusty_air_sdr_core::codec); encrypted calls are never
//! decoded.

use super::{FRAME_SYM, FSW, ID, PAYLOAD_SYM};
use crate::common::{ambe72_plugin_frame, cstr};
use crate::fsk::{FmFront, FrameAt, Ring, Tracker, fit_levels, hard4};
use rusty_air_sdr_core::codec::{CallVoice, append_audio};
use rusty_air_sdr_core::{Complex32, Decode, Receiver, RxOutput, RxStatus};
use rusty_air_sdr_nxdn::{chan, chan::Ch, lich, msg, msg::Msg};

const RATE: f64 = 48_000.0;

struct Chain {
    baud: u32,
    sps: f64,
    front: FmFront,
    ring: Ring,
    tr: Tracker,
    bad: u32,
}

impl Chain {
    fn new(baud: u32) -> Chain {
        let sps = RATE / baud as f64;
        let pats = vec![FSW.to_vec()];
        let mut tr = Tracker::new(pats, sps, 0.85, FRAME_SYM as f64, PAYLOAD_SYM as f64);
        tr.max_bad = 0;
        Chain {
            baud,
            sps,
            front: FmFront::new(
                RATE,
                if baud == 2400 { 5000.0 } else { 7500.0 },
                0.625 * baud as f64,
                4000.0,
            ),
            ring: Ring::new(15),
            tr,
            bad: 0,
        }
    }
}

#[derive(Default, Clone)]
struct Call {
    src: i32,
    dst: i32,
    call_type: i32,
    cipher: i32,
    ran: i32,
    baud: u32,
    start_s: f64,
    voice: u32,
    last_voice: u64,
    late: bool,
    /// The "starts" decode was given (once an address of the call is known).
    told: bool,
}

pub struct NxdnRx {
    ch: [Chain; 2],
    n: u64,
    last_chain: Option<usize>,
    lich_last: Option<lich::Lich>,
    sf: [[u8; 18]; 4],
    sf_ok: [bool; 4],
    call: Option<Call>,
    sd: Option<(Msg, String, f64, u32)>,
    stat_last: (i32, f64),
    site: Option<u32>,
    /// The channel access information of the site (SITE_INFO): DFA or channel numbers.
    ca_info: Option<u32>,
    /// The last grant shown (source, destination, channel) and when, s.
    grant_last: ((i32, i32, i32), f64),
    ran: i32,
    level_db: f32,
    snr_db: f32,
    frames: u64,
    decodes: u64,
    out: Vec<Decode>,
    /// The call's voice decoder (codec plug-in `ambe2`).
    voice: CallVoice,
}

/// The audio rate of the NXDN voice (the codec's own rate).
pub const AUDIO_RATE: u32 = 8000;

impl Default for NxdnRx {
    fn default() -> Self {
        Self::new()
    }
}

fn call_type_name(t: i32) -> &'static str {
    cstr(msg::call_type_name(t))
}

mod frame;

impl NxdnRx {
    pub fn new() -> NxdnRx {
        NxdnRx {
            ch: [Chain::new(2400), Chain::new(4800)],
            n: 0,
            last_chain: None,
            lich_last: None,
            sf: [[0; 18]; 4],
            sf_ok: [false; 4],
            call: None,
            sd: None,
            stat_last: (-1, -10.0),
            site: None,
            ca_info: None,
            grant_last: ((0, 0, -1), -10.0),
            ran: -1,
            level_db: -200.0,
            snr_db: 0.0,
            frames: 0,
            decodes: 0,
            out: Vec::new(),
            voice: CallVoice::new("ambe2", AUDIO_RATE),
        }
    }

    /// AMBE+2 frames given to the codec plug-in.
    pub fn voice_frames_decoded(&self) -> u64 {
        self.voice.frames()
    }

    fn now(&self) -> f64 {
        self.n as f64 / RATE
    }

    fn emit(&mut self, d: Decode) {
        self.decodes += 1;
        self.out.push(d);
    }

    pub(super) fn end_call(&mut self, released: bool) {
        self.voice.end_call();
        if let Some(c) = self.call.take() {
            let dur = self.now() - c.start_s;
            let d = Decode::new(
                ID,
                format!(
                    "NXDN{} call {} -> {} ({}){}, {:.1} s, {} voice frames{}",
                    if c.baud == 2400 { "48" } else { "96" },
                    id_text(c.src),
                    id_text(c.dst),
                    call_type_name(c.call_type),
                    if c.cipher != 0 { ", encrypted" } else { "" },
                    dur,
                    c.voice,
                    if released { "" } else { ", signal lost" }
                ),
            )
            .field("type", "call")
            .field("src", c.src)
            .field("dst", c.dst)
            .field("call_type", call_type_name(c.call_type))
            .field("encrypted", c.cipher != 0)
            .field("ran", c.ran)
            .field("baud", c.baud)
            .field("duration_s", format!("{dur:.2}"))
            .field("voice_frames", c.voice)
            .field("late_entry", c.late)
            .field("released", released);
            self.emit(d);
        }
    }

    /// The start of the call, at once, when an address of it is known (the trunking follower learns the channel of a grant
    /// from it; the Calls tab shows the call while it is on the air). The call's decode with its length comes when it ends.
    pub(super) fn tell_start(&mut self) {
        let Some(c) = self
            .call
            .as_mut()
            .filter(|c| !c.told && (c.src >= 0 || c.dst >= 0))
        else {
            return;
        };
        c.told = true;
        let c = c.clone();
        let d = Decode::new(
            ID,
            format!(
                "NXDN{} call {} -> {} ({}){} starts",
                if c.baud == 2400 { "48" } else { "96" },
                id_text(c.src),
                id_text(c.dst),
                call_type_name(c.call_type),
                if c.cipher != 0 { ", encrypted" } else { "" },
            ),
        )
        .field("type", "call")
        .field("src", c.src)
        .field("dst", c.dst)
        .field("call_type", call_type_name(c.call_type))
        .field("encrypted", c.cipher != 0)
        .field("ran", c.ran)
        .field("baud", c.baud)
        // the receiver tells the end of the call (release, another call or the signal lost)
        .field("voice", "on");
        self.emit(d);
    }

    fn end_data(&mut self) {
        if let Some((m, text, _, baud)) = self.sd.take() {
            let d = Decode::new(
                ID,
                format!(
                    "NXDN short data {} -> {}: {text}",
                    id_text(m.src),
                    id_text(m.dst)
                ),
            )
            .field("type", "short_data")
            .field("kind", "data")
            .field("src", m.src)
            .field("dst", m.dst)
            .field("text", text)
            .field("baud", baud);
            self.emit(d);
        }
    }

    fn lost(&mut self) {
        self.end_call(false);
        self.end_data();
        self.lich_last = None;
        self.sf_ok = [false; 4];
    }

    /// One message; `cac` when it came on the control channel's CAC (a grant counts only there: the duplicate of an assignment on a
    /// traffic channel names the channel the receiver is already on).
    fn on_msg(&mut self, m: Msg, baud: u32, ran: i32, from_sacch: bool, cac: bool) {
        match m.typ {
            // on a control channel these numbers are other messages (VCALL_RESP, the answer to a call request; no TX_REL
            // there): the call is on a traffic channel, which the grant names
            msg::VCALL | msg::TX_REL | msg::DISC if cac => {}
            msg::VCALL => {
                if let Some(c) = &mut self.call
                    && (c.src == m.src || c.src < 0)
                    && (c.dst == m.dst || c.dst < 0)
                {
                    c.src = m.src;
                    c.dst = m.dst;
                    c.call_type = m.call_type;
                    c.cipher = m.cipher;
                    self.tell_start();
                    return;
                }
                self.end_call(false);
                self.call = Some(Call {
                    src: m.src,
                    dst: m.dst,
                    call_type: m.call_type,
                    cipher: m.cipher,
                    ran,
                    baud,
                    start_s: self.now(),
                    voice: 0,
                    last_voice: 0,
                    late: from_sacch,
                    told: false,
                });
                self.tell_start();
            }
            msg::VCALL_ASSGN | msg::VCALL_ASSGN_DUP if cac => self.grant(&m, ran),
            msg::DISC => self.end_call(true),
            msg::TX_REL => {
                if self.sd.is_some() {
                    self.end_data();
                } else {
                    self.end_call(true);
                }
            }
            msg::STAT_REQ => {
                let key = (m.src << 8) ^ (m.dst << 4) ^ m.status;
                if key == self.stat_last.0 && self.now() - self.stat_last.1 < 1.0 {
                    return;
                }
                self.stat_last = (key, self.now());
                let d = Decode::new(
                    ID,
                    format!(
                        "NXDN status {} from {} to {}",
                        m.status,
                        id_text(m.src),
                        id_text(m.dst)
                    ),
                )
                .field("type", "status")
                .field("kind", "data")
                .field("src", m.src)
                .field("dst", m.dst)
                .field("status", m.status)
                .field("ran", ran);
                self.emit(d);
            }
            msg::SD_HEADER => {
                self.end_data();
                self.sd = Some((m, String::new(), self.now(), baud));
            }
            msg::SD_DATA => {
                let mut done = false;
                if let Some((h, text, _, _)) = &mut self.sd {
                    let at = m.block.max(0) as usize * 8;
                    if at >= text.len() {
                        while text.len() < at {
                            text.push('?');
                        }
                        text.extend(m.text[..m.text_len.min(8)].iter().map(|&c| c as char));
                        done = m.block + 1 >= h.blocks;
                    }
                }
                if done {
                    self.end_data();
                }
            }
            msg::SITE_INFO | msg::SRV_INFO => {
                let mut new = self.site != Some(m.location);
                if m.typ == msg::SITE_INFO {
                    new |= self.ca_info != Some(m.ca_info);
                    self.ca_info = Some(m.ca_info);
                }
                if !new {
                    return;
                }
                self.site = Some(m.location);
                let mut d = Decode::new(
                    ID,
                    format!(
                        "NXDN site: location 0x{:06X} (system {}, site {}), RAN {ran}",
                        m.location,
                        (m.location >> 10) & 0xFFF,
                        m.location & 0x3FF
                    ),
                )
                .field("type", "site")
                .field("location", format!("{:06X}", m.location))
                .field("system", (m.location >> 10) & 0xFFF)
                .field("site", m.location & 0x3FF)
                .field("control_carrier", cac)
                .field("ran", ran)
                .field("service", format!("{:04X}", m.service));
                if m.typ == msg::SITE_INFO {
                    if msg::dfa(m.ca_info) {
                        d.summary += ", direct frequency assignment";
                        d = d.field("dfa", "yes");
                    } else if m.channel > 0 {
                        // the control channel(s) of the site by number: the follower learns where its numbers are
                        d.summary += &format!(", control channel {}", m.channel);
                        d = d.field("control_channel", m.channel);
                        if m.channel2 > 0 {
                            d.summary += &format!(" or {}", m.channel2);
                            d = d.field("control_channel2", m.channel2);
                        }
                    }
                }
                self.emit(d);
            }
            _ => {}
        }
    }
}

impl NxdnRx {
    /// A voice call assignment of the control channel, as the trunking follower reads it
    /// (`rusty_air_sdr_scan::trunkfollow::grants_from_decode`): `type` "grant", `src`, `dst`, `group`, `emergency`, and the `channel`
    /// number, or with direct frequency assignment the outbound frequency number as `channel` and its `freq_hz`. The site repeats the
    /// assignment of a running call; the same one is shown again after 3 s (the follower retries a call it could not take on it).
    fn grant(&mut self, m: &Msg, ran: i32) {
        let dfa = self.ca_info.is_some_and(msg::dfa);
        let ch = if dfa { m.ofn } else { m.channel };
        let key = (m.src, m.dst, ch);
        if key == self.grant_last.0 && self.now() - self.grant_last.1 < 3.0 {
            return;
        }
        self.grant_last = (key, self.now());
        let freq = self.ca_info.and_then(|c| msg::dfa_freq_hz(c, ch));
        let group = m.call_type != 4;
        let emergency = m.option & 0x80 != 0;
        let mut d = Decode::new(
            ID,
            format!(
                "NXDN {} {} -> {}{} on {} {ch}{}{}",
                if m.typ == msg::VCALL_ASSGN_DUP {
                    "VCALL_ASSGN_DUP"
                } else {
                    "VCALL_ASSGN"
                },
                id_text(m.src),
                if group { "TG " } else { "" },
                id_text(m.dst),
                if dfa { "frequency number" } else { "channel" },
                freq.map_or(String::new(), |f| format!(" ({:.5} MHz)", f / 1e6)),
                if emergency { ", EMERGENCY" } else { "" },
            ),
        )
        .field("type", "grant")
        .field("src", m.src)
        .field("dst", m.dst)
        .field("call_type", call_type_name(m.call_type))
        .field("group", group)
        .field("emergency", if emergency { "yes" } else { "no" })
        .field("channel", ch)
        .field("ran", ran);
        if let Some(f) = freq {
            d = d.field("freq_hz", format!("{f:.0}"));
        }
        self.emit(d);
    }
}

fn bits_i32(b: &[u8]) -> i32 {
    b.iter().fold(0, |a, &x| (a << 1) | i32::from(x & 1))
}

impl Receiver for NxdnRx {
    fn mode(&self) -> rusty_air_sdr_core::ModeId {
        ID
    }
    fn voice_active(&self) -> bool {
        // Require a decoded call and recent clear voice frames. A site beacon
        // or a control-channel grant on its own must never move the dial.
        self.call.as_ref().is_some_and(|c| {
            c.told && c.cipher == 0 && c.voice >= 4 && self.n.saturating_sub(c.last_voice) < 24_000
        })
    }
    fn process(&mut self, iq: &[Complex32], out: &mut RxOutput) {
        for &x in iq {
            self.n += 1;
            for ci in 0..2 {
                let c = &mut self.ch[ci];
                let y = c.front.push(x);
                c.ring.push(y);
                if let Some(f) = c.tr.step(&c.ring) {
                    let ok = self.decode_frame(ci, f);
                    let c = &mut self.ch[ci];
                    c.bad = if ok { 0 } else { c.bad + 1 };
                    if c.bad >= 3 {
                        c.tr.unlock();
                        c.bad = 0;
                        if self.last_chain == Some(ci) {
                            self.last_chain = None;
                            self.lost();
                        }
                    }
                } else if !c.tr.locked && self.last_chain == Some(ci) {
                    self.last_chain = None;
                    self.lost();
                }
            }
            if self.n.is_multiple_of(4800) {
                if let Some(l) = self.ch[0].front.take_level_db() {
                    self.level_db = l;
                }
                let _ = self.ch[1].front.take_level_db();
            }
        }
        out.decodes.append(&mut self.out);
        if let Some(a) = self.voice.take_audio() {
            append_audio(&mut out.audio, a);
        }
    }
    fn flush(&mut self) -> RxOutput {
        self.lost();
        RxOutput { decodes: std::mem::take(&mut self.out), ..RxOutput::default() }
    }
    fn status(&self) -> RxStatus {
        let locked = self.last_chain.is_some();
        let mut text = String::from(match self.last_chain {
            Some(0) => "NXDN48",
            Some(_) => "NXDN96",
            None => "searching",
        });
        if self.ran >= 0 && locked {
            text += &format!(", RAN {}", self.ran);
        }
        if let Some(c) = &self.call {
            text += &format!(", call {} -> {}", id_text(c.src), id_text(c.dst));
        }
        if let Some(m) = self.voice.status() {
            text += &format!(", {m}");
        }
        RxStatus {
            locked,
            level_db: self.level_db,
            snr_db: locked.then_some(self.snr_db),
            text,
            decodes: self.decodes,
        }
    }
    fn reset(&mut self) {
        *self = NxdnRx::new();
    }
}

fn id_text(v: i32) -> String {
    if v < 0 { "?".into() } else { v.to_string() }
}
