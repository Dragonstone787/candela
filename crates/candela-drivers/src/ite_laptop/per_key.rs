//! The per-key keyboards: the 8291 (a whole frame in six rows) and the 829x (one
//! message per key).

use super::gate::{Gate, Out};
use super::keys::{self, Key, OPTION_WIRING, Wiring};
use super::messages::{
    COLUMNS_8291, FULL_8291, FULL_829X, ROWS, choose_row, key_brightness, key_colour,
    per_key_mode, row,
};
use super::{NOTE_KEYS, Port, Variant};
use crate::hid_util::HidIo;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceOption, DeviceResult, Resend, Rgb,
    ZoneInfo,
};

/// Section 8: no source gives a limit; Candela's choice.
pub(super) const MAX_FPS_8291: f32 = 20.0;
/// Up to 121 messages a frame (section 8): Candela's choice.
pub(super) const MAX_FPS_829X: f32 = 10.0;

fn frame_of(colors: usize, leds: usize) -> DeviceResult<()> {
    if colors == leds {
        return Ok(());
    }
    Err(DeviceError::Protocol(format!(
        "frame has {colors} colours, expected {leds}"
    )))
}

/// An 8291 keyboard.
pub(super) struct Ite8291<I> {
    port: Port<I>,
    info: DeviceInfo,
    wiring: Wiring,
    keys: Vec<Key>,
    zones: Vec<ZoneInfo>,
    /// The colours it was last sent, by LED; `None`: unknown, so the next frame
    /// goes out.
    shown: Option<Vec<Rgb>>,
}

impl<I: HidIo> Ite8291<I> {
    /// Reads its firmware version (section 7.1), the only message before `start`.
    /// A keyboard that doesn't answer it gets nothing else.
    pub(super) fn connect(io: I, mut info: DeviceInfo) -> DeviceResult<Self> {
        let mut port = Port::new(io, Gate::new(Variant::Ite8291));
        info.firmware = Some(port.read_firmware()?);
        let mut dev = Self {
            port,
            info,
            wiring: Wiring::Usual,
            keys: Vec::new(),
            zones: Vec::new(),
            shown: None,
        };
        dev.wire(Wiring::Usual);
        Ok(dev)
    }

    fn wire(&mut self, wiring: Wiring) {
        self.wiring = wiring;
        self.keys = keys::ite8291(wiring);
        self.zones = vec![keys::zone(&self.keys, true)];
        self.shown = None;
    }

    /// Section 7.1: the mode message with full brightness, then each row: chosen,
    /// then its colours. Columns without a key get black.
    fn send_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let mut grid = [[Rgb::BLACK; COLUMNS_8291 as usize]; ROWS as usize];
        for (k, &c) in self.keys.iter().zip(colors) {
            grid[usize::from(k.row)][usize::from(k.col)] = c;
        }
        self.port.send(Out::Feature(&per_key_mode(FULL_8291)))?;
        for (r, colours) in (0..ROWS).zip(&grid) {
            self.port.send(Out::Feature(&choose_row(r)))?;
            self.port.send(Out::Output(&row(colours)))?;
        }
        Ok(())
    }
}

impl<I: HidIo> Device for Ite8291<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::live(MAX_FPS_8291).with_note(NOTE_KEYS)
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.shown = None;
        self.port.gate.open();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        frame_of(colors.len(), self.keys.len())?;
        if self.shown.as_deref() == Some(colors) {
            return Ok(());
        }
        match self.send_frame(colors) {
            Ok(()) => {
                self.shown = Some(colors.to_vec());
                Ok(())
            }
            Err(e) => {
                self.shown = None;
                Err(e)
            }
        }
    }

    /// The default: the firmware's brightness keys and other programs change it
    /// meanwhile (section 7.1).
    fn resend(&self) -> Resend {
        Resend::DEFAULT
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    fn options(&self) -> Vec<DeviceOption> {
        vec![keys::wiring_option(self.wiring)]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        if key != OPTION_WIRING {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        }
        let value = keys::wiring_option(self.wiring).check(value)?;
        let wiring = value
            .as_str()
            .and_then(keys::wiring_named)
            .ok_or_else(|| DeviceError::Unsupported(format!("no key wiring {value}")))?;
        if wiring != self.wiring {
            self.wire(wiring);
        }
        Ok(())
    }

    /// Nothing goes out: the keys keep the last colours (section 7.1).
    fn stop(&mut self) -> DeviceResult<()> {
        self.port.gate.close();
        self.shown = None;
        Ok(())
    }
}

/// An 829x keyboard.
pub(super) struct Ite829x<I> {
    port: Port<I>,
    info: DeviceInfo,
    /// Each LED's id (4.4), in LED order.
    ids: Vec<u8>,
    zones: Vec<ZoneInfo>,
    /// The colours it was last sent, by LED; `None`: unknown, so every key goes
    /// out with the next frame.
    shown: Option<Vec<Rgb>>,
}

impl<I: HidIo> Ite829x<I> {
    /// Nothing is sent before `start`: the 829x answers no reads (section 10).
    pub(super) fn new(io: I, info: DeviceInfo) -> Self {
        let keys = keys::ite829x();
        Self {
            port: Port::new(io, Gate::new(Variant::Ite829x)),
            info,
            ids: keys::ids(&keys),
            zones: vec![keys::zone(&keys, false)],
            shown: None,
        }
    }

    /// Section 7.2: the brightness, then the keys whose colour changed.
    fn send_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let changed: Vec<usize> = (0..colors.len())
            .filter(|&i| self.shown.as_ref().is_none_or(|s| s[i] != colors[i]))
            .collect();
        if changed.is_empty() {
            return Ok(());
        }
        self.port.send(Out::Feature(&key_brightness(FULL_829X)))?;
        for i in changed {
            self.port
                .send(Out::Feature(&key_colour(self.ids[i], colors[i])))?;
        }
        Ok(())
    }
}

impl<I: HidIo> Device for Ite829x<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::live(MAX_FPS_829X).with_note(NOTE_KEYS)
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.shown = None;
        self.port.gate.open();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        frame_of(colors.len(), self.ids.len())?;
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

    fn resend(&self) -> Resend {
        Resend::DEFAULT
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    /// Nothing goes out: the keys keep the last colours (section 7.2).
    fn stop(&mut self) -> DeviceResult<()> {
        self.port.gate.close();
        self.shown = None;
        Ok(())
    }
}
