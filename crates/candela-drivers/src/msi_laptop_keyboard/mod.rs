//! MSI laptops' per-key keyboards: the SteelSeries lighting controller
//! (`1038:1122`) in MSI's GE, GS, GT, GL and GX laptops with per-key RGB.
//!
//! **Experimental**, untested on real hardware. Ported from msi-perkeyrgb
//! (<https://github.com/Askannz/msi-perkeyrgb>, commit e185a29e86, whose README
//! marks the GE63, GE73, GE75, GL63, GS63, GS65, GS75, GT63 and GT75 as tested):
//! the reports from `msi_perkeyrgb/msiprotocol.py`, the key regions from
//! `protocol_data/keycodes.py` and the order keys go out in from `msi_keyboard.py`
//! (`messages.rs`), the models' keys from `protocol_data/msi_keymaps.py` and the
//! default model from `main.py` (`keymaps.rs`), and the pause between reports from
//! `hidapi_wrapping.py`. msi-perkeyrgb's licence:
//!
//! ```text
//! MIT License
//!
//! Copyright (c) 2018 Askannz
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE.
//! ```
//!
//! The allow-list (`gate.rs`) and the key positions (`layout.rs`) are Candela's
//! own. Candela's own SteelSeries driver ([`crate::steelseries`]) never opens this
//! controller: it speaks another protocol than SteelSeries' peripherals.
//!
//! # The keyboard
//!
//! The keys reach the laptop over PS/2; their lighting is a USB HID device of its
//! own. Every key has a code (its Keyboard-page usage, 0xF0 for Fn) and belongs to
//! one of four regions; one feature report (0x0E, 524 bytes) carries the colours
//! of up to 42 keys of one region, and an output report (0x09, 64 bytes) makes the
//! keyboard show what was sent. The USB ids don't tell the laptop model, so the
//! keys come from the model the user picks (the option "Laptop model"; GE63, as in
//! msi-perkeyrgb, until then). msi-perkeyrgb has two key tables: the GS65's (with
//! Home and End) and the other models'.
//!
//! # What Candela sends
//!
//! Through one allow-list (`gate.rs`) right before the only write
//! ([`Port::send`]), and only between `start` and `stop`:
//!
//! - each frame: for every region with a key whose colour changed, its colours
//!   report (with every key of the region on this model, as msi-perkeyrgb sends a
//!   steady colour), in msi-perkeyrgb's order, then one refresh;
//! - at least 10 ms between any two reports (msi-perkeyrgb: "The RGB controller
//!   derps if commands are sent too fast");
//! - nothing at `start` or `stop`. msi-perkeyrgb has no start sequence and nothing
//!   that hands the keyboard back, so the keys keep the last colours when Candela
//!   stops, as after msi-perkeyrgb.
//!
//! The source has no brightness command: Candela's brightness scales the colours,
//! as for every device without one.
//!
//! # Left out
//!
//! - msi-perkeyrgb's presets: SteelSeries Engine traffic it replays, with effect
//!   definitions (0x0B), a report 0x0D that its effects write-up suspects is a save,
//!   and a report 0x1C that nobody describes. Nothing is ever saved on the
//!   keyboard.
//! - The effects protocol, which msi-perkeyrgb took out again because it locked
//!   controllers, even across reboots (its issue 24), and its `--disable`, which
//!   sends an entry with key code 0: black keys are a frame like any other.
//! - Device rules: the controller is opened by its own ids only, never as another
//!   device's, so a wrong guess can't lock it.
//! - Its HID wrapper (`hidapi_wrapping.py`, `hidapi_types.py`): Candela's own HID
//!   layer ([`crate::hid_util`]) takes its place. (msi-perkeyrgb's README says its
//!   HID code was inspired by MSIKLM, a GPL tool for the older region keyboards.)

mod gate;
mod keymaps;
mod layout;
mod messages;
#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::hid_lamparray::descriptor::{self, Kind};
use crate::hid_util::{self, HidIo, classify};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_LAYOUT, Resend, Rgb, ZoneInfo,
};
use gate::{Gate, Out};
use hidapi::HidApi;
use layout::Layout;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "msi_laptop_keyboard";

/// The controller's USB ids (msi-perkeyrgb's `DEFAULT_ID` and udev rule).
const VID: u16 = 0x1038;
const PID: u16 = 0x1122;

