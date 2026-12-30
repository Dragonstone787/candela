//! Ducky's One 2 RGB and Shine 7, One 2 RGB TKL and One Series RGB keyboards, over
//! HID: each key's colour, live on the One Series, still colours only on the others.
//!
//! **Experimental**, untested on real hardware. Built from the clean-room
//! description [`docs/protocols/ducky.md`](../../../../docs/protocols/ducky.md)
//! alone (the section numbers below are that file's) and Candela's own code.
//!
//! # Protocol
//!
//! 64-byte output reports without a report id on interface 1 ([`wire`]), in two
//! variants:
//!
//! - **The One 2 family** (`0348`, `0356`): `41 01` switches it to direct mode, then
//!   every frame is ten messages (a header, eight packets with the colours of LED
//!   numbers 0 to 131, an end), 2 ms after each. Nothing is answered. Whether it
//!   keeps either of them isn't known (section 6, question 1), and each frame ends
//!   with a message of the family that on the One Series is the save path's last
//!   step: so it only gets lighting that stands still
//!   ([`candela_core::OutputMode::Still`]), the pace of devices that may store,
//!   never a frame it shows already, and `41 01` once before the first frame after
//!   a start or [`Device::forget_shown`] (after a wake or a reconnect it may have
//!   left direct mode), not at the start. No message is known that gives the
//!   keyboard its own lighting back (question 2): at a stop nothing goes out, and
//!   the last frame stays.
//! - **The One Series** (`0245`): every message is answered by an input report, one
//!   that starts `FF AA` refused it; a missing or refused answer is asked once more,
//!   then the keyboard is reopened. At opening it gets the open sequence, then the
//!   version question (section 7, steps 1 and 2); one that gives no version then
//!   gets `41 00`, as at a stop, and isn't opened (question 6). A start stops the
//!   running effect and turns paint mode on, after the open sequence again but at
//!   the first start after opening; a change paints one colour for the whole board,
//!   or the LEDs that changed, up to 15 a message; a stop leaves paint mode, which
//!   should bring the profile's own effect back (question 9).
//!
//! # Nothing else
//!
//! [`wire::allowed`] is asked right before the only write and knows each variant's
//! messages: no save, no stored colours, no effect, no profile (section 11). The
//! firmware-update ids (`1348`, `1356`, `1245`) are never opened ([`NEVER_OPEN`]),
//! also through a device rule.
//!
//! # Identity
//!
//! `04d9` is Holtek's vendor id, used by many makers: only the exact product ids on
//! interface 1 are opened (the One Series on usage page FF00 too), and only a
//! collection whose report descriptor has 64-byte output reports without a report id
//! (the One Series' input reports too). Nothing is sent before.
//!
//! The One Series' layout is a setting (US or European board): until it is chosen,
//! no single-LED message goes to the three keys that only one of them has (O skips
//! the numbers a layout hasn't; question 8). A fill still colours the whole board.

mod keys;
#[cfg(test)]
mod tests;
mod wire;

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::device_nodes;
use crate::hid_lamparray::descriptor::{Field, Kind};
use crate::hid_util::{self, HidIo, classify};
use crate::laptop_usb::refused;
use crate::read_only::{answer, describe, drain};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_LAYOUT, Rgb, ZoneInfo,
};
use hidapi::HidApi;
use std::time::Duration;
use wire::{Message, Variant, message};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "ducky";
const VENDOR: &str = "Ducky";
/// Holtek's vendor id.
const VID: u16 = 0x04D9;
const INTERFACE: i32 = 1;
const ONE2: u16 = 0x0348;
const ONE2_TKL: u16 = 0x0356;
const SERIES: u16 = 0x0245;
const SERIES_PAGE: u16 = 0xFF00;

const fn entry(pid: u16, name: &'static str, usage_page: Option<u16>) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        interface: Some(INTERFACE),
        usage_page,
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// Section 2's keyboards.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(ONE2, "One 2 RGB / Shine 7", None),
    entry(ONE2_TKL, "One 2 RGB TKL", None),
    entry(SERIES, "One Series RGB", Some(SERIES_PAGE)),
];

