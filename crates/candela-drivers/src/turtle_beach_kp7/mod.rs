//! The Turtle Beach Command Series KP7 keypad (`10f5:503a`), over HID: its 33
//! lights, live.
//!
//! **Experimental**, untested on real hardware. Built from the clean-room
//! description
//! [`docs/protocols/turtle-beach-kp7.md`](../../../../docs/protocols/turtle-beach-kp7.md)
//! alone (the section numbers below are that file's) and Candela's own code.
//!
//! # Protocol
//!
//! Everything goes to interface 4 and nothing is read back ([`wire`]):
//!
//! | Report | What |
//! |---|---|
//! | feature `0E 00 01 00 00` | takes live control: without it the keypad ignores colours |
//! | output `EF 00` + 62 colour bytes | a frame's first page |
//! | output `EF 01` + 37 colour bytes + 25 × 00 | its second page |
//!
//! Both pages go out for every frame, and the last frame at least every 50 ms, also
//! when nothing changed. When they stop, the keypad goes back to its own colour
//! cycling by itself: there is no message to hand it back, and none is needed after
//! a crash either. The switch goes out at a start (so also after a sleep or a
//! replug) and again once more than [`GAP`] passed between two frames
//! (section 7; how long the keypad really waits isn't known, question 1).
//!
//! # Nothing else
//!
//! [`wire::allowed`] is asked right before the only write and knows these three
//! messages. The macros and profiles (feature report 11, section 11) can't be sent.
//! The hub the keypad shows when it is docked to a KB7 (`10f5:503e`), the KB5 and
//! the KB7 are never opened, also through a device rule.
//!
//! # Windows
//!
//! An interface's collections are devices of their own there, and which of them
//! carries the two reports isn't known (question 2): the one that declares output
//! report EF takes the colours, the one that declares feature report 0E the switch.

mod wire;

#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::device_nodes;
use crate::hid_lamparray::descriptor::{Field, Kind};
use crate::hid_util::{self, HidIo, classify};
use candela_core::sleep::NOTE_FALLS_BACK;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend, Rgb,
    SleepLighting, ZoneInfo, ZoneLayout,
};
use hidapi::HidApi;
use std::time::{Duration, Instant};
use wire::{Out, SLOTS};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "turtle_beach_kp7";

const VID: u16 = 0x10F5;
const PID: u16 = 0x503A;
const INTERFACE: i32 = 4;

/// The keypad itself, never the hub in it (section 2).
pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: "Turtle Beach",
    name: "Command Series KP7",
    vid: VID,
    pid: Some(PID),
    interface: Some(INTERFACE),
    usage_page: None,
    usage: None,
    collection: None,
    experimental: true,
}];

/// A frame has to follow the last one within this (section 8).
const KEEPALIVE: Duration = Duration::from_millis(50);
/// Section 8: "start with 20 to 30".
const MAX_FPS: f32 = 30.0;
/// After a longer pause between two frames the switch goes out again first.
const GAP: Duration = Duration::from_millis(100);

const NOTE: &str = "Untested. Nothing is saved on the keypad: soon after Candela stops, its own \
    lighting is back. Close Turtle Beach Swarm II first.";

/// Section 9's grid.
const GRID: (u16, u16) = (5, 7);
/// A key's name, its cell (row, column) and its slot.
const KEYS: [(&str, u16, u16, u8); 28] = [
    ("F13", 0, 0, 21),
    ("F14", 0, 1, 0),
    ("F15", 0, 2, 7),
    ("Profile", 0, 3, 14),
    ("NumLock", 1, 0, 8),
    ("Num /", 1, 1, 22),
    ("Num *", 1, 2, 15),
    ("Num -", 1, 3, 1),
    ("Mode 1", 1, 4, 11),
    ("Num 7", 2, 0, 23),
    ("Num 8", 2, 1, 2),
    ("Num 9", 2, 2, 9),
    ("Num + (upper)", 2, 3, 4),
    ("Mode 2", 2, 4, 18),
    ("Num 4", 3, 0, 10),
    ("Num 5", 3, 1, 24),
    ("Num 6", 3, 2, 16),
    ("Num + (lower)", 3, 3, 25),
    ("Mode 3", 3, 4, 5),
    ("Num 1", 4, 0, 17),
    ("Num 2", 4, 1, 3),
    ("Num 3", 4, 2, 13),
    ("Num Enter (upper)", 4, 3, 12),
    ("Mode 4", 4, 4, 19),
    // Two columns wide.
    ("Num 0", 5, 0, 27),
    ("Num .", 5, 2, 6),
    ("Num Enter (lower)", 5, 3, 20),
    ("Space", 6, 3, 26),
];
/// Above the keys.
const TOP: [(&str, u8); 3] = [
    ("NumLock light", 28),
    ("Shift mode light", 29),
    ("Shift mode key", 30),
];
/// Which of the two is on the left isn't known (question 3).
const WRIST_REST: [(&str, u8); 2] = [("Wrist rest 1", 31), ("Wrist rest 2", 32)];

fn zones() -> Vec<ZoneInfo> {
    let (width, height) = GRID;
    let mut map = vec![None; usize::from(width * height)];
    for (i, &(_, row, col, _)) in KEYS.iter().enumerate() {
        map[usize::from(row * width + col)] = Some(i as u16);
    }
    let mut keys = ZoneInfo::new(
        "Keys",
        KEYS.len(),
        ZoneLayout::Matrix { width, height, map },
    );
    keys.led_names = KEYS.iter().map(|k| k.0.to_string()).collect();
    let row = |name: &str, lights: &[(&str, u8)]| {
        let mut zone = ZoneInfo::new(name, lights.len(), ZoneLayout::Linear);
        zone.led_names = lights.iter().map(|l| l.0.to_string()).collect();
        zone
    };
    vec![
        keys,
        row("Status lights", &TOP),
        row("Wrist rest", &WRIST_REST),
    ]
}