/// The one controller msi-perkeyrgb knows. It names no interface or usage: it
/// opens the first HID interface with these ids; Candela opens the one that takes
/// the colours report ([`check_reports`]).
pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: "MSI",
    name: "Laptop keyboard (SteelSeries per-key RGB)",
    vid: VID,
    pid: Some(PID),
    interface: None,
    usage_page: None,
    usage: None,
    collection: None,
    experimental: true,
}];

/// The longest report descriptor read (HID's limit).
const DESCRIPTOR_MAX: usize = 4096;

const OPTION_MODEL: &str = "laptop_model";

/// The shortest time between two reports (msi-perkeyrgb's `DELAY`, after every
/// report).
const GAP: Duration = Duration::from_millis(10);
/// A whole frame is up to five reports, so 50 ms with the gaps: Candela asks for
/// fewer frames than that allows.
const MAX_FPS: f32 = 15.0;

const NOTE: &str = "Candela saves nothing on the keyboard. When Candela stops, the keys keep \
    their last colours, as after msi-perkeyrgb, until something else sets them. SteelSeries \
    Engine must not run at the same time.";

fn pause(d: Duration) {
    if !d.is_zero() {
        std::thread::sleep(d);
    }
}

/// The keyboard behind its allow-list. [`Port::send`] is the only place in this
/// driver that writes to it, and the gate checks every report right before it
/// goes out.
struct Port<I> {
    io: I,
    gate: Gate,
    gap: Duration,
    last: Option<Instant>,
}

impl<I: HidIo> Port<I> {
    fn new(io: I, gate: Gate, gap: Duration) -> Self {
        Self {
            io,
            gate,
            gap,
            last: None,
        }
    }

    /// Waits until the last report went out at least the gap ago.
    fn pace(&self) {
        if let Some(last) = self.last {
            let since = last.elapsed();
            if since < self.gap {
                pause(self.gap - since);
            }
        }
    }

    /// Sends `out` if the allow-list lets it out.
    fn send(&mut self, out: Out<'_>) -> DeviceResult<()> {
        self.pace();
        self.gate.check(&out).map_err(DeviceError::Protocol)?;
        let sent = match out {
            Out::Feature(report) => self.io.send_feature_report(report),
            Out::Output(report) => self.io.write(report).map(drop),
        };
        self.last = Some(Instant::now());
        sent.map_err(classify)
    }
}

/// Where the keyboard was found.
struct Meta {
    id: String,
    location: String,
    serial: Option<String>,
}

/// One keyboard, set to one laptop model.
struct Keyboard<I: HidIo> {
    port: Port<I>,
    info: DeviceInfo,
    /// The laptop model whose keys it has (a name from `keymaps.rs`).
    model: &'static str,
    layout: Layout,
    zones: Vec<ZoneInfo>,
    /// The colours the keyboard was last sent, by LED; `None`: unknown, so the
    /// next frame sends every region.
    shown: Option<Vec<Rgb>>,
}

impl<I: HidIo> Keyboard<I> {
    fn new(io: I, meta: Meta, gap: Duration) -> Self {
        let model = keymaps::DEFAULT_MODEL;
        let layout = Layout::of(keymaps::find(model).unwrap_or(&keymaps::KEYMAPS[0]));
        let gate = Gate::new(layout.shapes());
        Self {
            port: Port::new(io, gate, gap),
            info: DeviceInfo {
                id: meta.id,
                name: SUPPORTED[0].name.to_string(),
                vendor: SUPPORTED[0].vendor.to_string(),
                kind: DeviceKind::Keyboard,
                driver: DRIVER.to_string(),
                location: meta.location,
                serial: meta.serial,
                firmware: None,
                product: None,
            },
            model,
            zones: vec![layout.zone.clone()],
            layout,
            shown: None,
        }
    }

    /// Sets the keyboard to `model`'s keys: its zone, its reports and what the
    /// allow-list lets out.
    fn choose(&mut self, model: &'static str) {
        let Some(keymap) = keymaps::find(model) else {
            return;
        };
        self.model = model;
        self.layout = Layout::of(keymap);
        self.zones = vec![self.layout.zone.clone()];
        self.port.gate.set_shapes(self.layout.shapes());
        self.shown = None;
    }

