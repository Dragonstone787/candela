//! ASUS ROG monitors with the Aura USB protocol and the ROG Aura Monitor Light Bar
//! (part B of `docs/protocols/monitor-lighting.md`; section numbers in comments are
//! its). **Experimental**, like the rest of the module.
//!
//! Usage page FF72, usage 00A1, on interface 1 (the light bar: 2). The messages are
//! those of Candela's motherboard driver ([`crate::asus_aura_usb`], whose functions
//! build them here too), with three differences (section 4.B):
//!
//! - the LED count is at byte 32 of the answer to `EC B0`, a byte after the
//!   motherboards' count;
//! - the start message `EC 35 00 00 00 FF 00 00 01` has 01 at byte 8, which nobody
//!   understands; both sources send it so;
//! - only the fixed channel: one colour report `EC 40 84 00 nn`, direct channel 4 with
//!   the show bit, at most 20 LEDs.
//!
//! A monitor that reports no LEDs or more than 20 is left alone, with the count in the
//! log (question 3). The allow-list ([`Gate`]) is this driver's own and lets out
//! these three messages only: none of the motherboards' stores, effects or other
//! queries. No source knows how to hand the lights back, so a stop sends one last
//! frame in black (section 7.B).

use super::{VID, capabilities, zone};
use crate::SupportedDevice;
use crate::asus_aura_usb::{
    CMD_CONFIG, CMD_DIRECT, DIRECT_APPLY, LEDS_PER_PACKET, MODE_DIRECT, ONBOARD_DIRECT_CHANNEL,
    PACKET_LEN, QUERY_ATTEMPTS, REPLY_CONFIG, REPLY_TIMEOUT, REPORT_ID, direct_packets,
    effect_packet, request,
};
use crate::hid_util::{self, HidIo, classify};
use crate::laptop_usb::refused;
use crate::read_only::{answer, describe, drain};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Rgb, ZoneInfo,
};
use hidapi::HidApi;

pub const DRIVER: &str = "asus_rog_monitor_aura";

const fn monitor(pid: u16, name: &'static str, interface: i32) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "ASUS",
        name,
        vid: VID,
        pid: Some(pid),
        interface: Some(interface),
        usage_page: Some(0xFF72),
        usage: Some(0x00A1),
        collection: None,
        experimental: true,
    }
}

/// The light bar, which sits on a monitor but isn't one.
const LIGHT_BAR: u16 = 0x1AC8;
/// The XG27ACDNG, whose three LEDs one source names.
const XG27ACDNG: u16 = 0x1BC9;

/// Table 2.B.
pub const SUPPORTED: &[SupportedDevice] = &[
    monitor(0x1BA3, "ROG Strix XG27AQDMG", 1),
    monitor(XG27ACDNG, "ROG Strix XG27ACDNG", 1),
    monitor(0x1BB4, "ROG Strix XG27UCG", 1),
    monitor(0x1B2B, "ROG Swift PG32UCDM", 1),
    monitor(0x1C9B, "ROG Swift PG32UCDMR", 1),
    monitor(0x1BCA, "ROG Swift PG32UCDP", 1),
    monitor(LIGHT_BAR, "ROG Aura Monitor Light Bar (ALB01)", 2),
];

/// Where the answer to `EC B0` holds the LED count (byte 0 is the report id).
const COUNT_AT: usize = 32;
/// The byte after the motherboards' direct-mode message: 01, not understood.
const START_EXTRA: usize = 8;

/// `EC 35 00 00 00 FF 00 00 01`: channel 0 in direct mode, kept in RAM only.
fn start_packet() -> [u8; PACKET_LEN] {
    let mut p = effect_packet(0, MODE_DIRECT);
    p[START_EXTRA] = 0x01;
    p
}

/// The product id of the device `vid:pid` that matched `entry`, which is opened only
/// as itself: its ids must be the entry's own, and the entry one of [`SUPPORTED`].
/// Checked before the device is opened, so a device rule's stranger is sent nothing.
fn as_itself(vid: u16, pid: u16, entry: &SupportedDevice) -> Result<u16, String> {
    (vid == VID && entry.pid == Some(pid) && SUPPORTED.contains(entry))
        .then_some(pid)
        .ok_or_else(|| format!("{DRIVER}: opens each id only as itself"))
}