/// The slot of every LED, in the zones' order.
fn slots() -> impl Iterator<Item = u8> {
    KEYS.iter()
        .map(|k| k.3)
        .chain(TOP.iter().chain(&WRIST_REST).map(|l| l.1))
}

/// The keypad's collections, behind the allow-list.
struct Port<I> {
    colours: I,
    /// The switch's own collection, where it has one.
    switch: Option<I>,
}

impl<I: HidIo> Port<I> {
    /// The only write.
    fn send(&mut self, out: Out<'_>) -> DeviceResult<()> {
        wire::allowed(out).map_err(DeviceError::Protocol)?;
        match out {
            Out::Feature(r) => self
                .switch
                .as_mut()
                .unwrap_or(&mut self.colours)
                .send_feature_report(r),
            Out::Output(r) => self.colours.write(r).map(drop),
        }
        .map_err(classify)
    }
}

struct Kp7<I> {
    port: Port<I>,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// The last frame, sent again while nothing changes.
    frame: Option<[Rgb; SLOTS]>,
    /// When the switch or a frame last went out; `None`: the switch goes first.
    sent: Option<Instant>,
    /// Why a write failed.
    lost: Option<String>,
}

impl<I: HidIo> Kp7<I> {
    fn new(port: Port<I>, info: DeviceInfo) -> Self {
        Self {
            port,
            info,
            zones: zones(),
            frame: None,
            sent: None,
            lost: None,
        }
    }

    /// Sends the frame, and the switch before it when the keypad may have gone
    /// back to its own lighting.
    fn show(&mut self) -> DeviceResult<()> {
        let Some(frame) = self.frame else {
            return Ok(());
        };
        if self.sent.is_none_or(|t| t.elapsed() > GAP) {
            self.guarded(Out::Feature(&wire::SWITCH))?;
        }
        for page in wire::pages(&frame) {
            self.guarded(Out::Output(&page))?;
        }
        Ok(())
    }

    /// A failed write means: close the keypad and look for it again (section 5).
    fn guarded(&mut self, out: Out<'_>) -> DeviceResult<()> {
        match self.port.send(out) {
            Ok(()) => {
                self.sent = Some(Instant::now());
                Ok(())
            }
            Err(e) => {
                self.sent = None;
                Err(match e {
                    DeviceError::Io(_) | DeviceError::Timeout => {
                        self.lost = Some(format!("it didn't take a message ({e})"));
                        DeviceError::Disconnected
                    }
                    e => e,
                })
            }
        }
    }
}

impl<I: HidIo> Device for Kp7<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::live(MAX_FPS)
            .with_keepalive(KEEPALIVE)
            .with_note(NOTE)
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.frame = None;
        self.lost = None;
        self.guarded(Out::Feature(&wire::SWITCH))
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != SLOTS {
            return Err(DeviceError::Protocol(format!(
                "expected {SLOTS} colours, got {}",
                colors.len()
            )));
        }
        let mut frame = [Rgb::BLACK; SLOTS];
        for (slot, &c) in slots().zip(colors) {
            frame[usize::from(slot)] = c;
        }
        self.frame = Some(frame);
        self.show()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.show()
    }

    /// The keepalive sends a still picture again.
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn lost_because(&self) -> Option<String> {
        self.lost.clone()
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none(NOTE_FALLS_BACK)
    }

    /// Silence is the hand-back (section 7).
    fn stop(&mut self) -> DeviceResult<()> {
        self.frame = None;
        self.sent = None;
        Ok(())
    }
}

/// Which of the two reports a collection declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Takes {
    colours: bool,
    switch: bool,
}

fn takes(fields: &[Field]) -> Takes {
    let len = |kind, id| device_nodes::report_len(fields, kind, id);
    Takes {
        colours: len(Kind::Output, wire::COLOUR_ID) == Some(wire::PAGE_LEN - 1),
        switch: len(Kind::Feature, wire::SWITCH_ID).is_some(),
    }
}

/// Opens the keypad: of interface 4's collections the ones that declare the two
/// reports. Nothing is sent yet.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    // By the real ids, also when a device rule matched another device.
    let (vid, pid) = (info.vendor_id(), info.product_id());
    if (vid, pid, info.interface_number()) != (VID, PID, INTERFACE) {
        let why = format!("{vid:04x}:{pid:04x}: this driver opens the KP7 keypad (10f5:503a) only");
        return (Err(why), Vec::new());
    }
    let (mut colours, mut switch) = (None, None);
    for node in device_nodes::nodes(api, info, Some(INTERFACE)) {
        let t = takes(&node.fields);
        if t.colours && colours.is_none() {
            colours = Some((node.io, t.switch));
        } else if t.switch && switch.is_none() {
            switch = Some(node.io);
        }
    }
    let port = match (colours, switch) {
        (Some((colours, true)), _) => Port {
            colours,
            switch: None,
        },
        (Some((colours, false)), Some(switch)) => Port {
            colours,
            switch: Some(switch),
        },
        _ => {
            let why = "no collection of it takes the KP7's two lighting reports (or it may not be \
                opened); nothing was sent";
            return (Err(format!("{}: {why}", entry.name)), Vec::new());
        }
    };
    let device_info = DeviceInfo {
        id: hid_util::device_id(DRIVER, info),
        name: SUPPORTED[0].name.to_string(),
        vendor: SUPPORTED[0].vendor.to_string(),
        kind: DeviceKind::Keyboard,
        driver: DRIVER.to_string(),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        firmware: None,
        product: None,
    };
    (Ok(Box::new(Kp7::new(port, device_info))), Vec::new())
}
