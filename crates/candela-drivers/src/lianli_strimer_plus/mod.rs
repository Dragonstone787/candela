//! Lian Li Strimer Plus, wired (`0cf2:a200`): the controller of the lit 24-pin and
//! GPU power extension cables, twelve strips ("ports") on two channels: six of 20 LEDs
//! on the 24-pin cable, up to six of 27 on the GPU cable.
//!
//! **Experimental**, untested on real hardware. Ported from lian-li-linux
//! (<https://github.com/sgtaziz/lian-li-linux>, commit 09b7ffecc8):
//! `crates/lianli-devices/src/strimer_plus.rs`. Its licence:
//!
//! ```text
//! MIT License
//!
//! Copyright (c) 2026 sgtaziz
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
//! # The hardware
//!
//! The controller is opened on its first HID interface, as lian-li-linux does.
//! Settings go out as feature reports with id `E0`, colours as output reports; the
//! controller answers requests with input report `E0`, read on request (which needs
//! a second handle on Windows, see [`hid_util::with_input_reports`]). lian-li-linux
//! pauses 40 ms after every report, twice the UNI hubs' pause, and so does Candela.
//! The first channel has six strips; Candela asks the controller how many the second
//! has (4 or 6; 6 when it doesn't answer) and for its firmware version when it opens
//! it, waiting at most [`READ_LIMIT`] for each answer. Each strip is a zone. That the
//! 24-pin cable is on the first channel is lian-li-linux's order, untested.
//!
//! # Live frames
//!
//! lian-li-linux shows direct colours as a strip's static effect
//! (`E0 10+p 01 00 00 00`: speed byte 0, forward, brightness byte 0, the
//! brightest), then its colours (`E0 30+p` and R, B, G for each of 27 LEDs, also for the
//! 24-pin cable's shorter strips: the rest stay black),
//! then the port-enable report for every strip (`E0 2C hi lo`). It fills a strip's
//! 27 colours with one; Candela sends each LED its own colour in the same report
//! (the controller's colour report has an entry per LED, as on the UNI hubs of the
//! same chip family, where lian-li-linux sends a colour per fan in one report).
//! Candela sends that for every strip whose colours changed, then the enable report
//! once, pausing 40 ms after each report, so a frame that changes every strip takes
//! about a second. Red + green + blue of an LED is capped at half of full white, as
//! Lian Li dims static white.
//!
//! # What is never sent
//!
//! The controller's own effects (breathing, rainbows, meteor, the "complete" effects
//! that span a channel), their speeds, directions and brightness levels, turning
//! strips off, motherboard ARGB sync (effect mode `40` on strip 1 with an empty
//! enable report), single-strip enables and merged lighting. No source says
//! whether the controller keeps any of them over a power cut. `stop` sends nothing
//! either: the strips keep Candela's last colours until they lose power, as
//! lian-li-linux leaves them. Everything goes through [`protocol::allowed`], which
//! refuses all of these.

mod protocol;
#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Rgb, ZoneInfo,
    ZoneLayout,
};
use hidapi::HidApi;
use protocol::{CHANNEL_1_PORTS, Out};
use std::time::Duration;

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "lianli_strimer_plus";

/// Devices handled by this driver: the first HID interface (lian-li-linux opens it
/// without a usage-page filter).
pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: "Lian Li",
    name: "Strimer Plus",
    vid: 0x0CF2,
    pid: Some(0xA200),
    interface: None,
    usage_page: None,
    usage: None,
    collection: None,
    experimental: true,
}];

/// Pause after every report: lian-li-linux's `CMD_DELAY`.
const PACKET_GAP: Duration = Duration::from_millis(40);
/// The longest a request may wait for its answer where it can be cancelled (Windows).
const READ_LIMIT: Duration = Duration::from_millis(50);
/// Strips on the second channel when the controller doesn't say (lian-li-linux's).
const DEFAULT_CHANNEL_2_PORTS: u8 = 6;

/// Opens the controller and asks for its firmware version and the second channel's
/// strips. Nothing is set until the first frame.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let dev = hid_util::open_device(api, info)?;
    let device_info = DeviceInfo {
        id: hid_util::port_id(DRIVER, info),
        name: entry.name.to_string(),
        vendor: entry.vendor.to_string(),
        kind: DeviceKind::LedStrip,
        driver: DRIVER.to_string(),
        location: info.path().to_string_lossy().into_owned(),
        serial: None,
        firmware: None,
        product: None,
    };
    let io = hid_util::with_input_reports(dev, info);
    let link = Link {
        io,
        ports: protocol::MAX_PORTS,
        gap: PACKET_GAP,
        sleep: std::thread::sleep,
    };
    Ok(Box::new(Strimer::open(link, device_info)))
}

