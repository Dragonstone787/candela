//! The allow-list. Every report this driver sends, as an output or a feature
//! report, passes [`Gate::check`] right before it goes out (`Port::send`, the only
//! place that writes), and nothing else reaches a device.
//!
//! It lets out the messages of section 6 of the description that this driver
//! uses, exactly in the forms it builds them, and nothing else: no message of
//! section 11, no byte that differs from those forms (a lighting-control value
//! other than the device's own, a set-property other than mode 01 or 02, a
//! resource other than the lighting ones), and nothing of another protocol. An older
//! keyboard's key routing list ([`ROUTING`]) goes out whole and unchanged right after
//! `07 04 02`, or not at all. A
//! device gets one gate for the protocol it was opened with (section 7.1), so an
//! older-protocol message can never reach a newer-protocol device, nor the other
//! way round.
//!
//! A keyboard with the long message head (4.9) gets the same list behind that head
//! ([`Newer::long`]), and besides it the read of the framing's version, the start of
//! a session and its end; no other device may be sent those. The keyboards of 2.12
//! light resource 22 through handle 1 only.
//!
//! A headset on the newer protocol (report 02) gets a narrower list, from
//! corsair-headsets.md section 6.2 ([`Headset`]): only the reads Candela makes of
//! it, pings, the mode switch only for its lighting or around a change of the
//! XT's settings, and the XT's four settings in exactly the values Candela
//! builds. Everything section 11 of that description names stays out: other
//! properties and modes, brightness, property 37, button assignments, noise
//! cancellation, the wheels, the microphone light, the mute state, sidetone and
//! the timer on any model but the XT, and any write to a receiver itself but
//! its mode for Candela's lighting.

use std::fmt::Write as _;

/// Section 11's reason for refusing anything not listed: "Anything not in
/// section 6 ... nothing else goes on the allow-list."
fn refused(report: &[u8], why: &str) -> String {
    let mut hex = String::new();
    for b in report.iter().take(8) {
        let _ = write!(hex, "{b:02X} ");
    }
    format!("not on the allow-list ({why}): {}…", hex.trim_end())
}

/// Whether every byte of `bytes` from `from` on is zero (padding).
fn zeros_from(bytes: &[u8], from: usize) -> bool {
    bytes
        .get(from..)
        .is_none_or(|rest| rest.iter().all(|&b| b == 0))
}

/// The older protocol's frame messages a device may get (section 4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OlderFrame {
    /// None: battery only.
    None,
    /// Three full-colour planes.
    Full,
    /// The red plane only.
    Red,
    /// The 9-bit buffer.
    Nine,
    /// The K55 RGB's three zones.
    Zones3,
    /// Mouse zones: these zone numbers, in this order.
    Mouse(&'static [u8]),
    /// A pad or the stand: this many colours.
    Pad(u8),
}

/// The special-key step `07 04 02` (7.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Special {
    /// Not sent.
    None,
    /// Alone: mice, pads and the stand.
    Alone,
    /// With the key routing list right after it: keyboards, which send no key to the
    /// computer without it (corsair-keyboard-keys.md 7.3).
    Routed,
}

/// What an older-protocol device may be sent (sections 6.1 and 7.2–7.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Older {
    pub frame: OlderFrame,
    /// The lighting-control value of section 6.1 for its kind (03 keyboards and
    /// the stand, 01 mice, 04 the mousemat); `None`: no lighting messages at all,
    /// and no hand-back either (older wireless devices).
    pub control: Option<u8>,
    pub special: Special,
    /// The older wireless battery read `0E 50` (7.5).
    pub battery: bool,
    /// How many messages of [`ROUTING`] went out since `07 04 02`; all of them when none
    /// is due.
    routed: usize,
}

/// Packet lengths of a frame's stream messages (4.3): full colour and red, 9-bit.
pub(super) const PLANE_PACKETS: [u8; 3] = [0x3C, 0x3C, 0x30];
pub(super) const NINE_PACKETS: [u8; 4] = [0x3C, 0x3C, 0x3C, 0x24];

/// The older protocol's message length (3.1), after hidapi's report id 00.
pub(super) const OLDER_LEN: usize = 64;

