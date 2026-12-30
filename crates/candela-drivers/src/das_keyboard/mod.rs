//! The Das Keyboard 4Q, 5Q and 5QS, over HID: each key's colour and the Q
//! button's, live.
//!
//! **Experimental**, untested on real hardware. Built from the clean-room
//! description
//! [`docs/protocols/das-keyboard.md`](../../../../docs/protocols/das-keyboard.md)
//! alone (the section numbers below are that file's) and Candela's own code.
//!
//! # Protocol
//!
//! Feature reports with id 01 on interface 1, both ways ([`wire`]). Every message
//! ends in the exclusive-or of its bytes, and goes out in one report ("whole") or in
//! 8-byte pieces; the keyboard answers only to the way it knows, so the first that
//! gets an answer to the opening message stays. An answer comes back in 8-byte
//! pieces up to one whose first byte is 00. After every report 0.3 ms pass (a
//! firmware fault of version 21.27.0), and a failed one is repeated up to three
//! times.
//!
//! Which ways are tried follows the length of report 01: what its descriptor
//! declares, and on Windows no more than the handle fits every feature report to.
//! "Whole" needs 10 bytes after the id (a key's message and its checksum); with
//! fewer only "in pieces" is tried, and a report that would be cut is refused,
//! never sent (question 8). An answer that doesn't check out switches no way: the
//! keyboard isn't opened. A message cut off after its first piece (a later one
//! still failed after its tries) goes out once more from its first piece; cut off
//! again, the keyboard is given up (question 7).
//!
//! - **Open:** `EA 02 B0`; the answer's version text (at least 17 characters) says
//!   that it is one of these keyboards, the layout and the firmware version. A
//!   keyboard without one gets nothing more. A start asks again (section 7).
//! - **Each change:** one message for each key whose colour changed, a still colour
//!   (mode 01), then `EA 03 78 0A` to show them, whose answer is read. Keys count as
//!   shown once that went out.
//! - **Stop:** nothing is known that gives the keyboard its own lighting back
//!   (question 1): the last colours stay.
//!
//! # Nothing else
//!
//! [`wire::allowed`] is asked before every message: the keyboard's own blinking,
//! breathing and colour-cycle modes and every other `EA` message can't go out
//! (section 11).
//!
//! # Identity
//!
//! Metadot's own vendor id, the three product ids, interface 1, and a collection
//! that declares feature report 01: on the 4Q the system-control collection (usage
//! page 0x0001, usage 0x0080), on the 5Q and 5QS the first that declares it
//! (question 3). Nothing is sent before.

#[cfg(test)]
mod tests;
mod wire;

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::device_nodes;
use crate::hid_lamparray::descriptor::{Field, Kind};
use crate::hid_util::{self, HidIo, classify};
use crate::key_grid::matrix;
use crate::laptop_usb::refused;
use crate::read_only::describe;
use candela_core::chroma::razer_key;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Rgb, ZoneInfo,
};
use hidapi::HidApi;
use std::time::Duration;
use wire::{Heard, Way};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "das_keyboard";
const VENDOR: &str = "Das Keyboard";
/// Metadot's vendor id.
const VID: u16 = 0x24F0;
const INTERFACE: i32 = 1;
const Q4: u16 = 0x2037;
const Q5: u16 = 0x2020;
const Q5S: u16 = 0x209A;
/// The 4Q's collection: system control.
const Q4_COLLECTION: (u16, u16) = (0x0001, 0x0080);

const fn entry(pid: u16, name: &'static str, usage: Option<(u16, u16)>) -> SupportedDevice {
    let (usage_page, usage) = match usage {
        Some((page, usage)) => (Some(page), Some(usage)),
        None => (None, None),
    };
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        interface: Some(INTERFACE),
        usage_page,
        usage,
        collection: None,
        experimental: true,
    }
}

/// Section 2's keyboards.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(Q4, "4Q", Some(Q4_COLLECTION)),
    entry(Q5, "5Q", None),
    entry(Q5S, "5QS", None),
];

/// Section 8: about 10 full boards a second at most.
const MAX_FPS: f32 = 10.0;
/// After every feature report (section 3).
const AFTER_REPORT: Duration = Duration::from_micros(300);
/// Tries of one feature report: the first and up to three more.
const TRIES: usize = 4;
/// Key numbers 0 to 130.
const NUMBERS: usize = 131;

const NOTE: &str = "Untested. Nothing is saved on the keyboard. When Candela stops, it keeps \
    the last colours, very likely until it is plugged in again.";