    fn model_option(&self) -> DeviceOption {
        let mut models: Vec<&str> = keymaps::models().collect();
        models.sort_unstable();
        DeviceOption::choice(
            OPTION_MODEL,
            "Laptop model",
            "Which keys the keyboard has: the USB ids don't tell. msi-perkeyrgb knows the \
             GS65's keys (with Home and End) and those of its other models. For a model that \
             isn't listed, pick the one whose keyboard is most like yours.",
            &models,
            self.model,
            keymaps::DEFAULT_MODEL,
        )
        .in_group(OPTION_GROUP_LAYOUT)
    }

    /// Sends the regions whose colours changed since the last frame, then the
    /// refresh if anything went out.
    fn send_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let mut sent = false;
        for report in &self.layout.reports {
            let changed = self
                .shown
                .as_ref()
                .is_none_or(|shown| report.leds.iter().any(|&i| shown[i] != colors[i]));
            if !changed {
                continue;
            }
            let keys: Vec<(u8, Rgb)> = report
                .leds
                .iter()
                .map(|&i| (self.layout.codes[i], colors[i]))
                .collect();
            self.port
                .send(Out::Feature(&messages::colours(report.region, &keys)))?;
            sent = true;
        }
        if sent {
            self.port.send(Out::Output(&messages::refresh()))?;
        }
        Ok(())
    }
}

impl<I: HidIo> Device for Keyboard<I> {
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
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.layout.codes.len() {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {}",
                colors.len(),
                self.layout.codes.len()
            )));
        }
        match self.send_frame(colors) {
            Ok(()) => {
                self.shown = Some(colors.to_vec());
                Ok(())
            }
            Err(e) => {
                // Part of the frame may have gone out: send all of the next one.
                self.shown = None;
                Err(e)
            }
        }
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
        vec![self.model_option()]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        if key != OPTION_MODEL {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        }
        let value = self.model_option().check(value)?;
        let model = keymaps::models()
            .find(|m| Some(*m) == value.as_str())
            .ok_or_else(|| DeviceError::Unsupported(format!("no laptop model {value}")))?;
        if model != self.model {
            self.choose(model);
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.port.gate.close();
        self.shown = None;
        Ok(())
    }
}

/// Why a device with these USB ids isn't opened, if it isn't the controller: a
/// device rule can't hand this driver another device.
fn not_the_controller(vid: u16, pid: u16) -> Option<String> {
    ((vid, pid) != (VID, PID)).then(|| {
        format!(
            "{vid:04x}:{pid:04x}: this driver opens MSI's keyboard controller 1038:1122 only, \
             not a device a rule names (wrong messages have locked these controllers)"
        )
    })
}

/// Checks that an interface takes the colours report, before anything is sent to
/// it: Windows lists every collection of the device on its own, and only one is the
/// lighting. Whether the controller numbers its reports isn't known, so the length
/// may count the report id or not.
fn check_reports(desc: &[u8]) -> Result<(), String> {
    let fields = descriptor::parse(desc).map_err(|e| format!("its report descriptor: {e}"))?;
    let len = messages::COLOURS_LEN as u32 * 8;
    let fits = |id: u8| {
        let bits = fields
            .iter()
            .filter(|f| f.kind == Kind::Feature && f.report == id)
            .map(|f| f.end())
            .max();
        bits.is_some_and(|b| b == len || b == len - 8)
    };
    if fits(0) || fits(messages::COLOURS) {
        Ok(())
    } else {
        Err(format!(
            "it has no feature report of {} bytes, so it isn't the keyboard's lighting",
            messages::COLOURS_LEN
        ))
    }
}

/// Opens one matched HID interface.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, _entry: &'static SupportedDevice) -> Opened {
    // By the real USB ids, also when a device rule matched them.
    if let Some(why) = not_the_controller(info.vendor_id(), info.product_id()) {
        return (Err(why), Vec::new());
    }
    let io = match hid_util::open_device(api, info) {
        Ok(io) => io,
        Err(e) => return (Err(e), Vec::new()),
    };
    let mut desc = vec![0u8; DESCRIPTOR_MAX];
    let checked = match io.get_report_descriptor(&mut desc) {
        Ok(n) => check_reports(&desc[..n]),
        Err(e) => Err(format!("reading its report descriptor failed: {e}")),
    };
    if let Err(e) = checked {
        return (Err(format!("{e}; Candela sends nothing to it")), Vec::new());
    }
    let meta = Meta {
        id: hid_util::device_id(DRIVER, info),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
    };
    (Ok(Box::new(Keyboard::new(io, meta, GAP))), Vec::new())
}