/// The key routing list of an older keyboard (corsair-keyboard-keys.md 7.3, K20):
/// messages `07 40 nn 00`, each with nn pairs of a key's number and where it goes, 80:
/// to the computer only. Without a target a key is only reported to programs, so one that
/// is missing here can't be typed. Every number a board may use for a key that types or
/// controls sound is in it once, whatever its layout; 144 and 145 are Muhenkan and Henkan
/// on Japanese boards. Left out are the keys that only tell programs of themselves:
/// profile (70), brightness (71), Win-lock (96), the G keys, macro recording and M1 to M3
/// (120–129, 132–143) and Fn (146).
pub(super) const ROUTING: [[u8; OLDER_LEN]; 5] = routing();

const fn routing() -> [[u8; OLDER_LEN]; 5] {
    const RANGES: [(u8, u8); 5] = [(0, 69), (72, 95), (97, 119), (130, 131), (144, 145)];
    const PAIRS: usize = 30;
    let mut out = [[0u8; OLDER_LEN]; 5];
    let (mut message, mut pair, mut range) = (0, 0, 0);
    while range < RANGES.len() {
        let (mut key, last) = RANGES[range];
        while key <= last {
            if pair == PAIRS {
                (message, pair) = (message + 1, 0);
            }
            out[message][4 + 2 * pair] = key;
            out[message][5 + 2 * pair] = 0x80;
            pair += 1;
            out[message][0] = 0x07;
            out[message][1] = 0x40;
            out[message][2] = pair as u8;
            key += 1;
        }
        range += 1;
    }
    out
}

impl Older {
    pub fn new(frame: OlderFrame, control: Option<u8>, special: Special, battery: bool) -> Self {
        Self {
            frame,
            control,
            special,
            battery,
            routed: ROUTING.len(),
        }
    }

    fn check(&mut self, report: &[u8]) -> Result<(), String> {
        if report.len() != 1 + OLDER_LEN || report[0] != 0 {
            return Err(refused(report, "not a 64-byte message without report id"));
        }
        let m = &report[1..];
        // After `07 04 02` a keyboard gets the whole routing list before anything else, in
        // order and byte for byte: until then no key reaches the computer. It may be
        // handed back at any time. No other `07 40` ever goes out.
        if let Some(next) = ROUTING.get(self.routed) {
            if m == next {
                self.routed += 1;
                return Ok(());
            }
            if m[..3] != [0x07, 0x04, 0x01] {
                return Err(refused(m, "older protocol, the key routing list is due"));
            }
        }
        let ok = match (m[0], m[1]) {
            // Identify (6.1).
            (0x0E, 0x01) => zeros_from(m, 2),
            // Older wireless battery (6.1, 7.5).
            (0x0E, 0x50) => self.battery && zeros_from(m, 2),
            // Lighting under host control, with this kind's value only (6.1, 11).
            (0x07, 0x05) => {
                self.control.is_some_and(|c| m[2..5] == [0x02, 0x00, c]) && zeros_from(m, 5)
            }
            // Special keys to the host (7.2) and hand back (7.4).
            (0x07, 0x04) => {
                let step = match m[2] {
                    0x02 => self.special != Special::None && self.control.is_some(),
                    0x01 => self.control.is_some(),
                    _ => false,
                };
                let ok = step && zeros_from(m, 3);
                if ok {
                    let list_due = m[2] == 0x02 && self.special == Special::Routed;
                    self.routed = if list_due { 0 } else { ROUTING.len() };
                }
                ok
            }
            // Stream packets of a frame (4.3).
            (0x7F, packet) => {
                let lengths: &[u8] = match self.frame {
                    OlderFrame::Full | OlderFrame::Red => &PLANE_PACKETS,
                    OlderFrame::Nine => &NINE_PACKETS,
                    _ => &[],
                };
                usize::from(packet)
                    .checked_sub(1)
                    .and_then(|i| lengths.get(i))
                    .is_some_and(|&len| {
                        m[2] == len && m[3] == 0 && zeros_from(m, 4 + usize::from(len))
                    })
            }
            // Show a full-colour plane (4.3): red, green, blue; red only on
            // single-colour boards. Never the saving form `07 14` (11).
            (0x07, 0x28) => {
                let plane = match self.frame {
                    OlderFrame::Full => match m[2] {
                        1 | 2 => m[4] == 0x01,
                        3 => m[4] == 0x02,
                        _ => false,
                    },
                    OlderFrame::Red => m[2] == 1 && m[4] == 0x01,
                    _ => false,
                };
                plane && m[3] == 0x03 && zeros_from(m, 5)
            }
            // Show a 9-bit frame (4.3).
            (0x07, 0x27) => {
                self.frame == OlderFrame::Nine && m[2..5] == [0x00, 0x00, 0xD8] && zeros_from(m, 5)
            }
            // K55 RGB zones (4.3).
            (0x07, 0x25) => {
                self.frame == OlderFrame::Zones3 && m[2..4] == [0, 0] && zeros_from(m, 13)
            }
            // Mouse zones (byte 3 = 01) and pad colours (byte 3 = 00), live (4.3);
            // never the saving `07 13` (11).
            (0x07, 0x22) => match self.frame {
                OlderFrame::Mouse(zones) => {
                    let n = zones.len();
                    usize::from(m[2]) == n
                        && m[3] == 0x01
                        && zones.iter().enumerate().all(|(i, &z)| m[4 + 4 * i] == z)
                        && zeros_from(m, 4 + 4 * n)
                }
                OlderFrame::Pad(n) => {
                    m[2] == n && m[3] == 0x00 && zeros_from(m, 4 + 3 * usize::from(n))
                }
                _ => false,
            },
            _ => false,
        };
        if ok {
            Ok(())
        } else {
            Err(refused(m, "older protocol"))
        }
    }
}

