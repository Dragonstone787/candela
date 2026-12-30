//! ASUS Aura USB motherboard controller ("AURA LED Controller", 0b05:18f3, 1939,
//! 19af, 1aa6, 1bed): the board's own LEDs, its 12 V RGB headers and its ARGB
//! headers, live.
//!
//! # Protocol
//!
//! Described in `docs/protocols/asus-aura-usb.md`, from which the channel handling
//! here is built (Candela's clean-room process; the first version of this driver was
//! written from the behaviour OpenRGB and SignalRGB document, read only to learn the
//! protocol, no code copied). Every packet is HID report `0xEC` followed by 64
//! bytes. Replies come back on the interrupt IN endpoint with the same report id;
//! this driver waits at most 100 ms for each one (a read that waits forever hangs on
//! boards with a second HID interface), and empties the input queue at open and
//! before each channel description, whose replies all look alike.
//!
//! | Request | Meaning |
//! |---|---|
//! | `EC 82` | reply `EC 02` + 16-byte ASCII firmware name, e.g. `AULA3-AR32-0218` |
//! | `EC B0` | reply `EC 30 xx xx` + 60-byte config table |
//! | `EC 31 cc`, `EC B1` | reply `EC 31 cc tt 00 xx`: what effect channel `cc` drives |
//! | `EC 35 cc 00 00 mode` | run effect `mode` from RAM on effect channel `cc` (`FF` = direct) |
//! | `EC 40 flags start n RGB×n` | direct colours, at most 20 LEDs per packet |
//! | `EC 52 53 00 01` | ARGB headers to Gen 1 mode: on the user's option only, once (below) |
//!
//! Everything goes out through one allow-list (`gate.rs`), so the commands that write
//! the controller's flash (`EC 3F`, `EC 3E`), the soft-off effect, `EC 38` and the
//! queries nobody has decoded can't.
//!
//! Config table: `[0x02]` ARGB headers; from `[0x03]` a 6-byte record per header,
//! whose byte 1 is the header's mode (`02` = Gen 2); `[0x1B]` LEDs on the fixed
//! channel, the board's own first, then one per 12 V RGB header. How many of those
//! are 12 V headers the table doesn't say (`[0x1D]` is not that count, whatever
//! other programs make of it): the spec page does, for the boards Candela knows; on
//! other boards they all count as onboard LEDs.
//!
//! Direct channels are the same on every board: ARGB header `i` is direct channel
//! `i`, the fixed LEDs are direct channel 4. In a direct packet `flags` is the direct
//! channel, `0x80` marks the last packet of a channel (apply) and `0x10` adds 256 to
//! `start`. Effect channels, which `EC 35` switches, differ from board to board (two
//! `AULA3-AR32` boards disagree), so at open the driver asks the controller what each
//! of the first 16 drives (`1x` the fixed LEDs, `2n` ARGB header `n`, `00` no such
//! channel), as Armoury Crate does at every start (read only), logs the answers
//! once at info level and uses them. Only a controller that describes none gets the
//! guess from its firmware name: on `AULA3-AR32` ARGB header `i` on `i` and the
//! fixed LEDs after them, otherwise the fixed LEDs on 0 and the headers from 1 (from
//! 0 on boards without fixed LEDs).
//!
//! # Taking control
//!
//! Direct mode goes to every fixed effect channel (on boards with fixed LEDs) and, as
//! soon as one ARGB header has LEDs set, to the channels of all of them. A header
//! without LEDs then stays dark ([`IDLE_LEDS`]); while none has any, they are left to
//! the board and keep its own effect. (Up to 0.2.0-beta.5 a header without LEDs was
//! always left to the board. On an X870E Extreme with only header 4 set, what hangs on
//! it stayed dark until header 1 got LEDs too, which sends nothing but header 1's
//! direct mode and colours. OpenRGB, SignalRGB and Armoury Crate switch every header.)
//! The controller never answers
//! a mode message and sometimes drops one: for about 12 s after the USB device
//! appears (seen on one board). So the mode messages go out again three times in the
//! first 30 s after each start (open, wake, reconnection, resume) or Gen 1 switch, and
//! then never ([`MODE_AGAIN`]): a channel already in direct mode goes dark for a moment
//! with one. (0.2.0-beta.5 and beta.6 sent them every 5 s for as long as the lighting
//! moved, and up to then they went with every still frame written again: on an X870E
//! Extreme the strip on a header flickered every few seconds.) After another program's
//! effect message the lighting comes back with the next start (Reconnect).
//!
//! Direct mode and the direct colours live in the controller's working memory only
//! (`docs/protocols/asus-save-semantics.md`, question 1). Whether it keeps the Gen 1
//! switch is unknown, so that goes out only when the user turns on "Switch the ARGB
//! headers to Gen 1" (off by default), at most once, and only while a driven header
//! reports Gen 2 ([`GEN1_PACKET`]).
//!
//! The ARGB LED counts can't be read from the controller, so those zones are
//! resizable: 0 to 500 LEDs (the limit OpenRGB uses; the start offset with its
//! `0x10` overflow flag reaches 511), or what the board's manual allows where it
//! was read (500 on all headers together, the Gen2 limit, on the X670E and X870E
//! Extreme; the X870E Extreme also 120 per header, the Gen1 one). With the user's Gen 1 switch on,
//! 120 per header on every board. A header that merely reports Gen 1 isn't held to
//! that: what the mode byte says is a guess, nearly every board reports it, and
//! section 8 knows of 300 LEDs on one.
//!
//! # Layout
//!
//! ARGB headers drive fans and strips elsewhere in the case, so each header's LEDs
//! are drawn as their own chain below the board (see
//! [`candela_core::products::asus::board`]), not as bands across it; known boards
//! get their headers' names from the manual. What is on each header can be set up
//! as parts (any plain ARGB fan or strip, `argb`), with the shared channel setup
//! ([`candela_core::with_parts`]): the header's LED count is then the parts' total,
//! set as above, and the parts are zones of their own, drawn below the board. The board is identified by its
//! DMI/SMBIOS name: `/sys/class/dmi/id` on Linux, the registry's copy of the SMBIOS
//! baseboard fields on Windows.
//!
//! # Stopping and sleep
//!
//! The protocol has no command that reloads the effect saved in flash, so
//! [`Device::stop`] runs a hardware effect chosen with the `on_exit` option (kept in
//! RAM only), or leaves the last colours. The effect goes only to effect channels the
//! controller described, never to guessed ones: a controller that describes none
//! keeps the last colours. On 0x1BED controllers direct mode works but hardware
//! effects are reported broken, so there the default keeps the last colours too.
//!
//! For the time the PC sleeps or is off ([`Device::show_sleep`]) it offers off,
//! dimmed and the same two hardware effects from RAM (only off and dimmed on 0x1BED
//! and on controllers that don't describe their channels). Boards may switch to the
//! lighting their BIOS sets for sleep and soft off.

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo, classify};
use candela_core::products::asus::board::{self, AuraBoard, BoardSpec};
use candela_core::products::{Drawing, Model as BuiltModel, ProductModel};
use candela_core::{
    Attached, AttachedChannel, Capabilities, Detection, Device, DeviceError, DeviceInfo, DeviceKind,
    DeviceOption, DeviceResult, OptionKind, Rgb, ZoneInfo,
};
use candela_core::sleep::{SleepLighting, SleepShow};
use candela_core::with_parts::{Ports, WithParts};
use hidapi::HidApi;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

mod gate;
use gate::Gate;

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "asus_aura_usb";

