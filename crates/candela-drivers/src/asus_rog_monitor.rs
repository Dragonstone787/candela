//! ASUS ROG monitors: the lights on the back or the stand of the Strix and Swift
//! monitors with a USB link to the PC, live. Two families make one module: this file
//! drives the monitors that take one register write per HID feature report, [`aura`]
//! those that speak the Aura USB protocol of ASUS's motherboards.
//!
//! **Experimental.** Nobody has run it on a monitor yet. Built from parts A and B of
//! `docs/protocols/monitor-lighting.md` (section numbers in comments are its) and
//! Candela's own code alone.
//!
//! # The feature-report family (part A)
//!
//! Usage page FFA0, usage 01, on interface 0. Every message is feature report `03`, 8
//! bytes with the id: `03 02 A1 80 rr vv 00 00` writes `vv` to register `80rr` of the
//! monitor's lighting chip. Nothing is read. The product id picks one of two ways to
//! send a frame (section 4.A):
//!
//! - effect colours: on three models `20 ← 00` and `30 ← 00` first, then each LED's
//!   red, blue and green from register 10 (00 on the XG279Q), then `A0 ← 01` to show
//!   them;
//! - direct colours: `20 ← 01`, `30 ← 01` and `A0 ← 01`, then each LED's red, blue and
//!   green from register 00, with nothing after them.
//!
//! The quirks:
//!
//! - Colours go red, blue, green, as the ENE lighting chips take them.
//! - `0B05:186E` is driven the first way only, though one source drives it the other
//!   way (question 2): there is no fallback.
//! - Only the writes of [`Gate`] can go out: no save (`A0 ← AA`), no other register.
//! - No source knows how to hand the lights back, so when Candela stops, a monitor it
//!   lit gets one last frame in black (section 7.A).
//! - Whether the monitor follows USB while Aura Sync is off in its menu isn't known
//!   (question 1).

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo, classify};
use crate::laptop_usb::refused;
use crate::read_only::describe;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Rgb, ZoneInfo,
    ZoneLayout,
};
use hidapi::HidApi;

pub mod aura;

pub const DRIVER: &str = "asus_rog_monitor";

/// ASUS's vendor id, also that of its boards, keyboards and mice.
const VID: u16 = 0x0B05;

const fn monitor(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "ASUS",
        name,
        vid: VID,
        pid: Some(pid),
        interface: Some(0),
        usage_page: Some(0xFFA0),
        usage: Some(0x01),
        collection: None,
        experimental: true,
    }
}

/// Table 2.A.
pub const SUPPORTED: &[SupportedDevice] = &[
    monitor(0x198C, "ROG Strix XG27AQ"),
    monitor(0x19BB, "ROG Strix XG27AQM"),
    monitor(0x1919, "ROG Strix XG279Q"),
    monitor(0x1933, "ROG Strix XG27W"),
    monitor(0x1968, "ROG Strix XG32VC"),
    monitor(0x19B9, "ROG Swift PG32UQ"),
    // The two sources name this id differently.
    monitor(0x186E, "ROG Strix XG32VQ or Swift PG27UQ"),
    monitor(0x1931, "ROG Swift PG43UQ"),
    monitor(0x1AC5, "ROG Swift PG248QP"),
    monitor(0x1941, "ROG Swift PG32UQX"),
    monitor(0x18D4, "ROG Swift PG35VQ"),
];

/// At most so many frames a second: a frame is up to 18 control transfers (section 8).
pub(crate) const MAX_FPS: f32 = 20.0;

const REPORT_ID: u8 = 0x03;
const REPORT_LEN: usize = 8;
/// Every report starts so: the id, two fixed bytes and the register's high byte.
const HEAD: [u8; 4] = [REPORT_ID, 0x02, 0xA1, 0x80];
/// Direct mode on (01) or off (00).
const REG_MODE: u8 = 0x20;
/// Written beside [`REG_MODE`], with the same value; what it does isn't known.
const REG_BESIDE: u8 = 0x30;
const REG_APPLY: u8 = 0xA0;
/// The only value [`REG_APPLY`] gets: show. `AA` would save.
const APPLY: u8 = 0x01;
const BASE_EFFECT: u8 = 0x10;
const BASE_DIRECT: u8 = 0x00;