/// Properties a newer-protocol device may be asked for (6.2), of those this
/// driver reads: mode, battery level and state, the ids behind a slot, the
/// firmware, the connected slots and the keyboard layout.
pub(super) const PROPERTIES: [u8; 8] = [0x03, 0x0F, 0x10, 0x11, 0x12, 0x13, 0x36, 0x41];

/// Lighting resources (4.6) this driver opens and writes, all on handle 0. The
/// K70 MAX's second area (2E) is left out: its data isn't described (question 19).
pub(super) const LIGHTING: [u8; 3] = [0x01, 0x10, 0x22];

/// The data length of a full frame for `slots` LED slots on `resource` (4.6).
pub(super) fn frame_len(resource: u8, slots: u16) -> Option<usize> {
    let n = usize::from(slots);
    match resource {
        0x01 => Some(3 * n),
        0x10 => Some(n),
        0x22 => Some(2 + 3 * n),
        _ => None,
    }
}

/// The shortest newer-protocol message this driver builds (the sources know 64,
/// 128 and 1024 bytes, section 2).
pub(super) const MIN_LEN: usize = 16;

/// What a headset reports and Candela reads of it (corsair-headsets.md 6.2):
/// battery, charge state, firmware.
pub(super) const HEADSET_READS: [u8; 3] = [0x0F, 0x10, 0x13];
/// The XT's settings (6.2): sidetone switch and level, auto-off and its time.
pub(super) const XT_SETTINGS: [u8; 4] = [0x46, 0x47, 0x0D, 0x0E];
/// The longest auto-off time written, in minutes (4.2: HeadsetControl's limit).
pub(super) const AUTO_OFF_MAX: u32 = 90;
/// One minute in the auto-off time's unit, milliseconds (4.2).
pub(super) const MINUTE_MS: u32 = 60_000;

/// The prefix of the device Candela opened itself, and of the headset behind a
/// receiver (corsair-headsets.md 3.2).
const OPENED: u8 = 0x08;
const BEHIND: u8 = 0x09;

/// What a headset on the newer protocol, or its receiver, may be sent besides
/// its lighting frames (corsair-headsets.md 6.2, 7.3–7.5, section 11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Headset {
    /// A receiver: prefix 08 is the receiver itself, 09 the headset behind it.
    /// Otherwise the headset on its cable.
    pub receiver: bool,
    /// On a cable, the prefix it answers on once that is known (7.4); until
    /// then both 08 and 09 may be pinged and read.
    pub cable: Option<u8>,
    /// Its microphone-mute property (A6 or 8E), read only.
    pub mute: Option<u8>,
    /// The XT: its sidetone and auto-off may be read and written (1.2).
    pub settings: bool,
}