/// One supported controller. Interface 2 carries the Aura commands on every board
/// seen so far (0x18F3 boards also expose interface 3, which rejects Aura packets),
/// so matching the interface number works with every hidapi backend.
const fn controller(pid: u16) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "ASUS",
        name: "Aura LED controller (motherboard)",
        vid: 0x0B05,
        pid: Some(pid),
        interface: Some(2),
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedDevice] = &[
    controller(0x18F3),
    controller(0x1939),
    controller(0x19AF),
    controller(0x1AA6),
    controller(PID_1BED),
];

/// The controller whose hardware effects are reported broken.
const PID_1BED: u16 = 0x1BED;

pub(crate) const REPORT_ID: u8 = 0xEC;
/// Report id plus 64 bytes.
pub(crate) const PACKET_LEN: usize = 65;
pub(crate) const REPLY_TIMEOUT: Duration = Duration::from_millis(100);
/// Attempts for each query: one more when no reply comes (section 5).
pub(crate) const QUERY_ATTEMPTS: usize = 2;
/// Emptying the input queue (section 3): how long each read waits, and the most
/// reports dropped.
const DRAIN_WAIT_MS: i32 = 10;
const DRAIN_MAX: usize = 32;

const CMD_FIRMWARE: u8 = 0x82;
const REPLY_FIRMWARE: u8 = 0x02;
pub(crate) const CMD_CONFIG: u8 = 0xB0;
pub(crate) const REPLY_CONFIG: u8 = 0x30;
/// The config table: reply bytes 4 to 63.
const TABLE_LEN: usize = 60;
/// `EC 31 cc` picks the effect channel `EC B1` then describes; the reply is
/// `EC 31 cc tt 00 xx`.
const CMD_SELECT: u8 = 0x31;
const CMD_DESCRIBE: u8 = 0xB1;
const REPLY_DESCRIBE: u8 = 0x31;
/// Effect channels asked about: 0 to 15 (section 7, Open step 4). Only these get
/// effect messages.
const EFFECT_CHANNELS: u8 = 16;
const CMD_EFFECT: u8 = 0x35;
pub(crate) const CMD_DIRECT: u8 = 0x40;

pub(crate) const DIRECT_APPLY: u8 = 0x80;
const DIRECT_HIGH_START: u8 = 0x10;
pub(crate) const LEDS_PER_PACKET: usize = 20;
pub(crate) const ONBOARD_DIRECT_CHANNEL: u8 = 0x04;
/// ARGB headers use direct channels 0..=3; channel 4 belongs to the onboard LEDs.
const MAX_ARGB_HEADERS: usize = 4;

/// Config table offsets (section 4.2; `table[0]` is byte 4 of the reply).
const TABLE_ARGB_HEADERS: usize = 0x02;
/// ARGB header `i`'s 6-byte record starts at `0x03 + 6·i`; its byte 1 is the mode.
const TABLE_RECORDS: usize = 0x03;
const RECORD_LEN: usize = 6;
const TABLE_FIXED_LEDS: usize = 0x1B;
/// A header record's mode byte in Gen 2 mode (`00` is Gen 1).
const HEADER_GEN2: u8 = 0x02;

const MODE_OFF: u8 = 0x00;
const MODE_COLOR_CYCLE: u8 = 0x04;
const MODE_RAINBOW: u8 = 0x05;
pub(crate) const MODE_DIRECT: u8 = 0xFF;

/// How long after a start the mode messages go out again, each time with the frame then
/// written: some boards drop them for about 12 s after the USB device appears (section 7,
/// Start step 4). Never later: LEDs already in direct mode flicker with each.
const MODE_AGAIN: [Duration; 3] = [Duration::from_secs(5), Duration::from_secs(15), Duration::from_secs(30)];
/// Black LEDs an ARGB header without LEDs gets while another one has some: one packet.
/// Header 1 gets it with every frame of the others, as it did when a part on it was
/// what brought another header's light back; the rest only with the mode messages.
const IDLE_LEDS: usize = LEDS_PER_PACKET;
/// And how many when it is taken: what hangs on it goes dark as a whole. The most a
/// header takes in Gen 1 mode.
const IDLE_TAKEN_LEDS: usize = board::GEN1_HEADER_MAX;

const OPTION_ON_EXIT: &str = "on_exit";
/// The user's choice to send the Gen 1 switch (off by default).
const OPTION_GEN1: &str = "argb_gen1_switch";
/// The key the Gen 1 option had while it was on by default and went out at every
/// start. A value saved under it was given without the warning that the board may
/// store the switch, so it is accepted and ignored: the user turns the new option on
/// to switch.
const OPTION_GEN1_OLD: &str = "argb_gen1";
/// `[EC 52 53 00 01]`: puts the ARGB headers in Gen 1 mode (section 4.7). In Gen 2
/// mode, which Armoury Crate sets for Gen 2 gear, direct colours are not shown
/// reliably, which looks like flicker; Gen 1 still drives Gen 2 fans and strips as
/// plain ARGB.
///
/// Whether the controller keeps the mode in flash isn't known (Armoury Crate never
/// sends this message and stores the header mode with a different, stored write:
/// `asus-save-semantics.md` section 4.1 and question 1), so it never goes out on
/// Candela's own account. Only when the user has turned on option
/// `argb_gen1_switch` (off by default; its help says the board may keep the switch
/// and Candela can't undo it), and only while the config table says a header
/// Candela drives is in Gen 2 mode (its record's mode byte is 02); the allow-list
/// refuses it otherwise. Then the firmware gets [`GEN1_SETTLE`], any reply is
/// dropped and the table is read again to log whether it took. Either way it goes
/// out at most once per open: not again at later starts (wake, resume), only after
/// the user turns the option off and on again. The candidate volatile alternative
/// `EC 38` stays forbidden (section 11).
const GEN1_PACKET: [u8; 5] = [REPORT_ID, 0x52, 0x53, 0x00, 0x01];
/// After the Gen 1 switch the firmware gets this long before the next message.
const GEN1_SETTLE: Duration = Duration::from_millis(50);

/// What the LEDs do when Candela releases the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExitMode {
    ColorCycle,
    Rainbow,
    Off,
    KeepLast,
}

impl ExitMode {
    const ALL: [ExitMode; 4] = [
        ExitMode::ColorCycle,
        ExitMode::Rainbow,
        ExitMode::Off,
        ExitMode::KeepLast,
    ];

    fn label(self) -> &'static str {
        match self {
            ExitMode::ColorCycle => "Colour cycle (hardware effect)",
            ExitMode::Rainbow => "Rainbow (hardware effect)",
            ExitMode::Off => "Off",
            ExitMode::KeepLast => "Keep the last colours",
        }
    }

    fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.label() == label)
    }

    /// The effect to run on every channel, or `None` to leave direct mode alone.
    fn hardware_mode(self) -> Option<u8> {
        match self {
            ExitMode::ColorCycle => Some(MODE_COLOR_CYCLE),
            ExitMode::Rainbow => Some(MODE_RAINBOW),
            ExitMode::Off => Some(MODE_OFF),
            ExitMode::KeepLast => None,
        }
    }

    /// Keeps the last colours where hardware effects are reported broken (0x1BED)
    /// and where the controller didn't describe its channels (no effect goes out
    /// there); a colour cycle elsewhere.
    fn default_for(pid: u16, described: bool) -> Self {
        if pid == PID_1BED || !described {
            ExitMode::KeepLast
        } else {
            ExitMode::ColorCycle
        }
    }
}

/// What the controller's config table says is connected (section 4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BoardLayout {
    /// The board's own LEDs on the fixed channel, the 12 V headers not counted.
    onboard: usize,
    /// 12 V RGB headers: one "LED" each, sent after the onboard LEDs. The table
    /// doesn't give their number (byte 0x1D isn't it, description section 14.1), so
    /// only boards whose spec page Candela knows have any
    /// ([`BoardLayout::with_rgb_headers`]).
    rgb_headers: usize,
    /// ARGB headers; header `i` is direct channel `i`.
    argb_headers: usize,
    /// Each ARGB header's mode byte: `00` Gen 1, `02` Gen 2.
    modes: [u8; MAX_ARGB_HEADERS],
}