/// Section 9's keys by number that both boards have, but for number 7, which
/// [`board`] names.
#[rustfmt::skip]
const KEYS: &[(u8, &str)] = &[
    (0, "Left Ctrl"), (1, "Left Shift"), (2, "Caps Lock"), (3, "Tab"), (4, "`"), (5, "Esc"),
    (6, "Left Win"), (8, "A"), (9, "Q"), (10, "1"), (12, "Left Alt"), (13, "Z"), (14, "S"), (15, "W"),
    (16, "2"), (17, "F1"), (19, "X"), (20, "D"), (21, "E"), (22, "3"), (23, "F2"), (25, "C"), (26, "F"),
    (27, "R"), (28, "4"), (29, "F3"), (31, "V"),
    (32, "G"), (33, "T"), (34, "5"), (35, "F4"), (36, "Space"), (37, "B"), (38, "H"), (39, "Y"), (40, "6"),
    (41, "F5"), (43, "N"), (44, "J"), (45, "U"), (46, "7"), (47, "F6"),
    (49, "M"), (50, "K"), (51, "I"), (52, "8"), (53, "F7"), (55, ","), (56, "L"), (57, "O"), (58, "9"),
    (59, "F8"), (60, "Right Alt"), (61, "."), (62, ";"), (63, "P"),
    (64, "0"), (65, "F9"), (66, "Right Win"), (67, "/"), (68, "'"), (69, "["), (70, "-"), (71, "F10"),
    (72, "Menu"), (75, "]"), (76, "="), (77, "F11"), (78, "Right Ctrl"), (79, "Right Shift"),
    (80, "Enter"), (82, "Backspace"), (83, "F12"), (84, "Left"), (87, "Del"), (88, "Ins"), (89, "Print"),
    (90, "Down"), (91, "Up"), (93, "End"), (94, "Home"), (95, "Scroll Lock"),
    (96, "Right"), (99, "PgDn"), (100, "PgUp"), (101, "Pause"), (102, "KP 0"), (103, "KP 1"), (104, "KP 4"),
    (105, "KP 7"), (106, "Num Lock"), (109, "KP 2"), (110, "KP 5"), (111, "KP 8"),
    (112, "KP /"), (114, "KP ."), (115, "KP 3"), (116, "KP 6"), (117, "KP 9"), (118, "KP *"),
    (122, "KP Enter"), (123, "KP +"), (124, "KP -"), (127, "Brightness"),
    (128, "Play/Pause"), (129, "Next track"), (wire::Q_BUTTON, "Q button"),
];
/// Number 7: the backslash above Enter on US boards, the key right of Left Shift on
/// European ones.
const BACKSLASH: u8 = 7;
/// On European boards only: the hash key, and sleep (in O's European grid only).
const EUROPEAN_ONLY: [(u8, &str); 2] = [(81, "#"), (126, "Sleep")];

/// The place of a key on Candela's 6 × 22 grid, one row lower: the top row is for
/// the sleep key, above the four right of Pause, which take the function row's last
/// four places (section 9). The right Windows key goes where a board without a Fn
/// key has room.
fn cell(name: &str) -> Option<(u8, u8)> {
    let right = ["Brightness", "Play/Pause", "Next track", "Q button"];
    if let Some(i) = right.iter().position(|&k| k == name) {
        return Some((1, 18 + i as u8));
    }
    let (row, col) = match name {
        "Sleep" => return Some((0, 18)),
        "Right Win" => (5, 12),
        _ => razer_key(name)?,
    };
    Some((row + 1, col))
}

/// The keyboard's zone, and the number of each of its LEDs.
fn board(us: bool) -> (ZoneInfo, Vec<u8>) {
    let backslash = (BACKSLASH, if us { "\\" } else { "\\ (ISO)" });
    let european = EUROPEAN_ONLY.iter().filter(|_| !us);
    let keys = KEYS.iter().chain(european).chain([&backslash]);
    matrix(
        keys.filter_map(|&(n, name)| cell(name).map(|(r, c)| (r, c, n, name)))
            .collect(),
    )
}

/// Whether `n` is a key of section 9's table.
fn is_key(n: u8) -> bool {
    n == BACKSLASH
        || KEYS.iter().chain(&EUROPEAN_ONLY).any(|k| k.0 == n)
}

struct DasKeyboard<I> {
    io: I,
    way: Way,
    /// How many bytes after the id one feature report 01 carries: what its
    /// descriptor declares, and on Windows no more than the handle fits every
    /// feature report to (a longer one would be cut there).
    room: usize,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// The number of each LED, in the zone's order.
    leds: Vec<u8>,
    /// What each number shows from Candela.
    shown: [Option<Rgb>; NUMBERS],
    lost: Option<String>,
}