impl Headset {
    /// Whether the device at `prefix` is the headset itself.
    fn is_headset(&self, prefix: u8) -> bool {
        if self.receiver {
            prefix == BEHIND
        } else {
            self.cable.is_none_or(|c| c == prefix)
        }
    }

    fn ping(&self, prefix: u8) -> bool {
        self.is_headset(prefix) || self.receiver && prefix == OPENED
    }

    /// A get of `property` (6.2): the headset's reads; of the receiver itself only
    /// its firmware (7.3 step 2.1).
    fn get(&self, prefix: u8, property: u8) -> bool {
        if self.is_headset(prefix) {
            HEADSET_READS.contains(&property)
                || self.mute == Some(property)
                || self.settings && XT_SETTINGS.contains(&property)
        } else {
            self.receiver && prefix == OPENED && property == 0x13
        }
    }

    /// A set (`m` without the report id): the mode, only 01 or 02, for the
    /// headset's lighting or around a change of the XT's settings, and for a
    /// receiver itself only while its headset is lit (`corsair-peripherals.md`
    /// 7.8 step 1); the XT's settings, only on the headset, only in the values
    /// Candela builds (6.2). Nothing else, whatever the prefix (section 11).
    fn set(&self, m: &[u8], lit: &[Option<u16>; 8]) -> bool {
        let prefix = m[0];
        let headset = self.is_headset(prefix);
        let settings = headset && self.settings;
        let le = |from: usize, n: usize| -> u32 {
            let mut v = [0u8; 4];
            v[..n].copy_from_slice(&m[from..from + n]);
            u32::from_le_bytes(v)
        };
        match (m[2], m[3]) {
            (0x03, 0x00) => {
                let allowed = if headset {
                    lit[usize::from(prefix - OPENED)].is_some() || self.settings
                } else {
                    self.receiver && prefix == OPENED && lit[usize::from(BEHIND - OPENED)].is_some()
                };
                allowed && matches!(m[4], 0x01 | 0x02) && zeros_from(m, 5)
            }
            // Sidetone switch, auto-off switch: 0 or 1.
            (0x46 | 0x0D, 0x00) => settings && matches!(m[4], 0x00 | 0x01) && zeros_from(m, 5),
            // Sidetone level: 0 to 1000 in steps of 10 (1.3).
            (0x47, 0x00) => {
                let level = le(4, 2);
                settings && level <= 1000 && level % 10 == 0 && zeros_from(m, 6)
            }
            // Auto-off time: whole minutes, 1 to 90 (4.2).
            (0x0E, 0x00) => {
                let ms = le(4, 4);
                settings
                    && ms % MINUTE_MS == 0
                    && (1..=AUTO_OFF_MAX).contains(&(ms / MINUTE_MS))
                    && zeros_from(m, 8)
            }
            _ => false,
        }
    }
}

/// Commands of the long head's own messages (4.9).
const GET: u8 = 0x02;
const SESSION: u8 = 0x1B;

/// What a newer-protocol device (or receiver) may be sent (sections 6.2, 7.7–7.9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Newer {
    /// 00 without a report id (3.2); 02 inside report 02 (3.4).
    pub report_id: u8,
    /// Bytes after the report id: S, or report 02's length.
    pub len: usize,
    /// The highest prefix: 08 on a device's own connection, 09 behind a headset
    /// receiver, 0F behind a Slipstream receiver (3.5).
    pub last_prefix: u8,
    /// Per prefix (08 + slot), the LED slot count of the device lit there; frames
    /// and lighting handles only go to these.
    pub lit: [Option<u16>; 8],
    /// A headset or its receiver: its narrower list (corsair-headsets.md).
    pub headset: Option<Headset>,
    /// The long head of 4.9 is in front of every message.
    pub long: bool,
    /// With the long head, the session number the device gave, 00 without one.
    pub session: u8,
    /// The handle lighting is opened on: 0, or 1 on the keyboards of 2.12 (7.12).
    pub handle: u8,
    /// The only lighting resource, where section 2.12 names it.
    pub only: Option<u8>,
    /// Per prefix, the lighting resource opened on [`Self::handle`].
    open: [Option<u8>; 8],
    /// Per prefix, the bytes still to come of the frame being written.
    left: [usize; 8],
}