impl BoardLayout {
    /// Reads the 60-byte config table (`table[0]` is byte 4 of the reply).
    fn from_table(table: &[u8]) -> Self {
        let byte = |i: usize| table.get(i).copied().unwrap_or(0);
        let argb_headers = usize::from(byte(TABLE_ARGB_HEADERS)).min(MAX_ARGB_HEADERS);
        let mut modes = [0; MAX_ARGB_HEADERS];
        for (i, mode) in modes.iter_mut().enumerate().take(argb_headers) {
            *mode = byte(TABLE_RECORDS + RECORD_LEN * i + 1);
        }
        BoardLayout {
            onboard: usize::from(byte(TABLE_FIXED_LEDS)),
            rgb_headers: 0,
            argb_headers,
            modes,
        }
    }

    /// The layout with the board's documented 12 V header count, when the fixed
    /// channel has room for it. Only the split changes; the fixed channel keeps its
    /// LED count.
    fn with_rgb_headers(self, rgb_headers: usize) -> Self {
        let total = self.fixed_leds();
        if rgb_headers > total {
            return self;
        }
        BoardLayout {
            onboard: total - rgb_headers,
            rgb_headers,
            ..self
        }
    }

    /// LEDs on the fixed direct channel (onboard LEDs, then 12 V headers).
    fn fixed_leds(&self) -> usize {
        self.onboard + self.rgb_headers
    }

    /// Whether ARGB header `i` is in Gen 2 mode.
    fn gen2(&self, i: usize) -> bool {
        i < self.argb_headers && self.modes[i] == HEADER_GEN2
    }

    fn any_gen2(&self) -> bool {
        (0..self.argb_headers).any(|i| self.gen2(i))
    }

    /// The headers' modes in words, for the log: "Gen1, Gen1, Gen2".
    fn modes_text(&self) -> String {
        if self.argb_headers == 0 {
            return "none".into();
        }
        self.modes[..self.argb_headers]
            .iter()
            .map(|&m| match m {
                0 => "Gen1".to_string(),
                HEADER_GEN2 => "Gen2".to_string(),
                m => format!("mode {m:02x}"),
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// What an effect channel drives, by the type byte of its description.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// `1x`: the fixed LEDs (the board's own, then the 12 V headers).
    Fixed,
    /// `2n`: ARGB header `n`, counted from 0.
    Header(u8),
    /// Any other type: never driven.
    Other,
}

/// One effect channel as the controller describes it. The reply's byte 5, reported
/// as the channel's LED limit, isn't used: the log shows it with the whole reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Described {
    channel: u8,
    kind: Kind,
}

/// The reply to `EC 31 cc`, `EC B1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Description {
    Channel(Described),
    /// Type 00: no such channel, the list ends.
    End,
    /// The reply names this other channel: the list ends.
    Other(u8),
}

/// Reads the reply `EC 31 cc tt 00 xx` to the description of `channel`.
fn parse_description(reply: &[u8], channel: u8) -> Description {
    let byte = |i: usize| reply.get(i).copied().unwrap_or(0);
    if byte(2) != channel {
        return Description::Other(byte(2));
    }
    let kind = match byte(3) {
        0x00 => return Description::End,
        t if t >> 4 == 0x1 => Kind::Fixed,
        t if t >> 4 == 0x2 => Kind::Header(t & 0x0F),
        _ => Kind::Other,
    };
    Description::Channel(Described { channel, kind })
}

/// What the controller said about its effect channels (section 7, Open step 4).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Survey {
    /// The channels it described, in order.
    channels: Vec<Described>,
    /// Every reply as it came, to its last byte that isn't zero (at least to byte 5).
    replies: Vec<Vec<u8>>,
    /// Why the list ended.
    end: String,
}

impl Survey {
    /// The answers for the log: "ec 31 00 10 00 01 | … | ec 31 06 00 00 00 (end)".
    fn text(&self) -> String {
        let replies: Vec<String> = self.replies.iter().map(|r| hex(r)).collect();
        if replies.is_empty() {
            format!("({})", self.end)
        } else {
            format!("{} ({})", replies.join(" | "), self.end)
        }
    }
}

/// Which effect channels drive which LEDs (section 4.6).
#[derive(Clone, Debug, PartialEq, Eq)]
struct EffectMap {
    /// The effect channels of the fixed LEDs (the board's own and the 12 V headers);
    /// a board may have several.
    fixed: Vec<u8>,
    /// Each ARGB header's effect channel; `None` when the controller described none.
    headers: Vec<Option<u8>>,
    /// The controller described its channels; otherwise they are guessed.
    described: bool,
}

impl EffectMap {
    /// What the controller described (way 1 of section 4.6), or `None` when it
    /// described no channel at all.
    fn from_descriptions(channels: &[Described], argb_headers: usize) -> Option<Self> {
        if channels.is_empty() {
            return None;
        }
        let fixed = channels
            .iter()
            .filter(|d| d.kind == Kind::Fixed)
            .map(|d| d.channel)
            .collect();
        let headers = (0..argb_headers)
            .map(|i| {
                channels
                    .iter()
                    .find(|d| d.kind == Kind::Header(i as u8))
                    .map(|d| d.channel)
            })
            .collect();
        Some(EffectMap {
            fixed,
            headers,
            described: true,
        })
    }

    /// The guess from the firmware name (way 2), for a controller that describes no
    /// channel: on `AULA3-AR32` ARGB header `i` on `i` and the fixed LEDs on `n` (the
    /// number of headers), otherwise the fixed LEDs on 0 and header `i` on `i + 1`;
    /// header `i` on `i` either way on a board without fixed LEDs.
    fn guess(firmware: &str, layout: &BoardLayout) -> Self {
        let n = layout.argb_headers as u8;
        let (fixed, first_header) = if layout.fixed_leds() == 0 {
            (Vec::new(), 0)
        } else if firmware.starts_with("AULA3-AR32") {
            (vec![n], 0)
        } else {
            (vec![0], 1)
        };
        EffectMap {
            fixed,
            headers: (0..n).map(|i| Some(first_header + i)).collect(),
            described: false,
        }
    }

    /// The map for the log: "fixed LEDs on 0, 1, 2; ARGB header 1 on 3; …".
    fn text(&self, layout: &BoardLayout) -> String {
        let mut parts = Vec::new();
        if layout.fixed_leds() > 0 {
            parts.push(if self.fixed.is_empty() {
                "fixed LEDs on no channel".to_string()
            } else {
                let list: Vec<String> = self.fixed.iter().map(u8::to_string).collect();
                format!("fixed LEDs on {}", list.join(", "))
            });
        }
        for (i, channel) in self.headers.iter().enumerate() {
            parts.push(match channel {
                Some(c) => format!("ARGB header {} on {c}", i + 1),
                None => format!("ARGB header {} on no channel", i + 1),
            });
        }
        if parts.is_empty() {
            "no LEDs".into()
        } else {
            parts.join("; ")
        }
    }

    /// The groups a controller that describes its channels names no channel for: they
    /// get no mode message, so Candela can't switch them to its colours.
    fn unlisted(&self, layout: &BoardLayout) -> Vec<String> {
        let mut groups = Vec::new();
        if !self.described {
            return groups;
        }
        if layout.fixed_leds() > 0 && self.fixed.is_empty() {
            groups.push("the onboard LEDs".to_string());
        }
        for (i, channel) in self.headers.iter().enumerate() {
            if channel.is_none() {
                groups.push(format!("ARGB header {}", i + 1));
            }
        }
        groups
    }
}