/// Ids Candela never opens, and why: the keyboards' own ids plus 0x1000, which
/// they have while their firmware is written (section 1).
pub(crate) const NEVER_OPEN: &[(u16, u16, &str)] = &[
    (VID, 0x1348, "the One 2 RGB or Shine 7 updating its firmware"),
    (VID, 0x1356, "the One 2 RGB TKL updating its firmware"),
    (VID, 0x1245, "the One Series RGB updating its firmware"),
];

/// The One Series: section 8's careful start.
const MAX_FPS: f32 = 20.0;
/// The One 2 family: at most one frame a second, and only one that stands still,
/// as nobody has shown that it keeps none of them (question 1): the pace of devices
/// that may store.
const ONE2_STILL: Duration = Duration::from_secs(1);
/// After each message of the One 2 family (section 7).
const ONE2_GAP: Duration = Duration::from_millis(2);
/// The One Series: the longest wait for an answer (section 3), the pause between
/// the steps of a sequence, around the paint-mode switch, and between paint
/// messages (sections 7 and 8).
const SERIES_WAIT: Duration = Duration::from_millis(100);
const SERIES_STEP: Duration = Duration::from_millis(10);
const SERIES_SWITCH: Duration = Duration::from_millis(20);
const SERIES_PAINT_GAP: Duration = Duration::from_millis(5);

const NOTE_ONE2: &str = "Untested. Still colours only: it isn't known whether the keyboard keeps \
    each change. It keeps the last colours when Candela stops. Its Fn layer and macros may stop \
    working until it is plugged in again.";
const NOTE_SERIES: &str = "Untested. Nothing is saved on the keyboard: when Candela stops, the \
    lighting of its profile should come back.";

/// The One Series' "Key layout" option.
const OPT_LAYOUT: &str = "key_layout";
const LAYOUT_UNSET: &str = "Not set";
const LAYOUT_ANSI: &str = "ANSI";
const LAYOUT_ISO: &str = "ISO";
const LAYOUTS: &[&str] = &[LAYOUT_UNSET, LAYOUT_ANSI, LAYOUT_ISO];
const LAYOUT_HELP: &str = "ANSI for the US board, ISO for the European one. Until it is set, \
    the three keys only one of them has may stay dark.";

/// A keyboard of section 2 by its product id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Model {
    One2,
    One2Tkl,
    Series,
}

impl Model {
    fn variant(self) -> Variant {
        match self {
            Model::One2 | Model::One2Tkl => Variant::One2,
            Model::Series => Variant::OneSeries,
        }
    }
}

/// Whether Candela opens a HID interface with these ids, and as which keyboard: by
/// the real ids, also when a device rule matched another device.
fn admit(vid: u16, pid: u16, interface: i32) -> Result<Model, String> {
    if let Some(&(v, p, what)) = NEVER_OPEN.iter().find(|&&(v, p, _)| (v, p) == (vid, pid)) {
        return Err(format!("{v:04x}:{p:04x} is {what}; Candela never opens it"));
    }
    let model = match (vid, pid) {
        (VID, ONE2) => Model::One2,
        (VID, ONE2_TKL) => Model::One2Tkl,
        (VID, SERIES) => Model::Series,
        _ => {
            return Err(format!(
                "{vid:04x}:{pid:04x}: this driver opens Ducky's 04d9:0348, 0356 and 0245 only"
            ));
        }
    };
    if interface != INTERFACE {
        return Err(format!("{vid:04x}:{pid:04x}: only interface 1 takes the colours"));
    }
    Ok(model)
}