impl Newer {
    pub fn new(report_id: u8, len: usize, last_prefix: u8, lit: [Option<u16>; 8]) -> Self {
        Self {
            report_id,
            len,
            last_prefix,
            lit,
            headset: None,
            long: false,
            session: 0,
            handle: 0,
            only: None,
            open: [None; 8],
            left: [0; 8],
        }
    }

    /// The gate of a keyboard of 2.12 on its cable, with the long head or without.
    pub fn board(len: usize, long: bool) -> Self {
        Self {
            long,
            handle: 1,
            only: Some(0x22),
            ..Self::new(0x00, len, OPENED, [None; 8])
        }
    }

    /// The gate of a headset (report 02, 64 bytes with it) or its receiver:
    /// prefixes 08 and 09 only.
    pub fn headset(len: usize, permits: Headset) -> Self {
        Self {
            headset: Some(permits),
            ..Self::new(0x02, len, BEHIND, [None; 8])
        }
    }

    fn check(&mut self, report: &[u8]) -> Result<(), String> {
        if report.len() != 1 + self.len || report[0] != self.report_id || self.len < MIN_LEN {
            return Err(refused(
                report,
                "not this device's message length or report id",
            ));
        }
        let m = &report[1..];
        if !self.long {
            return self.check_short(m);
        }
        // 4.9: the device itself, an answer wanted, the session it gave.
        if m[..3] != [0x00, 0x01, self.session] {
            return Err(refused(m, "not this device's message head"));
        }
        let own = match (m[3], m[4]) {
            // The framing's version, property 0105.
            (GET, 0x05) => m[5] == 0x01 && zeros_from(m, 6),
            // A session's start, with any four bytes, and the end of this one.
            (SESSION, 0x01) => self.session == 0 && zeros_from(m, 9),
            (SESSION, 0x02) => {
                self.session != 0 && m[5..9] == [0; 4] && m[9] == self.session && zeros_from(m, 10)
            }
            // The rest is the short head's message, two bytes further on.
            _ => {
                let mut short = vec![OPENED];
                short.extend(&m[3..]);
                return self
                    .check_short(&short)
                    .map_err(|_| refused(m, "newer protocol, long head"));
            }
        };
        if own {
            Ok(())
        } else {
            Err(refused(m, "newer protocol, long head"))
        }
    }