impl<I: HidIo> DasKeyboard<I> {
    fn new(mut io: I, info: DeviceInfo, declared: usize) -> Self {
        let room = match io.feature_report_len() {
            Some(n) => declared.min(n.saturating_sub(1)),
            None => declared,
        };
        let (zone, leds) = board(false);
        Self {
            io,
            way: Way::Whole,
            room,
            info,
            zones: vec![zone],
            leds,
            shown: [None; NUMBERS],
            lost: None,
        }
    }

    /// Sends message `m`, the allow-list's only way out, the current way: never a
    /// report longer than report 01, which would be cut.
    fn send(&mut self, m: &[u8]) -> DeviceResult<()> {
        if !wire::allowed(m, is_key) {
            let why = refused(m, "not a message this driver sends to this keyboard");
            tracing::error!("{DRIVER}: {why}");
            return Err(DeviceError::Protocol(why));
        }
        if wire::reports(self.way, m).iter().any(|r| r.len() > 1 + self.room) {
            let why = format!(
                "a message of {} bytes with its checksum would be cut to its report 01 of {} \
                 bytes: not sent",
                m.len() + 1,
                self.room
            );
            tracing::error!("{DRIVER}: {why}");
            return Err(DeviceError::Protocol(why));
        }
        // Cut off after its first piece: the whole message once more, from its
        // first piece and with its own checksum (question 7).
        let mut cut = None;
        for _ in 0..2 {
            match self.reports_out(m) {
                Ok(()) => return Ok(()),
                Err((_, DeviceError::Disconnected)) => return Err(DeviceError::Disconnected),
                // Nothing of it went out.
                Err((0, e)) if cut.is_none() => return Err(e),
                Err((_, e)) => cut = Some(e),
            }
        }
        let e = cut.map(|e| e.to_string()).unwrap_or_default();
        self.lost = Some(format!(
            "a message to it was cut off after its first piece, also when sent once more ({e})"
        ));
        Err(DeviceError::Disconnected)
    }

    /// Sends the reports of message `m` the current way, each tried up to four
    /// times; on a failure, which one failed and why.
    fn reports_out(&mut self, m: &[u8]) -> Result<(), (usize, DeviceError)> {
        for (i, report) in wire::reports(self.way, m).iter().enumerate() {
            let mut sent = Err(DeviceError::Timeout);
            for _ in 0..TRIES {
                sent = self.io.send_feature_report(report);
                std::thread::sleep(AFTER_REPORT);
                if sent.is_ok() {
                    break;
                }
            }
            sent.map_err(|e| (i, classify(e)))?;
        }
        Ok(())
    }

    /// Reads an answer's pieces, up to one whose first byte is 00 or a failed read,
    /// and says what they carry (section 3; question 5).
    fn answer(&mut self) -> DeviceResult<Heard> {
        let mut pieces = Vec::new();
        for _ in 0..wire::ANSWER_PIECES {
            let mut buf = [0u8; wire::PIECE];
            buf[0] = wire::REPORT;
            let read = self.io.get_feature_report(&mut buf).map_err(classify);
            std::thread::sleep(AFTER_REPORT);
            let n = match read {
                Ok(n) => n,
                Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                Err(_) => return Ok(wire::heard(&pieces)),
            };
            let data = buf.get(wire::ANSWER_DATA..n.min(wire::PIECE)).unwrap_or_default();
            match data.first() {
                None | Some(0) => return Ok(wire::heard(&pieces)),
                Some(_) => pieces.push(data.to_vec()),
            }
        }
        // It doesn't end.
        Ok(Heard::Garbled)
    }

    /// The opening message and what its answer says.
    fn ask_version(&mut self) -> DeviceResult<Heard> {
        self.send(wire::OPEN)?;
        self.answer()
    }

    /// Opens the keyboard the way it answers to (section 7, step 1): "whole" first,
    /// then "in pieces" for good, of the ways its report 01 can carry. Its version
    /// text, at least 17 characters.
    fn greet(&mut self) -> Result<String, String> {
        let ways = wire::ways(self.room);
        if ways.is_empty() {
            return Err(format!(
                "its feature report 01 carries {} bytes, too few for either way",
                self.room
            ));
        }
        let short = "it gives no version text of 17 characters: not one of these keyboards";
        for &way in ways {
            self.way = way;
            match self.ask_version() {
                Ok(Heard::Content(c)) => return wire::version_text(&c).ok_or_else(|| short.into()),
                // Only no answer at all tries the next way.
                Ok(Heard::Garbled) => {
                    return Err("its answer to the opening message doesn't check out: not one \
                                of these keyboards"
                        .into());
                }
                Ok(Heard::Nothing) | Err(_) => continue,
            }
        }
        Err("it doesn't answer the opening message, either way: not one of these keyboards".into())
    }

    fn use_version(&mut self, text: &str) {
        let (zone, leds) = board(wire::us_board(text));
        self.zones = vec![zone];
        self.leds = leds;
        self.info.firmware = wire::firmware(text);
    }
}

