//! The LED ring of Lian Li's Universal Screen 8.8″ (`0416:8050`): 60 LEDs on a USB
//! device of their own beside the screen ([`super::lianli_usb_lcd`]).
//!
//! **Experimental**, untested on real hardware. Ported from lian-li-linux
//! (<https://github.com/sgtaziz/lian-li-linux>, commit 09b7ffecc8; Copyright (c) 2026
//! sgtaziz, MIT licence, see the NOTICE file of this crate):
//! `crates/lianli-devices/src/winusb/led.rs` (the packets, the reopen and the one
//! retry), with the ring's USB id and LED count from
//! `crates/lianli-devices/src/registry.rs` and `crates/lianli-shared/src/device_id.rs`.
//!
//! A frame is three 64-byte packets on endpoint 0x01 of interface 0: `11`, the
//! number of its first LED (0, 20, 40), two zero bytes, then 20 colours as red,
//! green, blue. The ring shows the last frame it got: nothing is stored on it, and
//! nothing is sent when Candela stops (it keeps its colours, as with lian-li-linux).
//! A frame that fails goes out again, once, after the device is reopened.
//!
//! Nothing is opened until the lighting starts. Every packet passes [`check`] right
//! before the only write: a frame packet as above, nothing else.

use super::lianli_aio_lighting::SupportedLighting;
use crate::transport::usb::NusbBulk;
use crate::transport::{BulkIo, stable_tail};
use candela_core::products::Drawing;
use candela_core::products::lianli::universal_screen;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Rgb, ZoneInfo,
    ZoneLayout,
};
use std::time::Duration;

/// Driver name, the start of the ring's device id.
pub const DRIVER: &str = "lianli_screen_lighting";

const HOLDERS: &str =
    "L-Connect 3 or lian-li-linux may hold the screen's lighting; quit it and retry";

/// The rings Candela drives.
pub const SUPPORTED: &[SupportedLighting] = &[SupportedLighting {
    driver: DRIVER,
    vendor: "Lian Li",
    name: "Universal Screen 8.8\" lighting",
    vid: 0x0416,
    pid: 0x8050,
    usb_bulk: true,
    hid_interface: None,
    experimental: true,
}];

pub const LEDS: usize = 60;
/// The id its drawing goes by: the LEDs round the screen as the wireless version's.
const PRODUCT: &str = "lianli.universal_screen_88";
const LEDS_PER_PACKET: usize = 20;
const PACKET_LEN: usize = 64;
const CMD_SET_LEDS: u8 = 0x11;
const EP_OUT: u8 = 0x01;
/// lian-li-linux's USB timeout.
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_FPS: f32 = 30.0;

/// The packets of one frame: missing colours are black, extra ones are dropped.
fn packets(colors: &[Rgb]) -> Vec<[u8; PACKET_LEN]> {
    (0..LEDS / LEDS_PER_PACKET)
        .map(|chunk| {
            let first = chunk * LEDS_PER_PACKET;
            let mut p = [0u8; PACKET_LEN];
            p[0] = CMD_SET_LEDS;
            p[1] = first as u8;
            for i in 0..LEDS_PER_PACKET {
                let c = colors.get(first + i).copied().unwrap_or_default();
                p[4 + i * 3..7 + i * 3].copy_from_slice(&[c.r, c.g, c.b]);
            }
            p
        })
        .collect()
}

/// The allow-list: a frame packet of [`packets`]' shape (64 bytes, command `11`, the
/// first LED of one of the three chunks, zeros before the colours).
pub fn check(packet: &[u8]) -> Result<(), String> {
    let first_leds = (0..LEDS).step_by(LEDS_PER_PACKET);
    if packet.len() == PACKET_LEN
        && packet[0] == CMD_SET_LEDS
        && first_leds.into_iter().any(|l| usize::from(packet[1]) == l)
        && packet[2..4] == [0, 0]
    {
        Ok(())
    } else {
        Err(format!(
            "{} bytes starting {:02x?} aren't a frame packet of the ring",
            packet.len(),
            &packet[..packet.len().min(4)]
        ))
    }
}