/// Whether a collection's report descriptor has the reports of section 3: 64-byte
/// output reports without a report id, and on the One Series 64-byte input reports
/// too, on usage page FF00.
fn fits(variant: Variant, fields: &[Field]) -> bool {
    let len = |kind| device_nodes::report_len(fields, kind, 0);
    let page = fields
        .iter()
        .filter(|f| f.kind == Kind::Output && f.report == 0)
        .filter_map(|f| f.collections.first())
        .all(|c| c.usage >> 16 == u32::from(SERIES_PAGE));
    len(Kind::Output) == Some(64)
        && match variant {
            Variant::One2 => true,
            Variant::OneSeries => len(Kind::Input) == Some(64) && page,
        }
}

/// The One Series' board, as the user set it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    Unset,
    Ansi,
    Iso,
}

impl Layout {
    fn label(self) -> &'static str {
        match self {
            Layout::Unset => LAYOUT_UNSET,
            Layout::Ansi => LAYOUT_ANSI,
            Layout::Iso => LAYOUT_ISO,
        }
    }

    /// Whether the board has the key with LED number `led`.
    fn has(self, led: u8) -> bool {
        let ansi = keys::SERIES_ANSI_ONLY.contains(&led);
        let iso = keys::SERIES_ISO_ONLY.contains(&led);
        match self {
            Layout::Unset => !ansi && !iso,
            Layout::Ansi => !iso,
            Layout::Iso => !ansi,
        }
    }
}

/// The keyboard's keys: its zone and the LED number of each of its LEDs.
fn board(model: Model, layout: Layout) -> (ZoneInfo, Vec<u8>) {
    match model {
        Model::One2 => keys::zone(keys::ONE2.iter(), None),
        Model::One2Tkl => keys::zone(
            keys::ONE2.iter().filter(|k| k.0 < keys::ONE2_TKL_END),
            None,
        ),
        Model::Series => keys::zone(
            keys::SERIES.iter().filter(|k| layout.has(k.0)),
            Some(keys::SERIES_RIGHT_WIN),
        ),
    }
}

struct Ducky<I> {
    io: I,
    model: Model,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// The LED number of each LED, in the zones' order.
    leds: Vec<u8>,
    layout: Layout,
    /// The One Series: what each LED number shows from Candela, while painting.
    shown: Vec<Option<Rgb>>,
    /// The One 2 family: the last frame it was sent whole, until it is forgotten.
    framed: Option<Vec<Rgb>>,
    /// The One 2 family: `41 01` went out since the start or the last
    /// [`Device::forget_shown`].
    direct: bool,
    /// The One Series: the open sequence went out at opening, and no start since.
    sequenced: bool,
    /// Why the keyboard was given up.
    lost: Option<String>,
}

impl<I: HidIo> Ducky<I> {
    fn new(io: I, model: Model, info: DeviceInfo) -> Self {
        let layout = Layout::Unset;
        let (zone, leds) = board(model, layout);
        Self {
            io,
            model,
            info,
            zones: vec![zone],
            leds,
            layout,
            shown: vec![None; wire::SERIES_LEDS],
            framed: None,
            direct: false,
            sequenced: false,
            lost: None,
        }
    }

    fn variant(&self) -> Variant {
        self.model.variant()
    }

    /// Sends `m` when the allow-list has it: the only write.
    fn send(&mut self, m: &Message) -> DeviceResult<()> {
        if !wire::allowed(self.variant(), m) {
            let why = refused(m, "not a message this driver sends to this keyboard");
            tracing::error!("{DRIVER}: {why}");
            return Err(DeviceError::Protocol(why));
        }
        let mut report = [0u8; 65];
        report[1..].copy_from_slice(m);
        self.io.write(&report).map(drop).map_err(classify)
    }