/// The colour report of the fixed channel: one packet, as there are 20 LEDs at most.
fn colour_report(colors: &[Rgb]) -> DeviceResult<[u8; PACKET_LEN]> {
    match direct_packets(ONBOARD_DIRECT_CHANNEL, colors)[..] {
        [p] => Ok(p),
        _ => Err(DeviceError::Protocol(format!("{} colours aren't one report", colors.len()))),
    }
}

/// The allow-list: the three messages of section 6.B, the colours for exactly the
/// LEDs the monitor reported.
#[derive(Clone, Copy, Debug, Default)]
struct Gate {
    /// 0 until the monitor reported its count: no colours then.
    leds: usize,
}

impl Gate {
    fn check(&self, p: &[u8]) -> Result<(), String> {
        if p.len() != PACKET_LEN || p[0] != REPORT_ID {
            return Err(refused(p, "a packet is report EC and 64 bytes"));
        }
        let colours = [REPORT_ID, CMD_DIRECT, ONBOARD_DIRECT_CHANNEL | DIRECT_APPLY, 0, self.leds as u8];
        let end = 5 + 3 * self.leds;
        let ok = *p == request(CMD_CONFIG)
            || *p == start_packet()
            || ((1..=LEDS_PER_PACKET).contains(&self.leds)
                && p[..5] == colours
                && p[end..].iter().all(|&b| b == 0));
        if ok {
            Ok(())
        } else {
            Err(refused(p, "only EC B0, the start and the colours of the fixed channel go out"))
        }
    }
}

struct AuraMonitor<I> {
    io: I,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    gate: Gate,
    started: bool,
    /// The last colour report that went out.
    shown: Option<[u8; PACKET_LEN]>,
    /// Candela lit it since it started: a stop leaves it black.
    lit: bool,
}

impl<I: HidIo> AuraMonitor<I> {
    /// Reads the LED count (section 7.B) and refuses a monitor with none or more than
    /// one colour report holds.
    fn open(io: I, info: DeviceInfo, pid: u16) -> DeviceResult<Self> {
        let mut d = Self {
            io,
            info,
            zones: Vec::new(),
            gate: Gate::default(),
            started: false,
            shown: None,
            lit: false,
        };
        let leds = usize::from(d.count()?);
        if !(1..=LEDS_PER_PACKET).contains(&leds) {
            tracing::warn!(
                "{}: the monitor reports {leds} LEDs; Candela drives 1 to {LEDS_PER_PACKET} and leaves it alone",
                d.info.name
            );
            return Err(DeviceError::Unsupported(format!(
                "the monitor reports {leds} LEDs, and only 1 to {LEDS_PER_PACKET} can be driven"
            )));
        }
        tracing::info!("{}: {leds} LEDs", d.info.name);
        d.gate.leds = leds;
        let names: &[&str] = if pid == XG27ACDNG { &["Logo left", "Logo centre", "Logo right"] } else { &[] };
        let name = if pid == LIGHT_BAR { "Light bar" } else { "Lights" };
        d.zones = vec![zone(name, leds, names)];
        Ok(d)
    }

    /// The count byte of the answer to `EC B0`, asked twice at most.
    fn count(&mut self) -> DeviceResult<u8> {
        drain(&mut self.io).map_err(classify)?;
        for _ in 0..QUERY_ATTEMPTS {
            self.send(&request(CMD_CONFIG))?;
            let reply = answer(&mut self.io, REPLY_TIMEOUT, |r| {
                (r.len() > COUNT_AT && r[0] == REPORT_ID && r[1] == REPLY_CONFIG).then(|| r[COUNT_AT])
            });
            match reply.map_err(classify) {
                Err(DeviceError::Timeout) => {}
                done => return done,
            }
        }
        Err(DeviceError::Protocol("no answer to EC B0 within 100 ms".into()))
    }

    /// The only write: a packet of the allow-list.
    fn send(&mut self, p: &[u8; PACKET_LEN]) -> DeviceResult<()> {
        if let Err(why) = self.gate.check(p) {
            tracing::error!("{}: {why}", self.info.name);
            return Err(DeviceError::Protocol(why));
        }
        self.io.write(p).map(|_| ()).map_err(classify)
    }