/// When the mode messages go out again after a start (section 7, Start step 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ModeRepeat {
    /// When the start sent them first.
    started: Instant,
    /// How many of [`MODE_AGAIN`] are over.
    done: usize,
}

impl ModeRepeat {
    fn new(now: Instant) -> Self {
        ModeRepeat { started: now, done: 0 }
    }

    /// How many of [`MODE_AGAIN`] have come by `now`.
    fn come(&self, now: Instant) -> usize {
        MODE_AGAIN.iter().filter(|&&after| now >= self.started + after).count()
    }

    /// Whether they go out with a frame written at `now`.
    fn due(&self, now: Instant) -> bool {
        self.come(now) > self.done
    }

    fn sent(&mut self, now: Instant) {
        self.done = self.come(now);
    }
}

/// LEDs that take one channel's colours: the fixed LEDs (direct channel 4) or one
/// ARGB header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Group {
    direct: u8,
    leds: usize,
}

/// Facts about the opened interface, gathered by [`open`].
struct Meta {
    id: String,
    name: String,
    location: String,
    serial: Option<String>,
    pid: u16,
    /// The board, if Candela knows it.
    spec: Option<&'static BoardSpec>,
}

/// An ASUS Aura USB motherboard controller.
struct AuraUsb<I: HidIo> {
    io: I,
    /// What may go out (`gate.rs`).
    gate: Gate,
    info: DeviceInfo,
    pid: u16,
    layout: BoardLayout,
    /// Which effect channels drive which LEDs.
    effects: EffectMap,
    /// The board's outputs, and the zones and drawing they make.
    board: AuraBoard,
    built: BuiltModel,
    on_exit: ExitMode,
    /// The user turned on the Gen 1 switch (see [`GEN1_PACKET`]); off by default.
    gen1: bool,
    /// The Gen 1 switch went out since the controller was opened or the user last
    /// turned the option on: not again.
    gen1_sent: bool,
    /// The config table was read at open and no start used it yet.
    table_fresh: bool,
    /// Effect channels this driver switched to direct mode since the last stop.
    taken: BTreeSet<u8>,
    /// When the mode messages go out again; `None` while stopped.
    repeat: Option<ModeRepeat>,
    /// Per group (frame order): colours last sent; empty when unknown, which forces a
    /// resend.
    sent: Vec<Vec<Rgb>>,
    /// Per group: how many LEDs may still show a colour Candela sent. More than the
    /// group has now, after its header was shortened, until they got black.
    lit: Vec<usize>,
}

impl<I: HidIo> AuraUsb<I> {
    /// Reads the firmware name, the config table and the channel descriptions, and
    /// builds the zones (section 7, Open).
    fn new(io: I, meta: Meta) -> DeviceResult<Self> {
        let nothing = BoardLayout::from_table(&[]);
        let mut dev = AuraUsb {
            io,
            gate: Gate::new(),
            info: DeviceInfo {
                id: meta.id,
                name: meta.name,
                vendor: "ASUS".into(),
                kind: DeviceKind::Motherboard,
                driver: DRIVER.into(),
                location: meta.location,
                serial: meta.serial,
                firmware: None,
                product: meta.spec.map(|s| s.product.to_string()),
            },
            pid: meta.pid,
            layout: nothing,
            effects: EffectMap::guess("", &nothing),
            board: AuraBoard::new(meta.spec, 0, 0, 0),
            built: AuraBoard::new(None, 0, 0, 0).model(),
            on_exit: ExitMode::default_for(meta.pid, false),
            gen1: false,
            gen1_sent: false,
            table_fresh: true,
            taken: BTreeSet::new(),
            repeat: None,
            sent: Vec::new(),
            lit: Vec::new(),
        };

        dev.drain()?;
        // The firmware name only matters when the controller doesn't describe its
        // channels; carry on without it.
        let firmware = match dev.query_retry(CMD_FIRMWARE, REPLY_FIRMWARE) {
            Ok(reply) => parse_firmware(&reply),
            Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
            Err(e) => {
                tracing::warn!("{}: no firmware name ({e})", dev.info.name);
                String::new()
            }
        };
        let table = dev.read_table().map_err(|e| match e {
            DeviceError::Timeout => DeviceError::Protocol(
                "no reply to the config-table request (EC B0) within 100 ms".into(),
            ),
            e => e,
        })?;
        dev.layout = BoardLayout::from_table(&table);
        if let Some(spec) = dev.board.spec {
            dev.layout = dev.layout.with_rgb_headers(spec.rgb_headers);
        }
        dev.gate.set_gen2(dev.layout.any_gen2());
        tracing::debug!(
            "{}: config table {:02x?}, {:?}",
            dev.info.name,
            table,
            dev.layout
        );
        dev.build_zones();
        dev.sent = vec![Vec::new(); dev.groups().len()];
        dev.lit = vec![0; dev.sent.len()];
        let survey = dev.survey()?;
        dev.effects = EffectMap::from_descriptions(&survey.channels, dev.layout.argb_headers)
            .unwrap_or_else(|| EffectMap::guess(&firmware, &dev.layout));
        dev.on_exit = ExitMode::default_for(dev.pid, dev.effects.described);
        let shown = if firmware.is_empty() { "unknown" } else { firmware.as_str() };
        dev.log_channels(&format!("Aura firmware {shown}"), &survey);
        if !firmware.is_empty() {
            dev.info.firmware = Some(firmware);
        }
        Ok(dev)
    }

    /// One info line with the controller's channel descriptions as they came and
    /// what this driver makes of them, so a user's log settles which effect channel
    /// drives which LEDs.
    fn log_channels(&self, context: &str, survey: &Survey) {
        tracing::info!(
            "{}: {context}, ARGB headers {}; channel descriptions (EC 31 cc, EC B1): {}; \
             effect channels {}: {}",
            self.info.name,
            self.layout.modes_text(),
            survey.text(),
            if self.effects.described {
                "as described"
            } else {
                "guessed from the firmware name"
            },
            self.effects.text(&self.layout)
        );
    }

    fn build_zones(&mut self) {
        let l = self.layout;
        self.board = AuraBoard::new(self.board.spec, l.onboard, l.rgb_headers, l.argb_headers);
        self.built = self.board.model();
    }

    /// The groups in frame order with their current LED counts.
    fn groups(&self) -> Vec<Group> {
        let l = self.layout;
        let mut out = Vec::with_capacity(1 + l.argb_headers);
        if l.fixed_leds() > 0 {
            out.push(Group {
                direct: ONBOARD_DIRECT_CHANNEL,
                leds: l.fixed_leds(),
            });
        }
        for i in 0..l.argb_headers {
            out.push(Group {
                direct: i as u8,
                leds: self.header_leds(i),
            });
        }
        out
    }

    /// LEDs set on ARGB header `i`.
    fn header_leds(&self, i: usize) -> usize {
        self.board.argb.get(i).copied().unwrap_or(0)
    }

    /// Whether an ARGB header has LEDs set.
    fn any_header_lit(&self) -> bool {
        self.board.argb.iter().any(|&n| n > 0)
    }