    /// The One Series: sends `head` and reads its answer, a second time when none
    /// comes or the keyboard refused it; then the keyboard is given up (section 5).
    fn ask(&mut self, head: &[u8]) -> DeviceResult<Vec<u8>> {
        let m = message(head);
        let mut why = "it didn't answer";
        for _ in 0..2 {
            drain(&mut self.io)?;
            self.send(&m)?;
            match answer(&mut self.io, SERIES_WAIT, |r| {
                (r.len() >= 2).then(|| r.to_vec())
            }) {
                Ok(a) if !wire::refused(&a) => return Ok(a),
                Ok(_) => why = "it refused a message",
                Err(DeviceError::Timeout) => why = "it didn't answer",
                Err(e) => return Err(classify(e)),
            }
        }
        self.lost = Some(format!("{why} ({:02X?})", &head[..head.len().min(5)]));
        Err(DeviceError::Disconnected)
    }

    /// The One Series' open sequence (section 7, step 1).
    fn sequence(&mut self) -> DeviceResult<()> {
        for m in wire::SERIES_OPEN {
            self.ask(m)?;
            std::thread::sleep(SERIES_STEP);
        }
        Ok(())
    }

    /// The One Series at opening (section 7, steps 1 and 2): the open sequence, then
    /// its version. Without a version it gets `41 00`, as at a stop.
    fn open_series(&mut self) -> DeviceResult<String> {
        match self.sequence().and_then(|()| self.firmware()) {
            Ok(version) => {
                self.sequenced = true;
                Ok(version)
            }
            Err(e) => {
                let why = self.lost.take();
                let _ = self.ask(wire::SERIES_GIVE_BACK);
                self.lost = why;
                Err(e)
            }
        }
    }

    /// Asks the One Series for its firmware version, and checks the answer's form.
    fn firmware(&mut self) -> DeviceResult<String> {
        let a = self.ask(wire::SERIES_FIRMWARE)?;
        wire::firmware_text(&a).ok_or_else(|| {
            DeviceError::Protocol(format!(
                "its answer to the version question isn't one ({:02X?})",
                &a[..a.len().min(12)]
            ))
        })
    }

    /// Paints `colors` (one for each LED of the zone): the whole board at once when
    /// they all match, else the LEDs that changed (section 7, step 4).
    fn paint(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let first = colors.first().copied().unwrap_or(Rgb::BLACK);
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
        if colors.iter().all(|&c| c == first) {
            self.shown.fill(None);
            self.ask(&wire::series_fill(first))?;
            self.shown.fill(Some(first));
            return Ok(());
        }
        for part in changed.chunks(wire::SERIES_EACH) {
            for &(n, _) in part {
                self.shown[usize::from(n)] = None;
            }
            self.ask(&wire::series_leds(part))?;
            for &(n, c) in part {
                self.shown[usize::from(n)] = Some(c);
            }
            std::thread::sleep(SERIES_PAINT_GAP);
        }
        Ok(())
    }

    /// One frame of the One 2 family: all ten messages, after `41 01` if it hasn't
    /// gone out since the start or the last [`Device::forget_shown`]; nothing if the
    /// keyboard shows it already.
    fn frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if self.framed.as_deref() == Some(colors) {
            return Ok(());
        }
        // After an error nothing is sure, and the next frame goes out.
        self.framed = None;
        if !self.direct {
            self.send(&message(wire::ONE2_START))?;
            std::thread::sleep(ONE2_GAP);
            self.direct = true;
        }
        let mut leds = [Rgb::BLACK; wire::ONE2_LEDS];
        for (&n, &c) in self.leds.iter().zip(colors) {
            leds[usize::from(n)] = c;
        }
        for m in wire::one2_frame(&leds) {
            self.send(&m)?;
            std::thread::sleep(ONE2_GAP);
        }
        self.framed = Some(colors.to_vec());
        Ok(())
    }

    fn set_layout(&mut self, layout: Layout) {
        self.layout = layout;
        let (zone, leds) = board(self.model, layout);
        self.zones = vec![zone];
        self.leds = leds;
        self.forget_shown();
    }
}