    /// Checks message `m` with the short head (4.4).
    fn check_short(&mut self, m: &[u8]) -> Result<(), String> {
        let prefix = m[0];
        if !(0x08..=self.last_prefix).contains(&prefix) {
            return Err(refused(m, "not a prefix of this device"));
        }
        let at = usize::from(prefix - 0x08);
        let headset = self.headset;
        let ok = match m[1] {
            // Set property: only the mode, only 01 or 02 (6.2, 11); a headset's
            // own list (corsair-headsets.md 6.2).
            0x01 => match headset {
                Some(h) => h.set(m, &self.lit),
                None => m[2..4] == [0x03, 0x00] && matches!(m[4], 0x01 | 0x02) && zeros_from(m, 5),
            },
            // Get property (6.2).
            0x02 => {
                let known = match headset {
                    Some(h) => h.get(prefix, m[2]),
                    None => PROPERTIES.contains(&m[2]),
                };
                known && m[3] == 0 && zeros_from(m, 4)
            }
            // Ping (7.7).
            0x12 => headset.is_none_or(|h| h.ping(prefix)) && zeros_from(m, 2),
            // Open the lighting handle on a lighting resource (6.2, 11).
            0x0D => {
                let ok = self.lit[at].is_some()
                    && m[2] == self.handle
                    && LIGHTING.contains(&m[3])
                    && self.only.is_none_or(|r| r == m[3])
                    && m[4] == 0x00
                    && zeros_from(m, 5);
                if ok {
                    self.open[at] = Some(m[3]);
                    self.left[at] = 0;
                }
                ok
            }
            // Close it (6.2).
            0x05 => {
                let ok =
                    self.lit[at].is_some() && m[2..4] == [0x01, self.handle] && zeros_from(m, 4);
                if ok {
                    self.open[at] = None;
                    self.left[at] = 0;
                }
                ok
            }
            // A frame's first packet, on the lighting handle, a full frame long.
            0x06 => match (self.open[at], self.lit[at]) {
                (Some(resource), Some(slots)) if m[2] == self.handle => {
                    let counted = u32::from_le_bytes([m[3], m[4], m[5], m[6]]) as usize;
                    let header = resource != 0x22 || m[7..9] == [0x12, 0x00];
                    let total = frame_len(resource, slots).unwrap_or(0);
                    // The headsets on resource 22 may want the two header bytes left
                    // out of the length (7.9).
                    let uncounted =
                        self.headset.is_some() && resource == 0x22 && counted + 2 == total;
                    let here = total.min(m.len() - 7);
                    let ok = (counted == total || uncounted) && header && zeros_from(m, 7 + here);
                    if ok {
                        self.left[at] = total - here;
                    }
                    ok
                }
                _ => false,
            },
            // The frame's next packets, only while it isn't complete.
            0x07 => {
                let left = self.left[at];
                let ok = self.open[at].is_some() && m[2] == self.handle && left > 0 && {
                    let here = left.min(m.len() - 3);
                    zeros_from(m, 3 + here)
                };
                if ok {
                    self.left[at] = left - left.min(m.len() - 3);
                }
                ok
            }
            _ => false,
        };
        if ok {
            Ok(())
        } else {
            Err(refused(m, "newer protocol"))
        }
    }
}

/// Void-family registers of the colour report, in order: left red, green, blue,
/// right red, green, blue (4.8).
pub(super) const VOID_REGISTERS: [u8; 6] = [0x1C, 0x16, 0x17, 0x1D, 0x18, 0x19];

/// What a Void-family device may be sent (6.3, 7.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Void {
    /// Report lengths with the report id, from the report descriptor: C8, CB, C9.
    pub c8: usize,
    pub cb: usize,
    pub c9: usize,
    /// Lit LEDs: 2 earcups, 1 (the HS80 RGB USB's logo), 0 (battery only).
    pub leds: u8,
}

impl Void {
    fn check(&self, report: &[u8]) -> Result<(), String> {
        let ok = match report.first() {
            // Host lighting and hand back (6.3).
            Some(0xC8) => {
                self.leds > 0
                    && report.len() == self.c8
                    && self.c8 >= 3
                    && matches!(report[1], 0x00 | 0x01)
                    && zeros_from(report, 2)
            }
            // Colours: register and value pairs (6.3).
            Some(0xCB) => {
                let n = usize::from(self.leds) * 3;
                self.leds > 0
                    && report.len() == self.cb
                    && self.cb >= 2 + 2 * n
                    && usize::from(report[1]) == n
                    && (0..n).all(|i| report[2 + 2 * i] == VOID_REGISTERS[i])
                    && zeros_from(report, 2 + 2 * n)
            }
            // Status and firmware requests (6.3).
            Some(0xC9) => {
                report.len() == self.c9
                    && self.c9 >= 2
                    && matches!(report[1], 0x64 | 0x66)
                    && zeros_from(report, 2)
            }
            _ => false,
        };
        if ok {
            Ok(())
        } else {
            Err(refused(report, "Void family"))
        }
    }
}

/// A device's allow-list: one protocol, chosen when it was opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Gate {
    Older(Older),
    Newer(Newer),
    Void(Void),
}

impl Gate {
    /// Lets `report` (as hidapi takes it: report id first) out, or says why not.
    /// The newer protocol's gate follows the lighting handle and the frame being
    /// written, so a write can only go to a lighting resource it opened; the older one's
    /// follows a keyboard's key routing list.
    pub fn check(&mut self, report: &[u8]) -> Result<(), String> {
        if report.is_empty() {
            return Err("an empty report".into());
        }
        match self {
            Gate::Older(g) => g.check(report),
            Gate::Newer(g) => g.check(report),
            Gate::Void(g) => g.check(report),
        }
    }
}