    /// The effect channels Candela takes, ascending: every fixed one when the board
    /// has fixed LEDs, and those of all ARGB headers once one of them has LEDs set.
    /// Before that the headers are left to the board and keep its own effect.
    fn driven_channels(&self) -> Vec<u8> {
        let mut out = Vec::new();
        if self.layout.fixed_leds() > 0 {
            out.extend(&self.effects.fixed);
        }
        if self.any_header_lit() {
            out.extend(self.effects.headers.iter().flatten());
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Whether Candela holds the ARGB header on direct channel `direct` in direct
    /// mode.
    fn in_direct_mode(&self, direct: u8) -> bool {
        self.effects
            .headers
            .get(usize::from(direct))
            .is_some_and(|c| c.is_some_and(|c| self.taken.contains(&c)))
    }

    /// Sends `packet` if the allow-list lets it out.
    fn write(&mut self, packet: &[u8; PACKET_LEN]) -> DeviceResult<()> {
        self.gate.check(packet).map_err(DeviceError::Protocol)?;
        self.io.write(packet).map(|_| ()).map_err(classify)
    }

    /// Direct mode (`EC 35 cc 00 00 FF`) on each of `channels`.
    fn send_modes(&mut self, channels: &[u8]) -> DeviceResult<()> {
        for &channel in channels {
            self.write(&effect_packet(channel, MODE_DIRECT))?;
            self.taken.insert(channel);
        }
        Ok(())
    }

    /// Takes `channels` for Candela: direct mode, and what the ARGB headers without
    /// LEDs among them showed goes dark with the next frame. Says in the log what is
    /// driven, so that a report shows which header has how many LEDs.
    fn take(&mut self, channels: &[u8]) -> DeviceResult<()> {
        let fixed = usize::from(self.layout.fixed_leds() > 0);
        let mut headers = Vec::new();
        for (i, channel) in self.effects.headers.iter().enumerate() {
            let leds = self.header_leds(i);
            headers.push(format!("{}: {leds}", i + 1));
            if leds == 0 && channel.is_some_and(|c| channels.contains(&c)) {
                let lit = &mut self.lit[fixed + i];
                *lit = (*lit).max(IDLE_TAKEN_LEDS);
            }
        }
        self.send_modes(channels)?;
        if !channels.is_empty() {
            tracing::info!(
                "{}: direct mode on effect channels {channels:?}; LEDs set on the ARGB headers: {}",
                self.info.name,
                if headers.is_empty() { "none".to_string() } else { headers.join(", ") }
            );
        }
        Ok(())
    }

    /// Drops what waits in the input queue (section 3): a reply that came late would
    /// otherwise pass for the next one.
    fn drain(&mut self) -> DeviceResult<()> {
        let mut buf = [0u8; PACKET_LEN];
        for _ in 0..DRAIN_MAX {
            match self.io.read_timeout(&mut buf, DRAIN_WAIT_MS).map_err(classify) {
                Ok(0) | Err(DeviceError::Timeout) => return Ok(()),
                Ok(n) => tracing::trace!(
                    "{}: dropping report {:02x?}",
                    self.info.name,
                    &buf[..n.min(8)]
                ),
                Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                Err(e) => {
                    tracing::debug!("{}: emptying the input queue: {e}", self.info.name);
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// Sends `[EC cmd]` and waits for the reply `[EC reply_code ...]`.
    fn query(&mut self, cmd: u8, reply_code: u8) -> DeviceResult<[u8; PACKET_LEN]> {
        self.write(&request(cmd))?;
        self.wait_reply(reply_code)
    }

    /// Waits at most 100 ms for the report `[EC reply_code ...]`, skipping others.
    fn wait_reply(&mut self, reply_code: u8) -> DeviceResult<[u8; PACKET_LEN]> {
        let deadline = Instant::now() + REPLY_TIMEOUT;
        let mut buf = [0u8; PACKET_LEN];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(DeviceError::Timeout);
            }
            buf.fill(0);
            let n = self
                .io
                .read_timeout(&mut buf, timeout_ms(left))
                .map_err(classify)?;
            if n >= 2 && buf[0] == REPORT_ID && buf[1] == reply_code {
                return Ok(buf);
            }
            tracing::trace!(
                "{}: skipping report {:02x?}",
                self.info.name,
                &buf[..n.min(8)]
            );
        }
    }

    fn query_retry(&mut self, cmd: u8, reply_code: u8) -> DeviceResult<[u8; PACKET_LEN]> {
        let mut last = DeviceError::Timeout;
        for _ in 0..QUERY_ATTEMPTS {
            match self.query(cmd, reply_code) {
                Ok(reply) => return Ok(reply),
                Err(DeviceError::Timeout) => last = DeviceError::Timeout,
                Err(e) => return Err(e),
            }
        }
        Err(last)
    }

    /// The 60-byte config table (`EC B0`).
    fn read_table(&mut self) -> DeviceResult<Vec<u8>> {
        let reply = self.query_retry(CMD_CONFIG, REPLY_CONFIG)?;
        Ok(reply[4..4 + TABLE_LEN].to_vec())
    }

    /// Asks the controller what each of its effect channels drives (section 4.6,
    /// way 1): `EC 31 cc` and `EC B1` for `cc` from 0 until it says "no such
    /// channel", stays silent or names another channel, at most 16. Read only, as
    /// Armoury Crate does at every start: the select only picks what `B1` describes.
    fn survey(&mut self) -> DeviceResult<Survey> {
        let mut survey = Survey::default();
        for channel in 0..EFFECT_CHANNELS {
            let reply = match self.describe(channel) {
                Ok(reply) => reply,
                Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                Err(DeviceError::Timeout) => {
                    survey.end = format!("no reply for channel {channel}");
                    return Ok(survey);
                }
                Err(e) => {
                    survey.end = format!("channel {channel}: {e}");
                    return Ok(survey);
                }
            };
            survey.replies.push(trimmed(&reply));
            match parse_description(&reply, channel) {
                Description::Channel(d) => survey.channels.push(d),
                Description::End => {
                    survey.end = "end".into();
                    return Ok(survey);
                }
                Description::Other(named) => {
                    survey.end = format!("channel {named} named when asked for {channel}");
                    return Ok(survey);
                }
            }
        }
        survey.end = format!("{EFFECT_CHANNELS} channels, the most asked");
        Ok(survey)
    }

    /// One channel's description: an empty input queue, `EC 31 cc`, `EC B1`, then
    /// the reply `EC 31 …`; asked once more when none comes (section 5).
    fn describe(&mut self, channel: u8) -> DeviceResult<[u8; PACKET_LEN]> {
        let mut last = DeviceError::Timeout;
        for _ in 0..QUERY_ATTEMPTS {
            self.drain()?;
            self.write(&select_packet(channel))?;
            self.write(&request(CMD_DESCRIBE))?;
            match self.wait_reply(REPLY_DESCRIBE) {
                Ok(reply) => return Ok(reply),
                Err(DeviceError::Timeout) => last = DeviceError::Timeout,
                Err(e) => return Err(e),
            }
        }
        Err(last)
    }

    /// Takes the ARGB headers' modes from a config table read again; the zones stay
    /// as they were opened.
    fn set_modes(&mut self, table: &[u8]) {
        let fresh = BoardLayout::from_table(table);
        if fresh.argb_headers != self.layout.argb_headers
            || fresh.onboard != self.layout.fixed_leds()
        {
            tracing::debug!(
                "{}: the config table changed since the controller was opened: {table:02x?}",
                self.info.name
            );
        }
        self.layout.modes = fresh.modes;
        self.gate.set_gen2(self.layout.any_gen2());
    }

    /// Reads the config table again for the ARGB headers' modes, keeping those read
    /// before when no reply comes.
    fn refresh_modes(&mut self) -> DeviceResult<()> {
        match self.read_table() {
            Ok(table) => self.set_modes(&table),
            Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
            Err(e) => tracing::debug!(
                "{}: no config table ({e}); the ARGB header modes stay as read before",
                self.info.name
            ),
        }
        Ok(())
    }

    /// Whether the user's option still allows the Gen 1 switch: on, and it didn't go
    /// out since the controller was opened or the option was turned on.
    fn gen1_allowed(&self) -> bool {
        self.gen1 && !self.gen1_sent
    }

    /// Lets the allow-list pass the Gen 1 switch only while [`Self::gen1_allowed`].
    fn sync_gen1_gate(&mut self) {
        self.gate.allow_gen1(self.gen1_allowed());
    }

    /// Whether the Gen 1 switch is due (see [`GEN1_PACKET`]): the user's option
    /// allows it and an ARGB header with LEDs set is in Gen 2 mode by the last table
    /// read.
    fn gen1_due(&self) -> bool {
        self.gen1_allowed()
            && (0..self.layout.argb_headers)
                .any(|i| self.layout.gen2(i) && self.header_leds(i) > 0)
    }

    /// The Gen 1 switch when it is due: then [`GEN1_SETTLE`] for the firmware, any
    /// reply dropped, and the table read again to see it took (description 14.2,
    /// cause 4). The channels are described again too: a board in Gen 2 mode may
    /// number them otherwise (section 4.6).
    fn switch_to_gen1(&mut self, now: Instant) -> DeviceResult<()> {
        if !self.gen1_due() {
            return Ok(());
        }
        let name = self.info.name.clone();
        tracing::info!(
            "{name}: ARGB headers {}: switching them to Gen 1",
            self.layout.modes_text()
        );
        let mut packet = [0u8; PACKET_LEN];
        packet[..GEN1_PACKET.len()].copy_from_slice(&GEN1_PACKET);
        // Once, whatever the write's outcome: the write itself still passes the
        // allow-list, which is closed again right after.
        self.gen1_sent = true;
        let sent = self.write(&packet);
        self.sync_gen1_gate();
        sent?;
        // Channels taken before may have lost direct mode with the switch (cause 3):
        // every driven channel takes it again with the next frame, all colours go
        // again, and the repeats start over.
        self.taken.clear();
        for sent in &mut self.sent {
            sent.clear();
        }
        if self.repeat.is_some() {
            self.repeat = Some(ModeRepeat::new(now));
        }
        std::thread::sleep(GEN1_SETTLE);
        self.drain()?;
        match self.read_table() {
            Ok(table) => {
                self.set_modes(&table);
                if self.layout.any_gen2() {
                    tracing::warn!(
                        "{name}: ARGB headers still {} after the Gen 1 switch; it isn't sent \
                         again",
                        self.layout.modes_text()
                    );
                }
            }
            Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
            Err(e) => {
                tracing::warn!(
                    "{name}: no config table after the Gen 1 switch ({e}); it isn't sent again"
                );
            }
        }
        let survey = self.survey()?;
        let argb_headers = self.layout.argb_headers;
        if let Some(map) = EffectMap::from_descriptions(&survey.channels, argb_headers) {
            self.effects = map;
        }
        self.log_channels("after the Gen 1 switch", &survey);
        Ok(())
    }

    /// Takes control at `now` (section 7, Start): the Gen 1 switch if a driven
    /// header needs it, then direct mode on the effect channels of every LED Candela
    /// drives; they get it again three times in the first 30 s ([`MODE_AGAIN`]).
    fn start_at(&mut self, now: Instant) -> DeviceResult<()> {
        for sent in &mut self.sent {
            sent.clear();
        }
        let r = self.take_control(now);
        if let Err(e) = &r
            && !matches!(e, DeviceError::Disconnected)
        {
            // The worker won't call `stop` after a failed start: release what we took.
            let _ = self.stop();
        }
        r
    }

    fn take_control(&mut self, now: Instant) -> DeviceResult<()> {
        // While the user's switch is on and hasn't gone out yet, every start but the
        // first after opening reads the table again (a read only): the board may be
        // in Gen 2 mode after wake or another program.
        if self.gen1_allowed() && !self.table_fresh && self.board.argb.iter().any(|&n| n > 0) {
            self.refresh_modes()?;
        }
        self.table_fresh = false;
        self.switch_to_gen1(now)?;
        let channels = self.driven_channels();
        self.take(&channels)?;
        self.repeat = Some(ModeRepeat::new(now));
        Ok(())
    }

    /// Shows a frame written at `now`: the mode messages first when they are due,
    /// or for headers taken while running; then the colours of each group that
    /// changed (all of them after mode messages), and black for the headers without
    /// LEDs ([`IDLE_LEDS`]).
    fn frame_at(&mut self, colors: &[Rgb], now: Instant) -> DeviceResult<()> {
        let groups = self.groups();
        let expected: usize = groups.iter().map(|g| g.leds).sum();
        if colors.len() != expected {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {expected}",
                colors.len()
            )));
        }
        // A header given LEDs while running may need the Gen 1 switch first.
        self.switch_to_gen1(now)?;
        let driven = self.driven_channels();
        let again = self.repeat.is_some_and(|r| r.due(now));
        if again {
            self.send_modes(&driven)?;
            if let Some(r) = &mut self.repeat {
                r.sent(now);
            }
            for sent in &mut self.sent {
                sent.clear();
            }
        } else {
            let missing: Vec<u8> = driven
                .into_iter()
                .filter(|c| !self.taken.contains(c))
                .collect();
            if !missing.is_empty() {
                self.take(&missing)?;
            }
        }
        // Whether an ARGB header gets colours now: then header 1 gets a packet too.
        let mut at = 0;
        let mut moves = false;
        for (g, sent) in groups.iter().zip(&self.sent) {
            moves |= g.leds > 0 && g.direct != ONBOARD_DIRECT_CHANNEL && *sent != colors[at..at + g.leds];
            at += g.leds;
        }
        let mut offset = 0;
        for (i, g) in groups.into_iter().enumerate() {
            let slice = &colors[offset..offset + g.leds];
            offset += g.leds;
            // LEDs past the new end of a shortened header would keep their colour:
            // black for them, once. A header at 0 LEDs that isn't in direct mode (any
            // more) shows the board's own effect and gets nothing.
            let held = self.in_direct_mode(g.direct);
            let cut = self.lit[i] > g.leds && (g.leds > 0 || held);
            if !cut && g.leds == 0 {
                if held && moves && (again || g.direct == 0) {
                    for packet in direct_packets(g.direct, &[Rgb::BLACK; IDLE_LEDS]) {
                        self.write(&packet)?;
                    }
                }
                continue;
            }
            if !cut && self.sent[i] == slice {
                continue;
            }
            self.sent[i].clear();
            let mut shown = slice.to_vec();
            shown.resize(self.lit[i].max(g.leds), Rgb::BLACK);
            self.lit[i] = shown.len();
            for packet in direct_packets(g.direct, &shown) {
                self.write(&packet)?;
            }
            self.lit[i] = g.leds;
            self.sent[i] = slice.to_vec();
        }
        Ok(())
    }

    /// Lets go of the effect channels taken: each gets effect `mode` from RAM when
    /// given, but only if the controller described its channels (never a guessed
    /// one, description 14.3 step 6); otherwise they keep the last colours. The next
    /// start takes them back.
    fn release(&mut self, mode: Option<u8>) -> DeviceResult<()> {
        let mut result = Ok(());
        let taken = std::mem::take(&mut self.taken);
        if let Some(mode) = mode.filter(|_| self.effects.described) {
            for channel in taken {
                let r = self.write(&effect_packet(channel, mode));
                if result.is_ok() {
                    result = r;
                }
            }
        }
        self.repeat = None;
        for sent in &mut self.sent {
            sent.clear();
        }
        result
    }

    fn argb_zone(&self, zone: usize) -> Option<usize> {
        zone.checked_sub(self.board.first_argb_zone())
            .filter(|i| *i < self.layout.argb_headers)
    }

    fn gen1_option(&self) -> DeviceOption {
        DeviceOption::boolean(
            OPTION_GEN1,
            "Switch the ARGB headers to Gen 1",
            "Off by default. Turn it on if the LEDs on an ARGB header flicker or don't follow \
             Candela: when the board says a header Candela drives is in Gen 2 mode (Armoury \
             Crate sets it for Gen 2 gear), Candela then sends the switch to Gen 1 mode that \
             OpenRGB and SignalRGB use, once. Gen 1 drives Gen 2 fans and strips as ordinary \
             ARGB, up to 120 LEDs per header. The board may store this switch: if it does, the \
             headers stay in Gen 1 after a restart and Candela can't undo it (turning this off \
             sends nothing; Armoury Crate's Gen 1/Gen 2 setting can change it back).",
            self.gen1,
            false,
        )
    }

    fn on_exit_option(&self) -> DeviceOption {
        let default = ExitMode::default_for(self.pid, self.effects.described);
        let mut help = String::from(
            "What the LEDs do when Candela stops or pauses. No known command reloads the effect \
             saved by Armoury Crate, and Candela never writes the controller's flash, so the \
             chosen hardware effect runs from RAM until Armoury Crate or the board sets the \
             saved one again.",
        );
        if self.pid == PID_1BED {
            help.push_str(
                " Hardware effects are reported broken on this controller (0x1BED), so the \
                 default keeps the last colours.",
            );
        }
        if !self.effects.described {
            help.push_str(
                " This controller didn't say which of its channels drives which LEDs, so it gets \
                 no hardware effect, Off included (it could land on the wrong LEDs): the LEDs \
                 keep the last colours.",
            );
        }
        DeviceOption {
            key: OPTION_ON_EXIT.into(),
            label: "When Candela stops".into(),
            help,
            kind: OptionKind::Choice {
                options: ExitMode::ALL
                    .iter()
                    .map(|m| m.label().to_string())
                    .collect(),
            },
            value: self.on_exit.label().into(),
            default: default.label().into(),
            group: None,
            on_device: false,
            for_now: false,
        }
    }
}

impl<I: HidIo> Device for AuraUsb<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.built.zones
    }

    fn drawing(&self) -> Option<Drawing> {
        Some(self.built.drawing.clone())
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities::live(30.0).with_note(
            "ARGB header LED counts can't be read from the controller: set each header's size to \
             the number of LEDs connected. A header left at 0 LEDs stays dark once another one has \
             LEDs set; while none has any, they keep the board's own effect.",
        );
        if self.board.spec.is_none() && self.layout.fixed_leds() > 0 {
            caps = caps.with_note(
                "The controller doesn't say how many of the onboard LEDs are 12 V RGB headers: \
                 those are the last ones, one LED each.",
            );
        }
        if let Some(spec) = self.board.spec {
            let limits = match spec.total_max {
                Some(total) if spec.header_max < total => format!(
                    "Headers take at most {} LEDs each and {total} together (the board manual's \
                     Gen1 and Gen2 limits). ",
                    spec.header_max
                ),
                Some(total) => format!(
                    "Headers take at most {total} LEDs together (ASUS's Gen2 limit); in Gen1 mode \
                     ASUS allows {} on each. ",
                    board::GEN1_HEADER_MAX
                ),
                None => String::new(),
            };
            caps = caps.with_note(format!(
                "{limits}Which controller channel is which header is a guess from the manual: \
                 check with Identify in LED layout."
            ));
        }
        if !self.effects.described {
            caps = caps.with_note(
                "The controller didn't say which of its channels drives which LEDs, so Candela \
                 guesses from its firmware name and sends it no hardware effects. LEDs that keep \
                 the board's own effect mean the guess is wrong.",
            );
        }
        let unlisted = self.effects.unlisted(&self.layout);
        if !unlisted.is_empty() {
            caps = caps.with_note(format!(
                "The controller lists no channel for {}, so Candela can't switch those LEDs \
                 to its colours.",
                unlisted.join(", ")
            ));
        }
        if self.pid == PID_1BED {
            caps = caps.with_note(
                "Hardware effects are reported broken on this controller (0x1BED); live \
                 colours work.",
            );
        }
        caps
    }

    fn detection(&self) -> Detection {
        // The configuration table says how many headers the board has (read at
        // open; attached-device-detection.md 4.7), not what is on them: the ARGB
        // headers are set up step by step, by lighting their LEDs.
        if self.layout.argb_headers > 0 { Detection::BOTH } else { Detection::READS }
    }

    /// The board's layout as its configuration table gave it when Candela opened it
    /// (golden packet D8): the onboard LEDs, the 12 V headers, the ARGB headers.
    fn detect_attached(&mut self) -> DeviceResult<Attached> {
        let l = self.layout;
        let mut found = Attached::default();
        if l.onboard > 0 {
            found.channels.push(AttachedChannel::of("Onboard LEDs", Vec::new()).with_leds(l.onboard));
        }
        for h in 0..l.rgb_headers {
            found
                .channels
                .push(AttachedChannel::of(format!("12 V RGB header {}", h + 1), Vec::new()).with_leds(1));
        }
        for (z, zone) in self.built.zones.iter().enumerate() {
            if self.argb_zone(z).is_some() {
                found.channels.push(AttachedChannel::unknown(zone.name.clone()));
            }
        }
        // What is on the ARGB headers each says it can't tell (`unknown`); they are
        // set up step by step (`detection().guided`).
        let plural = |n: usize| if n == 1 { "" } else { "s" };
        found.notes.push(format!(
            "The board reports {} ARGB header{}, {} 12 V RGB header{} and {} onboard LED{}.",
            l.argb_headers,
            plural(l.argb_headers),
            l.rgb_headers,
            plural(l.rgb_headers),
            l.onboard,
            plural(l.onboard)
        ));
        Ok(found)
    }

    /// The LED count only says how many colours go out, unless the user lets the
    /// headers be switched to Gen 1 ([`GEN1_PACKET`]): a header that gets LEDs may
    /// set that off, and the board may keep it.
    fn lend_ports(&self) -> Result<usize, String> {
        if self.gen1_allowed() && self.layout.any_gen2() {
            return Err("the option to switch its headers to Gen 1 is on, and lighting this one would switch it".into());
        }
        Ok(usize::MAX)
    }

    fn set_zone_size(&mut self, zone: usize, led_count: usize) -> DeviceResult<()> {
        let Some(header) = self.argb_zone(zone) else {
            return Err(DeviceError::Unsupported("zone is not resizable".into()));
        };
        self.board.resize(zone, led_count)?;
        self.built = self.board.model();
        // The group index is the header index, shifted by the fixed group if any.
        let group = header + usize::from(self.layout.fixed_leds() > 0);
        if let Some(sent) = self.sent.get_mut(group) {
            sent.clear();
        }
        Ok(())
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.start_at(Instant::now())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        self.frame_at(colors, Instant::now())
    }

    /// The board never answers a colour packet, so one it lost (often the first colours
    /// after the switch to direct mode) would stay lost while the lighting stands still:
    /// the next frame sends every group's colours again (not the mode messages: the
    /// LEDs would flicker with them).
    fn forget_shown(&mut self) {
        for sent in &mut self.sent {
            sent.clear();
        }
    }

    fn options(&self) -> Vec<DeviceOption> {
        vec![self.gen1_option(), self.on_exit_option()]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        if key == OPTION_GEN1_OLD {
            // Saved under the old wording (see OPTION_GEN1_OLD): ignored, nothing sent.
            return Ok(());
        }
        if key == OPTION_GEN1 {
            let on = self.gen1_option().check(value)?.as_bool().unwrap_or(false);
            if on != self.gen1 {
                let max = board::GEN1_HEADER_MAX;
                if on && self.board.argb.iter().any(|&n| n > max) {
                    return Err(DeviceError::Unsupported(format!(
                        "a header has more than {max} LEDs, the most in Gen 1 mode"
                    )));
                }
                self.gen1 = on;
                self.board.gen1 = on;
                self.built = self.board.model();
                // Turned on: one send allowed, also after one that didn't take.
                // Turned off: none (and nothing goes out to undo one).
                self.gen1_sent = false;
                self.sync_gen1_gate();
                if on {
                    // While running it goes out now if a driven header is in Gen 2
                    // mode; restoring saved options before `start` sends nothing.
                    if self.repeat.is_some() {
                        self.refresh_modes()?;
                        self.switch_to_gen1(Instant::now())?;
                    }
                }
            }
            return Ok(());
        }
        if key != OPTION_ON_EXIT {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        }
        let value = self.on_exit_option().check(value)?;
        let label = value.as_str().unwrap_or_default();
        self.on_exit = ExitMode::from_label(label)
            .ok_or_else(|| DeviceError::Unsupported(format!("invalid value {value} for {key}")))?;
        Ok(())
    }

    fn sleep_lighting(&self) -> SleepLighting {
        if self.pid == PID_1BED {
            return SleepLighting::off_and_dim().with_note(
                "Hardware effects are reported broken on this controller (0x1BED), so only \
                 off and dimmed.",
            );
        }
        if !self.effects.described {
            return SleepLighting::off_and_dim().with_note(
                "This controller doesn't say which of its channels drives which LEDs, so only \
                 off and dimmed: its hardware effects could land on the wrong LEDs.",
            );
        }
        SleepLighting::off_and_dim()
            .with_effect("rainbow", "Rainbow")
            .with_effect("colour-cycle", "Colour cycle")
            .with_note(
                "Some boards switch to the lighting their BIOS sets for sleep and soft off \
                 once the PC sleeps or is off.",
            )
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        let effects = self.pid != PID_1BED && self.effects.described;
        match *show {
            SleepShow::Effect("rainbow") if effects => self.release(Some(MODE_RAINBOW)),
            SleepShow::Effect("colour-cycle") if effects => self.release(Some(MODE_COLOR_CYCLE)),
            _ => candela_core::sleep::show_as_frames(self, show),
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.release(self.on_exit.hardware_mode())
    }
}