impl<I: HidIo> Device for Ducky<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        match self.variant() {
            Variant::One2 => Capabilities::still(ONE2_STILL).with_note(NOTE_ONE2),
            Variant::OneSeries => Capabilities::live(MAX_FPS).with_note(NOTE_SERIES),
        }
    }

    /// The One 2 family: nothing, as it only gets still colours; `41 01` goes out
    /// with the first frame.
    fn start(&mut self) -> DeviceResult<()> {
        self.forget_shown();
        self.lost = None;
        match self.variant() {
            Variant::One2 => Ok(()),
            Variant::OneSeries => {
                // Sent at opening already for the first start.
                if !std::mem::take(&mut self.sequenced) {
                    self.sequence()?;
                }
                let [stop, effect] = wire::SERIES_STOP_EFFECT;
                self.ask(stop)?;
                std::thread::sleep(SERIES_STEP);
                self.ask(effect)?;
                std::thread::sleep(SERIES_SWITCH);
                self.ask(wire::SERIES_PAINT)?;
                std::thread::sleep(SERIES_SWITCH);
                self.ask(wire::SERIES_AT_ONCE).map(drop)
            }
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
        match self.variant() {
            Variant::One2 => self.frame(colors),
            Variant::OneSeries => self.paint(colors),
        }
    }

    /// The One 2 family also gets `41 01` again before the next frame: after a wake
    /// or a reconnect it may have left direct mode.
    fn forget_shown(&mut self) {
        self.shown.fill(None);
        self.framed = None;
        self.direct = false;
    }

    fn lost_because(&self) -> Option<String> {
        self.lost.clone()
    }

    fn options(&self) -> Vec<DeviceOption> {
        if self.model != Model::Series {
            return Vec::new();
        }
        vec![
            DeviceOption::choice(
                OPT_LAYOUT,
                "Key layout",
                LAYOUT_HELP,
                LAYOUTS,
                self.layout.label(),
                LAYOUT_UNSET,
            )
            .in_group(OPTION_GROUP_LAYOUT),
        ]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let option = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = option.check(value)?;
        let layout = [Layout::Unset, Layout::Ansi, Layout::Iso]
            .into_iter()
            .find(|l| value.as_str() == Some(l.label()))
            .unwrap_or(Layout::Unset);
        if layout != self.layout {
            self.set_layout(layout);
        }
        Ok(())
    }

    /// The One 2 family: nothing is known that gives it back (section 7). The One
    /// Series leaves paint mode.
    fn stop(&mut self) -> DeviceResult<()> {
        self.forget_shown();
        match self.variant() {
            Variant::One2 => Ok(()),
            Variant::OneSeries => self.ask(wire::SERIES_GIVE_BACK).map(drop),
        }
    }
}

/// Opens interface 1's collection with section 3's reports; the One Series answers
/// its open sequence and version question first.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (open_keyboard(api, info, entry), Vec::new())
}

fn open_keyboard(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let model = admit(info.vendor_id(), info.product_id(), info.interface_number())?;
    let node = device_nodes::nodes(api, info, Some(INTERFACE))
        .into_iter()
        .find(|n| fits(model.variant(), &n.fields))
        .ok_or_else(|| {
            format!(
                "{VENDOR} {}: no collection of it has the keyboard's reports (or it may not be \
                 opened); nothing was sent",
                entry.name
            )
        })?;
    let name = SUPPORTED
        .iter()
        .find(|e| e.pid == Some(info.product_id()))
        .map_or(entry.name, |e| e.name);
    let found = describe(
        info,
        hid_util::device_id(DRIVER, info),
        (VENDOR, name),
        DeviceKind::Keyboard,
        DRIVER,
    );
    let mut d = Ducky::new(node.io, model, found);
    if model == Model::Series {
        let firmware = d.open_series().map_err(|e| match e {
            DeviceError::Disconnected => format!(
                "{VENDOR} {name} doesn't answer its opening messages: {}; it was given back",
                d.lost.as_deref().unwrap_or("no answer")
            ),
            e => format!("{VENDOR} {name}: {e}; it was given back, and nothing more is sent to it"),
        })?;
        d.info.firmware = Some(firmware);
    }
    Ok(Box::new(d))
}