/// Sends one packet if the allow-list lets it: the only write to the ring.
fn send(io: &mut dyn BulkIo, packet: &[u8]) -> DeviceResult<()> {
    check(packet).map_err(|why| DeviceError::Protocol(format!("not sent: {why}")))?;
    let n = io.write(EP_OUT, packet, WRITE_TIMEOUT)?;
    if n != packet.len() {
        return Err(DeviceError::Io(format!(
            "write cut off after {n} of {} bytes",
            packet.len()
        )));
    }
    Ok(())
}

/// The Universal Screen's ring.
pub struct ScreenLighting {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    drawing: Option<Drawing>,
    open: Box<dyn FnMut() -> DeviceResult<Box<dyn BulkIo>> + Send>,
    io: Option<Box<dyn BulkIo>>,
}

impl ScreenLighting {
    fn new(
        info: DeviceInfo,
        open: impl FnMut() -> DeviceResult<Box<dyn BulkIo>> + Send + 'static,
    ) -> Self {
        // Round the long screen's edge, as the wireless version is drawn.
        let model = universal_screen::model(PRODUCT, &info.name, "Ring", LEDS);
        let (zones, drawing) = match model {
            Some(m) => (m.zones, Some(m.drawing)),
            None => (vec![ZoneInfo::new("Ring", LEDS, ZoneLayout::Ring)], None),
        };
        Self {
            info,
            zones,
            drawing,
            open: Box::new(open),
            io: None,
        }
    }

    fn send_frame(io: &mut dyn BulkIo, packets: &[[u8; PACKET_LEN]]) -> DeviceResult<()> {
        packets.iter().try_for_each(|p| send(io, p))
    }
}

impl Device for ScreenLighting {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn drawing(&self) -> Option<Drawing> {
        self.drawing.clone()
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::live(MAX_FPS)
            .with_note("Experimental: not yet tested on real hardware.")
            .with_note(universal_screen::note(LEDS))
            .with_note(
                "When Candela stops, the ring keeps its last colours. Don't run L-Connect 3 \
                 or lian-li-linux at the same time.",
            )
    }

