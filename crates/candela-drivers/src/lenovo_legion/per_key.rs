//! The per-key keyboards of 2020 and 2021 (Legion 7 and 7S).

use super::keys::{self, Keys};
use super::messages::{self, Gate, KEYS_MAX, Speaks};
use super::{Port, frame_of};
use crate::hid_util::HidIo;
use candela_core::{
    Capabilities, Device, DeviceInfo, DeviceOption, DeviceResult, Resend, Rgb, ZoneInfo, ZoneLayout,
};
use std::time::Duration;

/// A whole frame of the 2021 Legion 7 is eleven reports; no limit is known.
const MAX_FPS: f32 = 15.0;

const NOTE: &str = "Candela saves nothing on the keyboard: its own effect comes back when \
    Candela stops. Corsair iCUE also drives this keyboard on Windows and must not run at the \
    same time.";

/// The zone number of the keyboard's reports.
const KEYBOARD: u8 = 1;

/// The lights beside the keys: the part's name, the zone number they are set in,
/// and their LEDs' numbers, first to last. Which way the 2021 vents and light bar
/// run isn't known (section 14, question 20).
type Extra = (&'static str, u8, u8, u8);
const EXTRAS_2020: &[Extra] = &[
    ("Logo", KEYBOARD, 0xAA, 0xAA),
    ("Vents", KEYBOARD, 0xAD, 0xAD),
    ("Light bar", KEYBOARD, 0xAC, 0xAC),
];
const EXTRAS_2021: &[Extra] = &[
    ("Logo", 2, 0x01, 0x0D),
    ("Left vent", 3, 0x01, 0x1B),
    ("Right vent", 3, 0x1C, 0x36),
    ("Back right vent", 3, 0x37, 0x50),
    ("Back left vent", 3, 0x51, 0x6A),
    ("Light bar", 4, 0x01, 0x63),
];

fn extras(pid: u16) -> &'static [Extra] {
    match pid {
        0xC956 => EXTRAS_2020,
        0xC968 => EXTRAS_2021,
        _ => &[],
    }
}

/// The information read that tells the key layout, and what its answer says.
fn asks(pid: u16) -> (u8, fn(u8) -> Keys) {
    fn legion_7(b: u8) -> Keys {
        match b {
            0x29 => Keys::Jis,
            0x10..=0x28 => Keys::Iso,
            _ => Keys::Ansi,
        }
    }
    match pid {
        0xC956 => (0x04, legion_7),
        0xC968 => (0x07, legion_7),
        0xC957 => (0x01, |b| match b {
            0x97 => Keys::Jis,
            0x91 => Keys::Iso,
            _ => Keys::Ansi,
        }),
        _ => (0x01, |b| match b {
            0x97 => Keys::Jis,
            0x8F => Keys::Iso,
            _ => Keys::Ansi,
        }),
    }
}

pub(super) struct PerKeyKeyboard<I> {
    port: Port<I>,
    info: DeviceInfo,
    pid: u16,
    detected: Keys,
    picked: Option<Keys>,
    zones: Vec<ZoneInfo>,
    /// Each LED's zone number and number in it.
    leds: Vec<(u8, u8)>,
    /// The colours last sent; `None`: unknown, so the next frame sends them all.
    shown: Option<Vec<Rgb>>,
}

impl<I: HidIo> PerKeyKeyboard<I> {
    pub(super) fn connect(
        io: I,
        pid: u16,
        info: DeviceInfo,
        retry: Duration,
    ) -> Result<Self, String> {
        let mut port = Port {
            io,
            gate: Gate::new(Speaks::Keys(Vec::new())),
            retry,
        };
        let (what, says) = asks(pid);
        // Its other bytes aren't described, so there is nothing to check it by.
        let reply = port
            .ask(&messages::keys(&[what]), |_| true)
            .map_err(|e| format!("the keyboard doesn't tell its layout: {e}"))?;
        let mut keyboard = Self {
            port,
            info,
            pid,
            detected: says(reply[4]),
            picked: None,
            zones: Vec::new(),
            leds: Vec::new(),
            shown: None,
        };
        keyboard.lay_out();
        Ok(keyboard)
    }

    fn lay_out(&mut self) {
        let board = keys::board(self.picked.unwrap_or(self.detected));
        self.zones = vec![keys::zone(&board)];
        self.leds = board.iter().map(|l| (KEYBOARD, l.number)).collect();
        for &(name, zone, first, last) in extras(self.pid) {
            let layout = if first == last {
                ZoneLayout::Single
            } else {
                ZoneLayout::Linear
            };
            let count = usize::from(last - first) + 1;
            self.zones.push(ZoneInfo::new(name, count, layout));
            self.leds.extend((first..=last).map(|l| (zone, l)));
        }
        self.port.gate.set(Speaks::Keys(self.leds.clone()));
        self.shown = None;
    }

    /// Sends the LEDs whose colour changed.
    fn send_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        for zone in KEYBOARD..=4 {
            let changed: Vec<(u8, Rgb)> = (0..colors.len())
                .filter(|&i| self.leds[i].0 == zone)
                .filter(|&i| self.shown.as_ref().is_none_or(|s| s[i] != colors[i]))
                .map(|i| (self.leds[i].1, colors[i]))
                .collect();
            for part in changed.chunks(KEYS_MAX) {
                self.port.send(&messages::set(zone, part))?;
            }
        }
        Ok(())
    }
}

impl<I: HidIo> Device for PerKeyKeyboard<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::live(MAX_FPS).with_note(NOTE)
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.shown = None;
        self.port.gate.open();
        self.port.send(&messages::take())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        frame_of(colors.len(), self.leds.len())?;
        let sent = self.send_frame(colors);
        // After an error part of the frame may show: send all of the next one.
        self.shown = sent.is_ok().then(|| colors.to_vec());
        sent
    }

    /// Once after the lighting stops changing; the keyboard keeps its colours.
    fn resend(&self) -> Resend {
        Resend {
            every: None,
            ..Resend::DEFAULT
        }
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    fn options(&self) -> Vec<DeviceOption> {
        vec![keys::option(self.picked)]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let picked = keys::picked(key, value)?;
        if picked != self.picked {
            self.picked = picked;
            self.lay_out();
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.shown = None;
        if !self.port.gate.is_open() {
            return Ok(());
        }
        let given_back = self.port.send(&messages::give_back());
        self.port.gate.close();
        given_back
    }
}