/// How a model takes a frame (section 4.A).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// Colours from register `base`, then show them; `lead`: `20 ← 00` and `30 ← 00`
    /// before them.
    Effect { base: u8, lead: bool },
    /// `20 ← 01`, `30 ← 01` and show, then the colours from register 00.
    Direct,
}

impl Way {
    fn base(self) -> u8 {
        match self {
            Way::Effect { base, .. } => base,
            Way::Direct => BASE_DIRECT,
        }
    }
}

/// How the monitor `pid` is driven and how many LEDs it has (table 2.A).
fn model(pid: u16) -> Option<(Way, usize)> {
    let effect = |base, lead| Way::Effect { base, lead };
    match pid {
        0x198C | 0x19BB | 0x1933 => Some((effect(BASE_EFFECT, false), 3)),
        0x1919 => Some((effect(BASE_DIRECT, false), 3)),
        0x1968 | 0x19B9 | 0x186E => Some((effect(BASE_EFFECT, true), 3)),
        0x1931 | 0x1AC5 => Some((Way::Direct, 1)),
        0x1941 | 0x18D4 => Some((Way::Direct, 5)),
        _ => None,
    }
}

/// How the device `vid:pid` that matched `entry` is driven: only as itself. A device
/// rule can't send another id here: its ids must be the entry's own, and the entry
/// one of [`SUPPORTED`]. Checked before the device is opened, so a stranger is sent
/// nothing.
fn as_itself(vid: u16, pid: u16, entry: &SupportedDevice) -> Result<(Way, usize), String> {
    model(pid)
        .filter(|_| vid == VID && entry.pid == Some(pid) && SUPPORTED.contains(entry))
        .ok_or_else(|| format!("{DRIVER}: opens each id only as itself"))
}

/// `register ← value`.
fn write(register: u8, value: u8) -> [u8; REPORT_LEN] {
    let mut r = [0u8; REPORT_LEN];
    r[..4].copy_from_slice(&HEAD);
    r[4] = register;
    r[5] = value;
    r
}

/// The writes of one frame, in order.
fn frame(way: Way, colors: &[Rgb]) -> Vec<[u8; REPORT_LEN]> {
    let mut out = Vec::with_capacity(3 + 3 * colors.len());
    match way {
        Way::Effect { lead: true, .. } => out.extend([write(REG_MODE, 0), write(REG_BESIDE, 0)]),
        Way::Effect { lead: false, .. } => {}
        Way::Direct => out.extend([write(REG_MODE, 1), write(REG_BESIDE, 1), write(REG_APPLY, APPLY)]),
    }
    let base = way.base();
    for (i, c) in colors.iter().enumerate() {
        let at = base + 3 * i as u8;
        out.extend([write(at, c.r), write(at + 1, c.b), write(at + 2, c.g)]);
    }
    if matches!(way, Way::Effect { .. }) {
        out.push(write(REG_APPLY, APPLY));
    }
    out
}

/// The allow-list: the writes of section 6 that one model's frames are made of.
#[derive(Clone, Copy, Debug)]
struct Gate {
    way: Way,
    leds: usize,
}

impl Gate {
    fn check(&self, r: &[u8]) -> Result<(), String> {
        if r.len() != REPORT_LEN || r[..4] != HEAD || r[6..] != [0, 0] {
            return Err(refused(r, "not a register write: 03 02 A1 80 rr vv 00 00"));
        }
        let (register, value) = (r[4], r[5]);
        let base = self.way.base();
        let colour = (base..base + 3 * self.leds as u8).contains(&register);
        let ok = colour
            || match (register, self.way) {
                (REG_APPLY, _) => value == APPLY,
                (REG_MODE | REG_BESIDE, Way::Effect { lead, .. }) => lead && value == 0,
                (REG_MODE | REG_BESIDE, Way::Direct) => value == 1,
                _ => false,
            };
        if ok {
            Ok(())
        } else {
            Err(refused(r, "not a register or value of this monitor's frames"))
        }
    }
}