    fn start(&mut self) -> DeviceResult<()> {
        if self.io.is_none() {
            self.io = Some((self.open)()?);
        }
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let io = self
            .io
            .as_mut()
            .ok_or_else(|| DeviceError::Protocol("not started".into()))?;
        let packets = packets(colors);
        match Self::send_frame(io.as_mut(), &packets) {
            Ok(()) => Ok(()),
            Err(DeviceError::Disconnected) => Err(DeviceError::Disconnected),
            Err(e) => {
                tracing::debug!("{}: frame failed ({e}); reopening", self.info.name);
                io.reopen()?;
                Self::send_frame(io.as_mut(), &packets)
            }
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // Nothing is sent: the ring keeps the last frame. The handle is let go.
        self.io = None;
        Ok(())
    }
}

/// The ring of one matched USB device; it is opened when its lighting starts.
pub fn open(
    dev: nusb::DeviceInfo,
    entry: &'static SupportedLighting,
) -> DeviceResult<Box<dyn Device>> {
    let serial = dev
        .serial_number()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let location = crate::transport::usb::location(&dev);
    let info = DeviceInfo {
        id: format!(
            "{DRIVER}:{:04x}:{:04x}:{}",
            entry.vid,
            entry.pid,
            stable_tail(serial.as_deref(), &location)
        ),
        name: entry.name.into(),
        vendor: entry.vendor.into(),
        kind: DeviceKind::Display,
        driver: DRIVER.into(),
        location,
        serial,
        firmware: None,
        product: None,
    };
    Ok(Box::new(ScreenLighting::new(info, move || {
        let bulk = NusbBulk::open(dev.clone(), 0, true, &[EP_OUT], HOLDERS)?;
        Ok(Box::new(bulk) as Box<dyn BulkIo>)
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::mock::{Event, Fail, MockBus};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn info() -> DeviceInfo {
        DeviceInfo {
            id: "lianli_screen_lighting:0416:8050:test".into(),
            name: "Universal Screen 8.8\" lighting".into(),
            vendor: "Lian Li".into(),
            kind: DeviceKind::Display,
            driver: DRIVER.into(),
            location: "mock".into(),
            serial: None,
            firmware: None,
            product: None,
        }
    }

    fn ring(bus: &MockBus) -> (ScreenLighting, Arc<AtomicUsize>) {
        let opens = Arc::new(AtomicUsize::new(0));
        let (n, b) = (opens.clone(), bus.clone());
        let dev = ScreenLighting::new(info(), move || {
            n.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(b.bulk()) as Box<dyn BulkIo>)
        });
        (dev, opens)
    }

    fn colors() -> Vec<Rgb> {
        (0..LEDS as u8)
            .map(|i| Rgb {
                r: i,
                g: 100 + i,
                b: 255 - i,
            })
            .collect()
    }

    #[test]
    fn a_frame_is_three_packets_byte_for_byte() {
        let bus = MockBus::new();
        let (mut d, opens) = ring(&bus);
        assert_eq!(d.total_leds(), LEDS);
        assert!(d.write_frame(&colors()).is_err(), "not started");
        assert_eq!(
            opens.load(Ordering::SeqCst),
            0,
            "nothing opened before the start"
        );
        d.start().unwrap();
        d.write_frame(&colors()).unwrap();
        let writes = bus.bulk_writes();
        assert_eq!(writes.len(), 3);
        for (chunk, (ep, p)) in writes.iter().enumerate() {
            assert_eq!(*ep, EP_OUT);
            assert_eq!(p.len(), 64);
            assert_eq!(&p[..4], &[0x11, chunk as u8 * 20, 0, 0]);
            let first = chunk as u8 * 20;
            assert_eq!(&p[4..7], &[first, 100 + first, 255 - first]);
            assert_eq!(&p[61..64], &[first + 19, 119 + first, 236 - first]);
        }
        for e in bus.events() {
            if let Event::BulkWrite { timeout, .. } = e {
                assert_eq!(timeout, WRITE_TIMEOUT);
            }
        }
        // A short frame is filled with black; a long one cut.
        bus.clear_events();
        d.write_frame(&colors()[..25]).unwrap();
        let w = bus.bulk_writes();
        assert_eq!(
            &w[1].1[4..19],
            &colors()[20..25]
                .iter()
                .flat_map(|c| [c.r, c.g, c.b])
                .collect::<Vec<_>>()[..]
        );
        assert!(w[1].1[19..].iter().all(|&b| b == 0) && w[2].1[4..].iter().all(|&b| b == 0));
        let mut long = colors();
        long.push(Rgb { r: 1, g: 2, b: 3 });
        bus.clear_events();
        d.write_frame(&long).unwrap();
        assert_eq!(bus.bulk_writes().len(), 3);
    }

    #[test]
    fn the_leds_go_round_the_long_screen_as_on_the_wireless_one() {
        let (d, _) = ring(&MockBus::new());
        let zones = d.zones();
        assert_eq!(zones.len(), 1);
        assert_eq!((zones[0].name.as_str(), zones[0].led_count), ("Ring", LEDS));
        let ZoneLayout::Points { points } = &zones[0].layout else {
            panic!("{:?}", zones[0].layout)
        };
        // From the top-left corner along the top, down the right side, back along
        // the bottom: a bar four times as wide as high, not a circle.
        assert!(points[1][0] > points[0][0] && (points[1][1] - points[0][1]).abs() < 0.01);
        assert!(points[0][0] < 0.1 && points[0][1] < 0.2);
        let right = points.iter().map(|p| p[0]).fold(0.0, f32::max);
        let bottom = points.iter().map(|p| p[1]).fold(0.0, f32::max);
        assert!(right > 0.9 && bottom > 0.8);
        assert!(points[29][1] > 0.8, "half way round it is at the bottom");
        let drawing = d.drawing().unwrap();
        assert_eq!(drawing.leds.len(), LEDS);
        assert!(drawing.size_mm[0] > 3.5 * drawing.size_mm[1]);
        // Drawn from the outline the wireless version's 88 come from.
        let outline = universal_screen::points(LEDS);
        assert!(drawing.leds.iter().zip(&outline).all(|(l, p)| (l.x - p[0]).abs() < 0.01 && (l.y - p[1]).abs() < 0.01));
        assert!(d.capabilities().notes.iter().any(|n| n.contains("a guess")));
    }

    #[test]
    fn nothing_else_goes_out() {
        for p in packets(&colors()) {
            check(&p).unwrap();
        }
        let good = packets(&colors())[1];
        let mut bad = Vec::new();
        for (at, value) in [
            (0, 0x12),
            (0, 0x00),
            (1, 10),
            (1, 60),
            (1, 255),
            (2, 1),
            (3, 1),
        ] {
            let mut p = good;
            p[at] = value;
            bad.push(p.to_vec());
        }
        bad.push(good[..63].to_vec());
        bad.push([&good[..], &[0]].concat());
        bad.push(Vec::new());
        let bus = MockBus::new();
        let mut io = bus.bulk();
        for p in &bad {
            assert!(check(p).is_err(), "{p:02x?}");
            assert!(matches!(send(&mut io, p), Err(DeviceError::Protocol(_))));
        }
        assert!(bus.events().is_empty(), "nothing reached the device");
    }

    #[test]
    fn a_failed_frame_goes_out_again_after_a_reopen() {
        let bus = MockBus::new();
        let (mut d, _) = ring(&bus);
        d.start().unwrap();
        bus.fail_bulk_writes(1, Fail::Stall);
        d.write_frame(&colors()).unwrap();
        let ev = bus.events();
        let reopen = ev.iter().position(|e| *e == Event::Reopen).unwrap();
        let after: Vec<&Event> = ev[reopen..]
            .iter()
            .filter(|e| matches!(e, Event::BulkWrite { .. }))
            .collect();
        assert_eq!(after.len(), 3, "the whole frame again");
        // Only once: a second failure is the frame's error.
        bus.clear_events();
        bus.fail_bulk_writes(2, Fail::Timeout);
        assert!(d.write_frame(&colors()).is_err());
        assert_eq!(
            bus.events().iter().filter(|e| **e == Event::Reopen).count(),
            1
        );
        // A cut-off write counts as failed.
        bus.clear_events();
        bus.fail_bulk_writes(1, Fail::Short(10));
        d.write_frame(&colors()).unwrap();
        assert!(bus.events().contains(&Event::Reopen));
    }

    #[test]
    fn an_unplugged_ring_is_reported_and_stop_sends_nothing() {
        let bus = MockBus::new();
        let (mut d, opens) = ring(&bus);
        d.start().unwrap();
        d.start().unwrap();
        assert_eq!(opens.load(Ordering::SeqCst), 1);
        bus.fail_bulk_writes(1, Fail::Disconnected);
        let r = d.write_frame(&colors());
        assert!(matches!(r, Err(DeviceError::Disconnected)), "{r:?}");
        assert!(!bus.events().contains(&Event::Reopen));
        bus.clear_events();
        d.stop().unwrap();
        assert!(bus.events().is_empty());
        // Started again, it opens afresh.
        d.start().unwrap();
        assert_eq!(opens.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn the_table_lists_the_ring() {
        let e = &SUPPORTED[0];
        assert_eq!((e.vid, e.pid, e.driver), (0x0416, 0x8050, DRIVER));
        assert!(e.usb_bulk && e.experimental);
    }
}
