//! The Seiren V3 Chroma microphone (`docs/protocols/razer-2.md`, section 16.1),
//! which takes a 64-byte form of Razer's report (section 16.2).
//!
//! A feature report with report id 07: status 00, transaction id, three bytes 00,
//! data size, command class and id, 54 argument bytes, an XOR checksum of bytes 0 to
//! 61 (unlike the 90-byte report's it covers the status and the transaction id) and
//! 00. Candela sends one message, the frame row `0F 03 00 00 00 00 09` with the ten
//! LEDs' colours ([`allowed`] lets nothing else out). Neither a show-frame command
//! nor any read or reply is described for it, so none is sent (section 14).

use super::layout::Map;
use super::{DRIVER, Meta};
use crate::descriptors::Opened;
use crate::hid_util::{self, HidIo, classify};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Rgb, ZoneInfo,
    ZoneLayout,
};
use hidapi::HidApi;
use std::time::Duration;

pub(super) const PID: u16 = 0x056F;
pub(super) const NAME: &str = "Seiren V3 Chroma";

/// Report id 07, then the message.
pub(super) const REPORT_LEN: usize = 65;
const REPORT_ID: u8 = 0x07;
const TID: u8 = 0x1F;
/// Offsets in the hidapi buffer: the message's plus one.
const AT_TID: usize = 2;
const AT_SIZE: usize = 6;
const AT_CLASS: usize = 7;
const AT_ID: usize = 8;
const AT_ARGS: usize = 9;
const AT_CHECKSUM: usize = 63;
pub(super) const LEDS: usize = 10;
const SIZE: usize = 5 + 3 * LEDS;

const FPS: f32 = 30.0;
/// The frame goes out again this often while nothing changes, as on the other cabled
/// Razer devices.
const REPEAT: Duration = Duration::from_secs(5);
const NOTE: &str = "Candela saves nothing on the microphone. When Candela stops, its last colours stay \
    until the microphone is unplugged, which brings its own lighting back.";

fn checksum(report: &[u8]) -> u8 {
    report[1..AT_CHECKSUM].iter().fold(0, |x, b| x ^ b)
}

/// The frame: every LED's colour in column order.
pub(super) fn frame(colors: &[Rgb; LEDS]) -> [u8; REPORT_LEN] {
    let mut r = [0u8; REPORT_LEN];
    r[0] = REPORT_ID;
    r[AT_TID] = TID;
    r[AT_SIZE] = SIZE as u8;
    r[AT_CLASS] = 0x0F;
    r[AT_ID] = 0x03;
    r[AT_ARGS + 4] = LEDS as u8 - 1;
    for (slot, c) in r[AT_ARGS + 5..].chunks_exact_mut(3).zip(colors) {
        slot.copy_from_slice(&[c.r, c.g, c.b]);
    }
    r[AT_CHECKSUM] = checksum(&r);
    r
}

/// Whether `report` is the frame as section 16.2 lays it out. The only gate to the
/// microphone.
pub(super) fn allowed(report: &[u8]) -> Result<(), String> {
    if report.len() != REPORT_LEN {
        return Err(format!("{} bytes instead of {REPORT_LEN}", report.len()));
    }
    let head = [
        REPORT_ID,
        0x00,
        TID,
        0x00,
        0x00,
        0x00,
        SIZE as u8,
        0x0F,
        0x03,
        0x00,
        0x00,
        0x00,
        0x00,
        LEDS as u8 - 1,
    ];
    let rest = &report[AT_ARGS + SIZE..AT_CHECKSUM];
    if report[..head.len()] != head
        || rest.iter().any(|&b| b != 0)
        || report[AT_CHECKSUM] != checksum(report)
        || report[REPORT_LEN - 1] != 0
    {
        return Err("not the Seiren V3 Chroma's frame".into());
    }
    Ok(())
}

pub(super) struct Seiren<I: HidIo> {
    io: I,
    info: DeviceInfo,
    map: Map,
    last: Option<Vec<Rgb>>,
}

impl<I: HidIo> Seiren<I> {
    pub(super) fn new(io: I, meta: Meta) -> Self {
        Self {
            io,
            info: DeviceInfo {
                id: meta.id,
                name: format!("Razer {NAME}"),
                vendor: "Razer".into(),
                kind: DeviceKind::Other,
                driver: DRIVER.into(),
                location: meta.location,
                serial: meta.serial,
                firmware: None,
                product: None,
            },
            map: map(),
            last: None,
        }
    }

    fn send(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let rows = self.map.rows_of(colors);
        let mut row = [Rgb::BLACK; LEDS];
        row.copy_from_slice(&rows[0]);
        let report = frame(&row);
        allowed(&report).map_err(|why| {
            DeviceError::Protocol(format!("Candela refused to send a report: {why}"))
        })?;
        self.io.send_feature_report(&report).map_err(classify)
    }
}

/// Columns 0 to 3 along the lower front from right to left (shown from left to
/// right), 4 and 5 at the lower right, 6 to 9 along the top from left to right.
fn map() -> Map {
    let zones = [("Lower front", 4), ("Lower right", 2), ("Top", 4)]
        .map(|(name, n)| ZoneInfo::new(name, n, ZoneLayout::Linear));
    Map {
        rows: 1,
        cols: LEDS as u8,
        zones: zones.into(),
        cells: [3, 2, 1, 0, 4, 5, 6, 7, 8, 9].map(|c| vec![(0, c)]).into(),
    }
}

impl<I: HidIo> Device for Seiren<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.map.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::live(FPS)
            .with_keepalive(REPEAT)
            .with_note(NOTE)
    }

    fn start(&mut self) -> DeviceResult<()> {
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != LEDS {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {LEDS}",
                colors.len()
            )));
        }
        self.last = Some(colors.to_vec());
        self.send(colors)
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        match self.last.clone() {
            Some(last) => self.send(&last),
            None => Ok(()),
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        Ok(())
    }
}

/// Opens the microphone on its matched interface. The USB id must be its own: a
/// device rule can't send this form to another device.
pub(super) fn open(api: &HidApi, info: &hidapi::DeviceInfo) -> Opened {
    if info.product_id() != PID {
        return (
            Err(format!("only the {NAME} takes this form of the report")),
            Vec::new(),
        );
    }
    match hid_util::open_device(api, info) {
        Ok(io) => (Ok(Box::new(Seiren::new(io, Meta::of(info)))), Vec::new()),
        Err(e) => (Err(e), Vec::new()),
    }
}