/// What both families say about themselves.
pub(crate) fn capabilities() -> Capabilities {
    Capabilities::live(MAX_FPS)
        .with_note("Not tested on real monitors. Nothing is saved on the monitor.")
        .with_note("Connect its USB cable; turn on Aura Sync in its menu.")
        .with_note("Left off when Candela stops.")
}

/// The one zone of a monitor with `leds` LEDs in a row, LED 0 on the left (section 9),
/// with names for its LEDs where they are known.
pub(crate) fn zone(name: &str, leds: usize, names: &[&str]) -> ZoneInfo {
    let layout = if leds == 1 { ZoneLayout::Single } else { ZoneLayout::Linear };
    let mut z = ZoneInfo::new(name, leds, layout);
    if names.len() == leds {
        z.led_names = names.iter().map(|s| s.to_string()).collect();
    }
    z
}

struct FeatureMonitor<I> {
    io: I,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    gate: Gate,
    /// The last frame that went out whole.
    shown: Option<Vec<Rgb>>,
    /// Candela lit it since it started: a stop leaves it black.
    lit: bool,
}

impl<I: HidIo> FeatureMonitor<I> {
    fn new(io: I, info: DeviceInfo, way: Way, leds: usize) -> Self {
        // The PG32UQX and PG35VQ: four LEDs, then the logo (section 9).
        let names: &[&str] = if leds == 5 { &["1", "2", "3", "4", "Logo"] } else { &[] };
        Self {
            io,
            info,
            zones: vec![zone("Lights", leds, names)],
            gate: Gate { way, leds },
            shown: None,
            lit: false,
        }
    }

    /// The only write: a report of the allow-list.
    fn send(&mut self, r: &[u8; REPORT_LEN]) -> DeviceResult<()> {
        if let Err(why) = self.gate.check(r) {
            tracing::error!("{}: {why}", self.info.name);
            return Err(DeviceError::Protocol(why));
        }
        self.io.send_feature_report(r).map_err(classify)
    }

    fn show(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        self.shown = None;
        self.lit = true;
        for r in frame(self.gate.way, colors) {
            self.send(&r)?;
        }
        self.shown = Some(colors.to_vec());
        Ok(())
    }
}

impl<I: HidIo> Device for FeatureMonitor<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        capabilities()
    }

    /// Nothing to send: every frame carries what the monitor needs (section 7.A).
    fn start(&mut self) -> DeviceResult<()> {
        self.forget_shown();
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
        if self.shown.as_deref() == Some(colors) {
            return Ok(());
        }
        self.show(colors)
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    /// One last frame in black, as one source does at its exit (section 7.A), if
    /// Candela lit the monitor at all.
    fn stop(&mut self) -> DeviceResult<()> {
        self.forget_shown();
        if !self.lit {
            return Ok(());
        }
        let black = vec![Rgb::BLACK; self.gate.leds];
        self.show(&black)?;
        self.lit = false;
        Ok(())
    }
}

pub fn open(
    api: &HidApi,
    found: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let (way, leds) = as_itself(found.vendor_id(), found.product_id(), entry)?;
    let io = hid_util::open_device(api, found)?;
    let id = hid_util::device_id(DRIVER, found);
    let info = describe(found, id, ("ASUS", entry.name), DeviceKind::Display, DRIVER);
    Ok(Box::new(FeatureMonitor::new(io, info, way, leds)))
}