    fn show(&mut self, p: [u8; PACKET_LEN]) -> DeviceResult<()> {
        self.shown = None;
        self.lit = true;
        self.send(&p)?;
        self.shown = Some(p);
        Ok(())
    }
}

impl<I: HidIo> Device for AuraMonitor<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        capabilities()
    }

    /// Direct mode, once (section 7.B).
    fn start(&mut self) -> DeviceResult<()> {
        self.forget_shown();
        self.send(&start_packet())?;
        self.started = true;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.gate.leds {
            return Err(DeviceError::Protocol(format!(
                "expected {} colours, got {}",
                self.gate.leds,
                colors.len()
            )));
        }
        if !self.started {
            self.start()?;
        }
        let p = colour_report(colors)?;
        if self.shown == Some(p) {
            return Ok(());
        }
        self.show(p)
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    /// One last frame in black, as one source does at its exit (section 7.B), if
    /// Candela lit the monitor at all.
    fn stop(&mut self) -> DeviceResult<()> {
        self.forget_shown();
        self.started = false;
        if !self.lit {
            return Ok(());
        }
        self.show(colour_report(&vec![Rgb::BLACK; self.gate.leds])?)?;
        self.lit = false;
        Ok(())
    }
}

pub fn open(
    api: &HidApi,
    found: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let pid = as_itself(found.vendor_id(), found.product_id(), entry)?;
    let io = hid_util::open_device(api, found)?;
    let id = hid_util::device_id(DRIVER, found);
    let kind = if pid == LIGHT_BAR { DeviceKind::LedStrip } else { DeviceKind::Display };
    let info = describe(found, id, ("ASUS", entry.name), kind, DRIVER);
    let d = AuraMonitor::open(io, info, pid).map_err(|e| format!("ASUS {}: {e}", entry.name))?;
    Ok(Box::new(d))
}