/// The controller's handle, through which every report passes the allow-list.
struct Link<I> {
    io: I,
    /// Strips on the controller, for the allow-list.
    ports: u8,
    /// Pause after each report (tests count it instead of waiting).
    gap: Duration,
    sleep: fn(Duration),
}

impl<I: HidIo> Link<I> {
    /// The only write: `out` goes out if [`protocol::allowed`] lets it, then the
    /// pause.
    fn send(&mut self, out: Out<'_>) -> DeviceResult<()> {
        protocol::allowed(self.ports, out).map_err(DeviceError::Protocol)?;
        match out {
            Out::Feature(b) => self.io.send_feature_report(b)?,
            Out::Output(b) => {
                self.io.write(b)?;
            }
        }
        if !self.gap.is_zero() {
            (self.sleep)(self.gap);
        }
        Ok(())
    }

    /// Sends a request and reads the controller's answer (input report `E0`).
    fn request(&mut self, req: &[u8]) -> DeviceResult<Vec<u8>> {
        self.send(Out::Feature(req))?;
        let mut buf = vec![0u8; protocol::INPUT_LEN];
        buf[0] = protocol::REPORT_ID;
        let n = self.io.get_input_report_within(&mut buf, READ_LIMIT)?;
        buf.truncate(n.min(protocol::INPUT_LEN));
        Ok(buf)
    }
}

/// The controller under host control.
struct Strimer<I> {
    link: Link<I>,
    info: DeviceInfo,
    /// Strips on the controller: 6 on the first channel, 4 or 6 on the second.
    ports: u8,
    zones: Vec<ZoneInfo>,
    /// Colour report last sent to each strip; `None` when unknown.
    sent: Vec<Option<Vec<u8>>>,
}

impl<I: HidIo> Strimer<I> {
    /// Asks for the firmware version and the second channel's strips; the controller
    /// is opened without them if it doesn't answer.
    fn open(mut link: Link<I>, mut info: DeviceInfo) -> Self {
        match link.request(&protocol::firmware_request()) {
            Ok(reply) => info.firmware = protocol::parse_firmware(&reply),
            Err(e) => tracing::debug!("{}: no firmware version: {e}", info.name),
        }
        let second = match link.request(&protocol::ports_request()) {
            Ok(reply) => protocol::parse_ports(&reply),
            Err(e) => {
                tracing::debug!("{}: no strip count: {e}", info.name);
                None
            }
        };
        let ports = CHANNEL_1_PORTS + second.unwrap_or(DEFAULT_CHANNEL_2_PORTS);
        link.ports = ports;
        let zones = (0..ports)
            .map(|p| ZoneInfo::new(format!("Port {}", p + 1), protocol::leds(p), ZoneLayout::Linear))
            .collect();
        Self {
            link,
            info,
            ports,
            zones,
            sent: vec![None; usize::from(ports)],
        }
    }
}

impl<I: HidIo> Device for Strimer<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        // A frame that changes every strip: two reports for each, then the enable report.
        let reports = 2 * u32::from(self.ports) + 1;
        Capabilities::live(1.0 / (PACKET_GAP * reports).as_secs_f32())
            .with_note("Experimental: not yet tested on real hardware.")
            .with_note(
                "Each update sends every changed strip as its own USB reports and waits 40 ms \
                 after each (as lian-li-linux does), so a change across all strips takes about \
                 a second. lian-li-linux gives each strip one colour; Candela sends each LED \
                 its own, which is untested.",
            )
            .with_note("White is limited to half brightness, as Lian Li does.")
            .with_note(
                "When Candela stops, the strips keep their last colours; the controller's own \
                 effects aren't used.",
            )
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.sent.fill(None);
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let total = self.total_leds();
        if colors.len() != total {
            return Err(DeviceError::Protocol(format!(
                "expected {total} colours, got {}",
                colors.len()
            )));
        }
        let mut changed = false;
        let mut rest = colors;
        for port in 0..self.ports {
            let (leds, tail) = rest.split_at(protocol::leds(port));
            rest = tail;
            let report = protocol::colors(port, leds);
            if self.sent[usize::from(port)].as_ref() == Some(&report) {
                continue;
            }
            self.sent[usize::from(port)] = None;
            self.link
                .send(Out::Feature(&protocol::static_effect(port)))?;
            self.link.send(Out::Output(&report))?;
            self.sent[usize::from(port)] = Some(report);
            changed = true;
        }
        if changed {
            let all = protocol::all_ports(self.ports);
            if let Err(e) = self.link.send(Out::Feature(&protocol::enable(all))) {
                // Sent again with the next frame.
                self.sent.fill(None);
                return Err(e);
            }
        }
        Ok(())
    }

    /// The controller never answers, so a report it dropped would stay dropped while
    /// the lighting stands still: the next frame sends every strip again.
    fn forget_shown(&mut self) {
        self.sent.fill(None);
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // Nothing to hand back (see the module docs).
        self.sent.fill(None);
        Ok(())
    }
}