// The ASUS monitors' Aura driver (`asus_rog_monitor/aura.rs`) builds its packets with
// these three functions too, behind an allow-list of its own.

/// `[EC cmd]`, zeros after.
pub(crate) fn request(cmd: u8) -> [u8; PACKET_LEN] {
    let mut p = [0u8; PACKET_LEN];
    p[0] = REPORT_ID;
    p[1] = cmd;
    p
}

/// `[EC 31 cc]`: picks the effect channel `EC B1` describes.
fn select_packet(effect_channel: u8) -> [u8; PACKET_LEN] {
    let mut p = request(CMD_SELECT);
    p[2] = effect_channel;
    p
}

/// `[EC 35 effect_channel 00 00 mode]`.
pub(crate) fn effect_packet(effect_channel: u8, mode: u8) -> [u8; PACKET_LEN] {
    let mut p = [0u8; PACKET_LEN];
    p[..6].copy_from_slice(&[REPORT_ID, CMD_EFFECT, effect_channel, 0x00, 0x00, mode]);
    p
}

/// Direct-colour packets for one channel: `[EC 40 flags start n RGB×n]`, 20 LEDs
/// each, the last one flagged to apply.
pub(crate) fn direct_packets(direct_channel: u8, colors: &[Rgb]) -> Vec<[u8; PACKET_LEN]> {
    let total = colors.len();
    colors
        .chunks(LEDS_PER_PACKET)
        .enumerate()
        .map(|(k, chunk)| {
            let start = k * LEDS_PER_PACKET;
            let mut flags = direct_channel;
            if start >= 256 {
                flags |= DIRECT_HIGH_START;
            }
            if start + chunk.len() == total {
                flags |= DIRECT_APPLY;
            }
            let mut p = [0u8; PACKET_LEN];
            p[..5].copy_from_slice(&[
                REPORT_ID,
                CMD_DIRECT,
                flags,
                (start & 0xFF) as u8,
                chunk.len() as u8,
            ]);
            for (j, c) in chunk.iter().enumerate() {
                p[5 + 3 * j..8 + 3 * j].copy_from_slice(&[c.r, c.g, c.b]);
            }
            p
        })
        .collect()
}