/// Against the golden packets of section 13, the forbidden list of section 11 and the
/// other ASUS drivers' tables.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use crate::read_only::testing::{packet, test_info};
    use crate::rules::DeviceRule;

    const RED: Rgb = Rgb::new(0xFF, 0, 0);
    const GREEN: Rgb = Rgb::new(0, 0xFF, 0);
    const BLUE: Rgb = Rgb::new(0, 0, 0xFF);

    fn opened(pid: u16) -> (FeatureMonitor<MockIo>, MockIo) {
        let (way, leds) = model(pid).unwrap();
        let io = MockIo::new();
        (FeatureMonitor::new(io.clone(), test_info(DRIVER), way, leds), io)
    }

    /// Feature reports from hex lines, one per line.
    fn reports(lines: &str) -> Vec<Vec<u8>> {
        lines.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| packet(l, REPORT_LEN)).collect()
    }

    const GA1: &str = "
        03 02 A1 80 10 FF 00 00
        03 02 A1 80 11 00 00 00
        03 02 A1 80 12 00 00 00
        03 02 A1 80 13 00 00 00
        03 02 A1 80 14 00 00 00
        03 02 A1 80 15 FF 00 00
        03 02 A1 80 16 00 00 00
        03 02 A1 80 17 FF 00 00
        03 02 A1 80 18 00 00 00
        03 02 A1 80 A0 01 00 00";

    #[test]
    fn frames_match_the_golden_packets() {
        // GA1: the XG27AQ, effect colours from register 10.
        let (mut d, io) = opened(0x198C);
        d.start().unwrap();
        assert!(io.features().is_empty() && io.writes().is_empty());
        d.write_frame(&[RED, GREEN, BLUE]).unwrap();
        assert_eq!(io.features(), reports(GA1));

        // GA2: the PG32UQ, two writes first.
        let (mut d, io) = opened(0x19B9);
        d.write_frame(&[RED, GREEN, BLUE]).unwrap();
        let mut ga2 = reports("03 02 A1 80 20 00 00 00\n03 02 A1 80 30 00 00 00");
        ga2.extend(reports(GA1));
        assert_eq!(io.features(), ga2);
        // 0B05:186E only that way, and the XG32VC too.
        for pid in [0x186E, 0x1968] {
            let (mut d, io) = opened(pid);
            d.write_frame(&[RED, GREEN, BLUE]).unwrap();
            assert_eq!(io.features(), ga2, "{pid:04X}");
        }

        // GA3: the XG279Q, from register 00.
        let (mut d, io) = opened(0x1919);
        d.write_frame(&[RED, GREEN, BLUE]).unwrap();
        let ga3: Vec<Vec<u8>> = reports(GA1)
            .into_iter()
            .map(|mut r| {
                if r[4] != REG_APPLY {
                    r[4] -= 0x10;
                }
                r
            })
            .collect();
        assert_eq!(ga3[0], packet("03 02 A1 80 00 FF", REPORT_LEN));
        assert_eq!(io.features(), ga3);

        // GA4: the PG43UQ, direct colours.
        let (mut d, io) = opened(0x1931);
        d.write_frame(&[Rgb::new(0x20, 0x40, 0x60)]).unwrap();
        let ga4 = "
            03 02 A1 80 20 01 00 00
            03 02 A1 80 30 01 00 00
            03 02 A1 80 A0 01 00 00
            03 02 A1 80 00 20 00 00
            03 02 A1 80 01 60 00 00
            03 02 A1 80 02 40 00 00";
        assert_eq!(io.features(), reports(ga4));
        // Feature reports only: nothing goes out as an output report.
        assert!(io.writes().is_empty());
    }

    #[test]
    fn the_five_led_models_end_with_the_logo() {
        let (mut d, io) = opened(0x1941);
        assert_eq!(d.zones()[0].led_names, ["1", "2", "3", "4", "Logo"]);
        let colours: Vec<Rgb> = (1..=5).map(|i| Rgb::new(i, 0x10 * i, 0x20 + i)).collect();
        d.write_frame(&colours).unwrap();
        let sent = io.features();
        // Mode, register 30 and show, then 5 × red, blue, green: 18 writes.
        assert_eq!(sent.len(), 18);
        assert_eq!(sent[15..], reports("03 02 A1 80 0C 05 00 00\n03 02 A1 80 0D 25 00 00\n03 02 A1 80 0E 50 00 00"));
        assert_eq!(opened(0x1AC5).0.zones()[0].layout, ZoneLayout::Single);
        assert_eq!(opened(0x198C).0.zones()[0].layout, ZoneLayout::Linear);
    }

    #[test]
    fn only_changes_go_out_and_a_stop_leaves_it_black() {
        let (mut d, io) = opened(0x198C);
        // Never lit: a stop sends nothing.
        d.stop().unwrap();
        assert!(io.features().is_empty());

        d.start().unwrap();
        d.write_frame(&[RED, GREEN, BLUE]).unwrap();
        d.write_frame(&[RED, GREEN, BLUE]).unwrap();
        assert_eq!(io.features().len(), 10);
        d.forget_shown();
        d.write_frame(&[RED, GREEN, BLUE]).unwrap();
        assert_eq!(io.features().len(), 20);
        assert!(d.write_frame(&[RED]).is_err());
        io.clear();

        d.stop().unwrap();
        let black: Vec<Vec<u8>> = reports(GA1)
            .into_iter()
            .map(|mut r| {
                if r[4] != REG_APPLY {
                    r[5] = 0;
                }
                r
            })
            .collect();
        assert_eq!(io.features(), black);
        // Once only.
        io.clear();
        d.stop().unwrap();
        assert!(io.features().is_empty());
    }

    #[test]
    fn a_failed_write_is_sent_again() {
        let (mut d, io) = opened(0x198C);
        io.fail_features(&[false, false, true]);
        assert!(d.write_frame(&[RED, GREEN, BLUE]).is_err());
        io.clear();
        d.write_frame(&[RED, GREEN, BLUE]).unwrap();
        assert_eq!(io.features(), reports(GA1));
    }

    #[test]
    fn nothing_else_can_be_sent() {
        for e in SUPPORTED {
            let (mut d, io) = opened(e.pid.unwrap());
            let gate = d.gate;
            let base = match gate.way {
                Way::Effect { base, .. } => base,
                Way::Direct => 0x00,
            };
            let colours = base..base + 3 * gate.leds as u8;
            // Every register and value: only the model's own go through.
            for register in 0..=255u8 {
                for value in 0..=255u8 {
                    let fine = colours.contains(&register)
                        || (register == REG_APPLY && value == APPLY)
                        || ([REG_MODE, REG_BESIDE].contains(&register)
                            && match gate.way {
                                Way::Effect { lead, .. } => lead && value == 0,
                                Way::Direct => value == 1,
                            });
                    assert_eq!(gate.check(&write(register, value)).is_ok(), fine, "{} {register:02X} {value:02X}", e.name);
                }
            }
            // Section 11: the save, and any other shape of report.
            for bad in [
                "03 02 A1 80 A0 AA 00 00",
                "03 02 A1 80 A0 00 00 00",
                "03 02 A1 80 21 01 00 00",
                "03 02 A1 80 22 05 00 00",
                "03 02 A1 81 10 FF 00 00",
                "03 02 A1 80 10 FF 00 01",
                "03 02 A2 80 10 FF 00 00",
                "03 03 A1 80 10 FF 00 00",
                "02 02 A1 80 10 FF 00 00",
                "00 03 02 A1 80 10 FF 00",
            ] {
                let r: [u8; REPORT_LEN] = packet(bad, REPORT_LEN).try_into().unwrap();
                assert!(d.send(&r).is_err(), "{bad}");
            }
            assert!(gate.check(&packet("03 02 A1 80 10 FF", 9)).is_err());
            assert!(gate.check(&packet("03 02 A1 80 10", 7)).is_err());
            assert!(io.features().is_empty() && io.writes().is_empty());
        }
    }

    #[test]
    fn every_monitor_has_its_way_and_the_table_matches_section_2() {
        for e in SUPPORTED {
            assert!(model(e.pid.unwrap()).is_some(), "{}", e.name);
            let exact = (e.vid, e.interface, e.usage_page, e.usage, e.collection);
            assert_eq!(exact, (0x0B05, Some(0), Some(0xFFA0), Some(0x01), None), "{}", e.name);
            assert!(e.experimental);
        }
        assert_eq!(SUPPORTED.len(), 11);
        assert!(model(0x18F3).is_none());
        let three = SUPPORTED.iter().filter(|e| model(e.pid.unwrap()).unwrap().1 == 3).count();
        assert_eq!(three, 7);
    }

    /// A device rule "like" one of the monitors, for the ids `1234:5678`.
    pub(super) fn rule_like(pid: u16) -> DeviceRule {
        let json = serde_json::json!({
            "id": "test.not-a-monitor", "name": "Not a monitor",
            "usb": { "vid": "1234", "pid": "5678" }, "like": { "vid": "0b05", "pid": format!("{pid:04x}") }
        });
        DeviceRule::parse(&json.to_string()).unwrap()
    }

    #[test]
    fn a_device_rule_cant_send_another_id_here() {
        let rule = rule_like(0x198C);
        let (own, ruled) = (rule.known().unwrap(), rule.entry().unwrap());
        assert_eq!((own.driver, ruled.driver), (DRIVER, DRIVER));
        // Detection opens the rule's device with the entry of the monitor it is like,
        // and lists it with the rule's own entry: neither opens it, so nothing is sent.
        assert!(as_itself(0x1234, 0x5678, own).is_err());
        assert!(as_itself(0x1234, 0x5678, &ruled).is_err());
        // Nor an ASUS board, or another monitor, matched as this one.
        assert!(as_itself(VID, 0x18F3, own).is_err());
        assert!(as_itself(VID, 0x19BB, own).is_err());
        assert_eq!(as_itself(VID, 0x198C, own), Ok((Way::Effect { base: BASE_EFFECT, lead: false }, 3)));
        for e in SUPPORTED {
            assert!(as_itself(VID, e.pid.unwrap(), e).is_ok(), "{}", e.name);
        }
    }

    /// `0B05` is also the vendor of the motherboards, keyboards, mice and coolers that
    /// Candela drives: no other ASUS driver takes one of the monitors' ids, and the
    /// monitors' drivers take none of theirs.
    #[test]
    fn no_other_asus_driver_takes_a_monitor() {
        let monitors: Vec<&SupportedDevice> = SUPPORTED.iter().chain(aura::SUPPORTED).collect();
        let others: Vec<&SupportedDevice> = crate::supported_devices()
            .into_iter()
            .filter(|e| e.vid == 0x0B05 && e.driver != DRIVER && e.driver != aura::DRIVER)
            .collect();
        assert!(others.len() > 20, "the other ASUS drivers' tables are there");
        for m in &monitors {
            assert_eq!(m.vid, 0x0B05);
            for o in &others {
                assert!(o.pid.is_some_and(|p| Some(p) != m.pid), "{} {} and {} {}", o.driver, o.name, m.driver, m.name);
            }
            // Every entry with its driver.
            let listed = crate::supported_devices().into_iter().filter(|e| e.pid == m.pid && e.vid == 0x0B05).count();
            assert_eq!(listed, 1, "{}", m.name);
        }
        // Each id once among the monitors.
        for (i, m) in monitors.iter().enumerate() {
            assert!(monitors[..i].iter().all(|o| o.pid != m.pid), "{}", m.name);
        }
        // The motherboards' Aura controllers are the motherboard driver's alone.
        for e in crate::asus_aura_usb::SUPPORTED {
            assert!(!monitors.iter().any(|m| m.pid == e.pid));
        }
    }
}