/// Against the golden packets of section 13 and the forbidden list of section 11.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use crate::read_only::testing::{Answering, packet, test_info};
    use std::sync::{Arc, Mutex};

    const RED: Rgb = Rgb::new(0xFF, 0, 0);
    const GREEN: Rgb = Rgb::new(0, 0xFF, 0);
    const BLUE: Rgb = Rgb::new(0, 0, 0xFF);

    type Rule = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;

    /// The answer to `EC B0` with `count` at byte 32 and a motherboard-like table
    /// around it: 3 at byte 31, where the motherboards' count is.
    fn table(count: u8) -> Vec<u8> {
        let mut r = packet("EC 30 00 00 1E 9F 03", PACKET_LEN);
        r[31] = 3;
        r[COUNT_AT] = count;
        r
    }

    /// A monitor whose answer to `EC B0` is `reply` (none: silent).
    fn monitor(reply: Option<Vec<u8>>, pid: u16) -> (DeviceResult<AuraMonitor<Answering<Rule>>>, MockIo) {
        let mock = MockIo::new();
        let rule: Rule = Box::new(move |w| match (&reply, w[1]) {
            (Some(r), 0xB0) => vec![r.clone()],
            _ => Vec::new(),
        });
        let io = Answering { mock: mock.clone(), rule };
        (AuraMonitor::open(io, test_info(DRIVER), pid), mock)
    }

    fn opened(count: u8) -> (AuraMonitor<Answering<Rule>>, MockIo) {
        let (d, mock) = monitor(Some(table(count)), 0x1BA3);
        (d.unwrap(), mock)
    }

    fn colours(head: &str, colors: &[Rgb]) -> Vec<u8> {
        let mut p = packet(head, 5);
        for c in colors {
            p.extend([c.r, c.g, c.b]);
        }
        p.resize(PACKET_LEN, 0);
        p
    }

    #[test]
    fn a_session_matches_the_golden_packets() {
        let (mut d, io) = opened(3);
        // GB1.
        assert_eq!(io.writes(), [packet("EC B0", PACKET_LEN)]);
        assert_eq!(d.zones()[0].led_count, 3);
        io.clear();
        d.start().unwrap();
        // GB2.
        assert_eq!(io.writes(), [packet("EC 35 00 00 00 FF 00 00 01", PACKET_LEN)]);
        io.clear();
        d.write_frame(&[RED, GREEN, BLUE]).unwrap();
        // GB3.
        let gb3 = packet("EC 40 84 00 03 FF 00 00 00 FF 00 00 00 FF", PACKET_LEN);
        assert_eq!(io.writes(), std::slice::from_ref(&gb3));
        assert_eq!(colours("EC 40 84 00 03", &[RED, GREEN, BLUE]), gb3);
        // Only changes; the start once.
        d.write_frame(&[RED, GREEN, BLUE]).unwrap();
        assert_eq!(io.writes().len(), 1);
        d.forget_shown();
        d.write_frame(&[RED, GREEN, BLUE]).unwrap();
        assert_eq!(io.writes(), [gb3.clone(), gb3]);
        assert!(d.write_frame(&[RED]).is_err());
        io.clear();

        // A stop: one last frame in black, once.
        d.stop().unwrap();
        assert_eq!(io.writes(), [colours("EC 40 84 00 03", &[Rgb::BLACK; 3])]);
        io.clear();
        d.stop().unwrap();
        assert!(io.writes().is_empty());
        // A frame after a stop starts it again.
        d.write_frame(&[BLUE; 3]).unwrap();
        assert_eq!(io.writes()[0], packet("EC 35 00 00 00 FF 00 00 01", PACKET_LEN));
        assert_eq!(io.writes().len(), 2);
    }

    #[test]
    fn a_stop_before_any_colour_sends_nothing() {
        let (mut d, io) = opened(3);
        d.start().unwrap();
        io.clear();
        d.stop().unwrap();
        assert!(io.writes().is_empty());
    }

    #[test]
    fn the_count_is_read_and_held_to_one_report() {
        for (count, fine) in [(0, false), (1, true), (3, true), (20, true), (21, false), (0xFF, false)] {
            let (d, io) = monitor(Some(table(count)), 0x1BA3);
            assert_eq!(d.is_ok(), fine, "{count}");
            // Nothing but the question went out.
            assert_eq!(io.writes(), [packet("EC B0", PACKET_LEN)], "{count}");
            if let Err(e) = d {
                assert!(e.to_string().contains(&format!("reports {count} LEDs")), "{e}");
            }
        }
        // 20 LEDs: one packet.
        let (mut d, io) = opened(20);
        d.start().unwrap();
        io.clear();
        let leds: Vec<Rgb> = (0..20).map(|i| Rgb::new(i, i + 1, i + 2)).collect();
        d.write_frame(&leds).unwrap();
        assert_eq!(io.writes(), [colours("EC 40 84 00 14", &leds)]);
        // The count is at byte 32, not at the motherboards' place before it.
        assert_eq!(opened(5).0.zones()[0].led_count, 5);
    }

    #[test]
    fn a_silent_or_strange_monitor_is_left_alone() {
        let (d, io) = monitor(None, 0x1BA3);
        assert!(d.is_err());
        assert_eq!(io.writes(), [packet("EC B0", PACKET_LEN), packet("EC B0", PACKET_LEN)]);
        // Another answer than EC 30 doesn't count.
        let (d, _) = monitor(Some(packet("EC 31 00 00 03", PACKET_LEN)), 0x1BA3);
        assert!(d.is_err());
        // What waited from before is dropped first.
        let mock = MockIo::new();
        mock.push_reply(table(9));
        let calls = Arc::new(Mutex::new(0));
        let seen = Arc::clone(&calls);
        let rule: Rule = Box::new(move |_| {
            *seen.lock().unwrap() += 1;
            vec![table(4)]
        });
        let d = AuraMonitor::open(Answering { mock, rule }, test_info(DRIVER), 0x1BA3).unwrap();
        assert_eq!((d.gate.leds, *calls.lock().unwrap()), (4, 1));
    }

    #[test]
    fn zones_and_kinds() {
        let (d, _) = monitor(Some(table(3)), XG27ACDNG);
        let z = &d.unwrap().zones[0];
        assert_eq!((z.name.as_str(), z.led_names.len()), ("Lights", 3));
        assert_eq!(z.led_names[0], "Logo left");
        // Another count: no names.
        let (d, _) = monitor(Some(table(4)), XG27ACDNG);
        assert!(d.unwrap().zones[0].led_names.is_empty());
        let (d, _) = monitor(Some(table(6)), LIGHT_BAR);
        assert_eq!(d.unwrap().zones[0].name, "Light bar");
        for e in SUPPORTED {
            let exact = (e.vid, e.usage_page, e.usage, e.collection, e.experimental);
            assert_eq!(exact, (0x0B05, Some(0xFF72), Some(0x00A1), None, true), "{}", e.name);
            assert_eq!(e.interface, Some(if e.pid == Some(LIGHT_BAR) { 2 } else { 1 }), "{}", e.name);
        }
        assert_eq!(SUPPORTED.len(), 7);
    }

    #[test]
    fn a_device_rule_cant_send_another_id_here() {
        let rule = super::super::tests::rule_like(0x1BA3);
        let (own, ruled) = (rule.known().unwrap(), rule.entry().unwrap());
        assert_eq!((own.driver, ruled.driver), (DRIVER, DRIVER));
        // Neither the entry of the monitor it is like nor the rule's own opens it, so
        // nothing is sent.
        assert!(as_itself(0x1234, 0x5678, own).is_err());
        assert!(as_itself(0x1234, 0x5678, &ruled).is_err());
        assert!(as_itself(VID, 0x18F3, own).is_err());
        assert!(as_itself(VID, LIGHT_BAR, own).is_err());
        for e in SUPPORTED {
            assert_eq!(as_itself(VID, e.pid.unwrap(), e), Ok(e.pid.unwrap()), "{}", e.name);
        }
    }

    #[test]
    fn nothing_else_can_be_sent() {
        let (mut d, io) = opened(3);
        io.clear();
        // Every command byte alone: only the count's question.
        for cmd in 0..=255u8 {
            let p: [u8; PACKET_LEN] = packet(&format!("EC {cmd:02X}"), PACKET_LEN).try_into().unwrap();
            assert_eq!(d.gate.check(&p).is_ok(), cmd == 0xB0, "{cmd:02X}");
        }
        for bad in [
            // Section 11: the stores and the other stored-setting messages.
            "EC 3F 55",
            "EC 3F AA",
            "EC 3E 52 53",
            // Built-in effects: any mode but FF, any other channel, the soft-off form.
            "EC 35 00 00 00 00 00 00 01",
            "EC 35 00 00 00 04 00 00 01",
            "EC 35 00 00 00 05 00 00 01",
            "EC 35 01 00 00 FF 00 00 01",
            "EC 35 00 00 01 FF 00 00 01",
            // The motherboards' direct-mode message, and other bytes after it.
            "EC 35 00 00 00 FF",
            "EC 35 00 00 00 FF 00 00 02",
            "EC 35 00 00 00 FF 00 00 01 01",
            // The motherboards' other messages.
            "EC 82",
            "EC 31 00",
            "EC B1",
            "EC 36 00",
            "EC 38 00",
            "EC 52 53 00 01",
            "EC B0 01",
            // Colours: another channel, no show bit, the high-start bit, another
            // start or count, something after them.
            "EC 40 80 00 03 FF 00 00 00 FF 00 00 00 FF",
            "EC 40 04 00 03 FF 00 00 00 FF 00 00 00 FF",
            "EC 40 94 00 03 FF 00 00 00 FF 00 00 00 FF",
            "EC 40 84 01 03 FF 00 00 00 FF 00 00 00 FF",
            "EC 40 84 00 02 FF 00 00 00 FF 00",
            "EC 40 84 00 04 FF 00 00 00 FF 00 00 00 FF",
            "EC 40 84 00 03 FF 00 00 00 FF 00 00 00 FF 01",
            // Another report id.
            "00 EC B0",
            "EE B0",
        ] {
            let p: [u8; PACKET_LEN] = packet(bad, PACKET_LEN).try_into().unwrap();
            assert!(d.send(&p).is_err(), "{bad}");
        }
        assert!(d.gate.check(&packet("EC B0", 64)).is_err());
        assert!(d.gate.check(&packet("EC B0", 66)).is_err());
        // No colours before the count is known.
        assert!(Gate::default().check(&packet("EC 40 84 00 00", PACKET_LEN)).is_err());
        assert!(io.writes().is_empty());
    }
}