impl<I: HidIo> Device for DasKeyboard<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::live(MAX_FPS).with_note(NOTE)
    }

    /// Step 1 again, in the way found at opening, and all keys anew.
    fn start(&mut self) -> DeviceResult<()> {
        self.forget_shown();
        self.lost = None;
        match self.ask_version() {
            Ok(Heard::Content(c)) if wire::version_text(&c).is_some() => Ok(()),
            Ok(_) | Err(DeviceError::Timeout) => {
                self.lost = Some("it didn't answer the opening message".into());
                Err(DeviceError::Disconnected)
            }
            Err(e) => Err(classify(e)),
        }
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.leds.len() {
            return Err(DeviceError::Protocol(format!(
                "expected {} colours, got {}",
                self.leds.len(),
                colors.len()
            )));
        }
        let changed: Vec<(u8, Rgb)> = self
            .leds
            .iter()
            .copied()
            .zip(colors.iter().copied())
            .filter(|&(n, c)| self.shown[usize::from(n)] != Some(c))
            .collect();
        if changed.is_empty() {
            return Ok(());
        }
        // Until "show" went out, the keyboard may show the old colour or the new.
        for &(n, _) in &changed {
            self.shown[usize::from(n)] = None;
        }
        for &(n, c) in &changed {
            let m = if n == wire::Q_BUTTON {
                wire::q_button(c)
            } else {
                wire::key(n, c)
            };
            self.send(&m)?;
        }
        self.send(wire::SHOW)?;
        for &(n, c) in &changed {
            self.shown[usize::from(n)] = Some(c);
        }
        // No error codes are known: what comes back is read and left.
        match self.answer() {
            Ok(_) | Err(DeviceError::Timeout) => Ok(()),
            Err(e) => Err(classify(e)),
        }
    }

    fn forget_shown(&mut self) {
        self.shown = [None; NUMBERS];
    }

    fn lost_because(&self) -> Option<String> {
        self.lost.clone()
    }

    /// Nothing is known that gives the keyboard back (section 7, step 3).
    fn stop(&mut self) -> DeviceResult<()> {
        self.forget_shown();
        Ok(())
    }
}

/// Whether Candela opens a HID interface with these ids and usage, and as which
/// keyboard: by the real ids, also when a device rule matched another device.
fn admit(vid: u16, pid: u16, interface: i32) -> Result<&'static SupportedDevice, String> {
    let entry = SUPPORTED
        .iter()
        .find(|e| (e.vid, e.pid) == (vid, Some(pid)))
        .ok_or_else(|| {
            format!("{vid:04x}:{pid:04x}: this driver opens the Das Keyboard 4Q, 5Q and 5QS only")
        })?;
    if interface != INTERFACE {
        return Err(format!("{vid:04x}:{pid:04x}: only interface 1 takes the colours"));
    }
    Ok(entry)
}

/// Whether a collection's report descriptor declares feature report 01, on the 4Q in
/// its system-control collection.
fn fits(pid: u16, fields: &[Field]) -> bool {
    let (page, usage) = Q4_COLLECTION;
    let feature = |f: &&Field| f.kind == Kind::Feature && f.report == wire::REPORT;
    device_nodes::report_len(fields, Kind::Feature, wire::REPORT).is_some()
        && (pid != Q4
            || fields
                .iter()
                .filter(feature)
                .filter_map(|f| f.collections.first())
                .all(|c| c.usage == u32::from(page) << 16 | u32::from(usage)))
}

/// Opens interface 1's collection with feature report 01, if the keyboard answers
/// the opening message with its version text.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (open_keyboard(api, info, entry), Vec::new())
}

fn open_keyboard(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let known = admit(info.vendor_id(), info.product_id(), info.interface_number())?;
    let pid = info.product_id();
    let node = device_nodes::nodes(api, info, Some(INTERFACE))
        .into_iter()
        .find(|n| fits(pid, &n.fields))
        .ok_or_else(|| {
            format!(
                "{VENDOR} {}: no collection of it has feature report 01 (or it may not be \
                 opened); nothing was sent",
                entry.name
            )
        })?;
    let found = describe(
        info,
        hid_util::device_id(DRIVER, info),
        (VENDOR, known.name),
        DeviceKind::Keyboard,
        DRIVER,
    );
    let declared =
        device_nodes::report_len(&node.fields, Kind::Feature, wire::REPORT).unwrap_or(0);
    let mut d = DasKeyboard::new(node.io, found, declared);
    let text = d
        .greet()
        .map_err(|why| format!("{VENDOR} {}: {why}; nothing more is sent to it", known.name))?;
    d.use_version(&text);
    Ok(Box::new(d))
}