/// The firmware name: bytes 2..18 of the reply, up to the first NUL, trimmed.
fn parse_firmware(reply: &[u8]) -> String {
    let raw = reply.get(2..18).unwrap_or(&[]);
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    raw[..end]
        .iter()
        .filter(|b| b.is_ascii_graphic() || **b == b' ')
        .map(|&b| char::from(b))
        .collect::<String>()
        .trim()
        .to_string()
}

/// A reply to its last byte that isn't zero, at least to byte 5, for the log.
fn trimmed(reply: &[u8]) -> Vec<u8> {
    let end = reply
        .iter()
        .rposition(|&b| b != 0)
        .map_or(0, |i| i + 1)
        .max(6)
        .min(reply.len());
    reply[..end].to_vec()
}

/// Bytes as lower-case hex pairs: "ec 31 00".
fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn timeout_ms(d: Duration) -> i32 {
    d.as_millis().clamp(1, i32::MAX as u128) as i32
}

/// The board name from DMI ("ROG CROSSHAIR X870E EXTREME"), when the board is an ASUS.
#[cfg(target_os = "linux")]
pub fn board_name() -> Option<String> {
    let read = |field: &str| {
        std::fs::read_to_string(format!("/sys/class/dmi/id/{field}"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let vendor = read("board_vendor")?;
    if !vendor.to_ascii_uppercase().contains("ASUS") {
        return None;
    }
    read("board_name")
}

/// The board name from the SMBIOS baseboard fields Windows copies into the registry
/// (`HKLM\HARDWARE\DESCRIPTION\System\BIOS`), when the board is an ASUS.
#[cfg(windows)]
pub fn board_name() -> Option<String> {
    let vendor = windows_bios_value("BaseBoardManufacturer")?;
    if !vendor.to_ascii_uppercase().contains("ASUS") {
        return None;
    }
    windows_bios_value("BaseBoardProduct")
}

/// A string value of `HKLM\HARDWARE\DESCRIPTION\System\BIOS` (read only).
#[cfg(windows)]
pub(crate) fn windows_bios_value(name: &str) -> Option<String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (key, value) = (wide("HARDWARE\\DESCRIPTION\\System\\BIOS"), wide(name));
    let mut buf = vec![0u16; 256];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: the key and value names are NUL-terminated, and `buf` holds `size` bytes.
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let len = (size as usize / 2).min(buf.len());
    let end = buf[..len].iter().position(|&c| c == 0).unwrap_or(len);
    let text = String::from_utf16_lossy(&buf[..end]).trim().to_string();
    (!text.is_empty()).then_some(text)
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn board_name() -> Option<String> {
    None
}

/// Opens one matched HID interface.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let dev = hid_util::open_device(api, info)?;
    let board = board_name();
    let meta = Meta {
        id: hid_util::device_id(DRIVER, info),
        spec: board.as_deref().and_then(board::find),
        name: board
            .map(|b| format!("ASUS {b}"))
            .unwrap_or_else(|| format!("ASUS {}", entry.name)),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        // The entry's id decides the model: a device rule opens a new id as the
        // device it names.
        pid: entry.pid.unwrap_or(info.product_id()),
    };
    AuraUsb::new(dev, meta).map(with_parts).map_err(|e| e.to_string())
}

/// The board with the shared parts setup on its ARGB headers (see
/// [`candela_core::with_parts`]): a header's LED total goes through
/// [`Device::set_zone_size`] with its limits, the board's total too.
fn with_parts<I: HidIo + 'static>(dev: AuraUsb<I>) -> Box<dyn Device> {
    let total = dev.board.spec.and_then(|s| s.total_max);
    WithParts::wrap(Box::new(dev), Ports::resizable().with_total(total))
}

#[cfg(test)]
mod tests;
