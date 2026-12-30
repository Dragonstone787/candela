//! Jabra's Link 380 and Link 390 dongles, and two Jabra headsets on their own cable:
//! the headset's battery and name. Readings only.
//!
//! **Experimental.** Nobody has run it on a device yet. Built from the written
//! description in [`docs/protocols/jabra.md`](../../../docs/protocols/jabra.md) and
//! Candela's own code alone; section numbers in comments are that description's.
//!
//! The protocol in short: HID report 05 of 64 bytes each way, with who it is for, who
//! sent it, a counter the answer repeats, and a group and an item. Candela knows two
//! questions, the battery and the name.
//!
//! The quirks:
//!
//! - **Nothing can be set.** [`Ask::message`] is the only place a message is made, and
//!   it only makes those two reads: no own voice, no busy lamp, no loudness limit.
//! - Only the maker's collection is opened. The ones with the telephone buttons and the
//!   volume belong to the system: calls and mute stay as they are.
//! - A dongle works with any Jabra headset, so the device keeps the dongle's name and
//!   the headset's own name stands beside the battery. It is read again whenever the
//!   headset comes back: it may be another one.
//! - A headset that is off gives a refusal or nothing at all. Neither is an error: it
//!   shows as not connected and is asked again a minute later.

use crate::hid_util::{self, HidIo};
use crate::read_only::{ReadOnly, Source, answer, describe, drain};
use crate::{Opened, SupportedDevice};
use candela_core::device::Battery;
use candela_core::{Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, SensorReading};
use hidapi::HidApi;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "jabra_link";
const VENDOR: &str = "Jabra";
const VID: u16 = 0x0B0E;

const REPORT_ID: u8 = 5;
/// The bytes of a report with its id.
const REPORT: usize = 64;
/// The headset behind a dongle, and one on its cable (section 2).
const BEHIND_DONGLE: u8 = 0x04;
const ON_CABLE: u8 = 0x08;
/// A read without data: the only kind of message Candela sends (section 4).
const READ: u8 = 0x46;
const REFUSED: u8 = 0xFE;

/// Section 7: once a minute at the most.
const EVERY: Duration = Duration::from_secs(60);
/// How long an answer may take in all (section 8).
const ANSWER: Duration = Duration::from_secs(5);
/// How long one look for it lasts: a headset that is off doesn't hold up a pause.
const LOOK: Duration = Duration::from_millis(250);
/// Other reports skipped for one answer (section 5).
const SKIP: u32 = 16;

const fn entry(pid: u16, name: &'static str, usage: u16) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        interface: Some(3),
        usage_page: Some(0xFF00),
        usage: Some(usage),
        collection: None,
        experimental: true,
    }
}

/// Section 2.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0x24C7, "Link 380", 1),
    entry(0x24C8, "Link 380", 1),
    entry(0x24C9, "Link 380", 1),
    entry(0x24CA, "Link 380", 1),
    entry(0x2E50, "Link 390", 5),
    entry(0x2E51, "Link 390", 5),
    entry(0x2E56, "Link 390", 5),
    entry(0x2E57, "Link 390", 5),
    entry(0x2517, "Evolve2 65 Flex", 1),
    entry(0x2518, "Evolve2 65 Flex", 1),
    entry(0x2519, "Evolve2 65 Flex", 1),
    entry(0x2546, "Evolve3 75", 5),
    entry(0x2547, "Evolve3 75", 5),
    entry(0x2548, "Evolve3 75", 5),
];

/// Where the headset is: `None` for an id that isn't in the table.
fn address(pid: u16) -> Option<u8> {
    match pid {
        0x24C7..=0x24CA | 0x2E50 | 0x2E51 | 0x2E56 | 0x2E57 => Some(BEHIND_DONGLE),
        0x2517..=0x2519 | 0x2546..=0x2548 => Some(ON_CABLE),
        _ => None,
    }
}

/// Everything Candela asks (section 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Battery,
    Name,
}

impl Ask {
    fn item(self) -> [u8; 2] {
        match self {
            Ask::Battery => [0x12, 0x02],
            Ask::Name => [0x02, 0x00],
        }
    }

    /// The one place a message is made.
    fn message(self, to: u8, counter: u8) -> [u8; REPORT] {
        let [group, item] = self.item();
        let mut m = [0u8; REPORT];
        m[..7].copy_from_slice(&[REPORT_ID, to, 0, counter, READ, group, item]);
        m
    }
}

/// What came back for a question.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Reply {
    Data(Vec<u8>),
    /// The reason in a refusal (section 5).
    Refused(u8),
}

/// The answer to `ask` in a report. `None`: something else, an event or an answer to
/// another program.
fn reply(r: &[u8], ask: Ask, from: u8, counter: u8) -> Option<Reply> {
    if r.len() < 7 || r[..4] != [REPORT_ID, 0, from, counter] || r[4] >> 6 != 3 {
        return None;
    }
    if r[5] == REFUSED {
        return Some(Reply::Refused(r[6]));
    }
    if r[5..7] != ask.item() {
        return None;
    }
    // The length counts from offset 1.
    let end = 1 + usize::from(r[4] & 0x3F);
    r.get(7..end).map(|d| Reply::Data(d.to_vec()))
}

/// The level, or none when the headset names more than 100 %: that means it doesn't
/// know (section 14, question 3).
fn battery(data: &[u8]) -> Option<Battery> {
    let [flags, percent, ..] = *data else {
        return None;
    };
    (percent <= 100).then_some(Battery {
        percent,
        charging: flags & 1 != 0,
    })
}

/// The headset's name, with or without its length in front (section 10).
fn name(data: &[u8]) -> Option<String> {
    let text = match data {
        [len, rest @ ..] if usize::from(*len) == rest.len() => rest,
        all => all,
    };
    let text = text.split(|b| *b == 0).next().unwrap_or_default();
    let name: String = String::from_utf8_lossy(text)
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// A question that waits for its answer.
#[derive(Clone, Copy, Debug)]
struct Pending {
    ask: Ask,
    counter: u8,
    until: Instant,
    skipped: u32,
}

struct Headset<I> {
    io: I,
    info: DeviceInfo,
    address: u8,
    counter: u8,
    pending: Option<Pending>,
    /// When the next round starts; `None`: now.
    due: Option<Instant>,
    /// `None`: not asked yet since the headset came; `Some(None)`: it has none to tell.
    name: Option<Option<String>>,
    battery: Option<Battery>,
    connected: bool,
    /// It refused the battery for good: not asked until the device is opened again.
    refused: bool,
}

impl<I: HidIo> Headset<I> {
    fn new(io: I, address: u8, info: DeviceInfo) -> Self {
        Self {
            io,
            info,
            address,
            counter: 0,
            pending: None,
            due: None,
            name: None,
            battery: None,
            connected: false,
            refused: false,
        }
    }

    fn ask(&mut self, ask: Ask) -> DeviceResult<()> {
        // An answer that came late isn't this question's; the counter says so too.
        drain(&mut self.io)?;
        let counter = self.counter;
        self.counter = self.counter.wrapping_add(1);
        self.io.write(&ask.message(self.address, counter))?;
        self.pending = Some(Pending {
            ask,
            counter,
            until: Instant::now() + ANSWER,
            skipped: 0,
        });
        Ok(())
    }

    /// Looks for the answer. `Ok(None)`: it may still come; `Ok(Some(None))`: it
    /// didn't.
    fn look(&mut self, p: &mut Pending) -> DeviceResult<Option<Option<Reply>>> {
        let left = p.until.saturating_duration_since(Instant::now());
        let from = self.address;
        let found = answer(&mut self.io, left.min(LOOK), |r| {
            let found = reply(r, p.ask, from, p.counter);
            if found.is_none() {
                p.skipped += 1;
            }
            (found.is_some() || p.skipped > SKIP).then_some(found)
        });
        match found {
            Ok(r) => Ok(Some(r)),
            Err(DeviceError::Timeout) if Instant::now() < p.until => Ok(None),
            Err(DeviceError::Timeout) => Ok(Some(None)),
            Err(e) => Err(e),
        }
    }

    fn gone(&mut self) {
        self.connected = false;
        self.battery = None;
        // The next one may be another headset.
        self.name = None;
    }

    /// Takes the answer in. Whether the battery is asked next.
    fn take(&mut self, ask: Ask, reply: Option<Reply>) -> bool {
        match (ask, reply) {
            // Off, out of reach, or nothing at this address.
            (_, None | Some(Reply::Refused(0xF3..=0xF5))) => {
                self.gone();
                false
            }
            (Ask::Name, Some(Reply::Data(d))) => {
                self.name = Some(name(&d));
                true
            }
            (Ask::Name, Some(Reply::Refused(_))) => {
                self.name = Some(None);
                true
            }
            (Ask::Battery, Some(Reply::Data(d))) => {
                self.battery = battery(&d);
                self.connected = true;
                false
            }
            (Ask::Battery, Some(Reply::Refused(why))) => {
                tracing::debug!("{}: no battery, reason {why:02X}", self.info.name);
                self.battery = None;
                self.connected = true;
                self.refused = true;
                false
            }
        }
    }
}

impl<I: HidIo> Source for Headset<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn notes(&self) -> Vec<String> {
        let mut out = vec!["Untested. Candela only reads the battery and the name.".to_string()];
        if let Some(Some(name)) = &self.name {
            out.push(format!("Headset: {name}"));
        }
        if self.refused {
            out.push("The headset doesn't tell its battery.".into());
        } else if !self.connected {
            out.push("Headset not connected.".into());
        }
        out
    }

    fn wake(&mut self) -> DeviceResult<()> {
        self.gone();
        self.pending = None;
        self.due = None;
        Ok(())
    }

    fn read(&mut self) -> DeviceResult<()> {
        if self.pending.is_none() {
            if self.refused || self.due.is_some_and(|t| Instant::now() < t) {
                // Events wait here too; nobody needs them.
                return drain(&mut self.io);
            }
            self.due = Some(Instant::now() + EVERY);
            self.ask(if self.name.is_none() {
                Ask::Name
            } else {
                Ask::Battery
            })?;
        }
        while let Some(mut p) = self.pending.take() {
            match self.look(&mut p)? {
                None => {
                    self.pending = Some(p);
                    break;
                }
                Some(reply) => {
                    if self.take(p.ask, reply) {
                        self.ask(Ask::Battery)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn sensors(&self) -> Vec<SensorReading> {
        Vec::new()
    }

    fn battery(&self) -> Option<Battery> {
        self.battery
    }
}

/// Opens the maker's collection of a dongle or a headset.
pub fn open(api: &HidApi, found: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (open_device(api, found, entry), Vec::new())
}

fn open_device(
    api: &HidApi,
    found: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let address = address(found.product_id())
        .filter(|_| found.vendor_id() == VID && entry.pid == Some(found.product_id()))
        .ok_or_else(|| format!("{DRIVER}: opens each id only as itself"))?;
    let io = hid_util::open_device(api, found)?;
    let mut info = describe(
        found,
        hid_util::device_id(DRIVER, found),
        (VENDOR, entry.name),
        DeviceKind::Headset,
        DRIVER,
    );
    // Section 10: serial numbers aren't shown.
    info.serial = None;
    Ok(Box::new(ReadOnly::new(Headset::new(io, address, info))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Interface;
    use crate::hid_util::MockIo;
    use crate::read_only::testing::{Answering, packet, test_info};

    fn p(hex: &str) -> Vec<u8> {
        packet(hex, REPORT)
    }

    type Rule = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;

    const NAME: &str = "05 00 04 00 CC 02 00 05 41 42 43 44 45";

    /// A headset that answers with these packets, the counter filled in.
    fn headset(battery: &'static str, name: &'static str) -> Headset<Answering<Rule>> {
        let rule: Rule = Box::new(move |m: &[u8]| {
            let hex = if m[5] == 0x12 { battery } else { name };
            if hex.is_empty() {
                return Vec::new();
            }
            let mut r = p(hex);
            r[3] = m[3];
            // An event and another program's answer come first.
            let mut other = r.clone();
            other[3] = m[3].wrapping_add(9);
            vec![p("05 00 04 00 0A 12 02 00 11 00 00"), other, r]
        });
        let io = Answering {
            mock: MockIo::new(),
            rule,
        };
        Headset::new(io, BEHIND_DONGLE, test_info(DRIVER))
    }

    #[test]
    fn messages_match_the_golden_packets() {
        for (got, hex) in [
            (Ask::Battery.message(4, 0), "05 04 00 00 46 12 02"),
            (Ask::Battery.message(8, 3), "05 08 00 03 46 12 02"),
            (Ask::Name.message(4, 4), "05 04 00 04 46 02 00"),
        ] {
            assert_eq!(got.to_vec(), p(hex));
        }
    }

    #[test]
    fn answers_match_the_golden_packets() {
        let read = |hex: &str, ask, counter| reply(&p(hex), ask, 4, counter);
        let level = |hex: &str, counter| match read(hex, Ask::Battery, counter) {
            Some(Reply::Data(d)) => battery(&d).map(|b| (b.percent, b.charging)),
            other => panic!("{other:?}"),
        };
        let golden = "05 00 04 00 CA 12 02 00 55 0F A0";
        assert_eq!(level(golden, 0), Some((85, false)));
        let charging = "05 00 04 01 CA 12 02 01 64 10 68";
        assert_eq!(level(charging, 1), Some((100, true)));
        // Above 100 is "unknown", not full: no level at all (it was clipped to 100
        // before the other-software check).
        let over = "05 00 04 01 CA 12 02 00 FF 10 68";
        assert_eq!(level(over, 1), None);
        assert_eq!(level("05 00 04 01 CA 12 02 01 65 10 68", 1), None);
        assert_eq!(
            read("05 00 04 02 C6 FE F3", Ask::Battery, 2),
            Some(Reply::Refused(0xF3))
        );
        let named = "05 00 04 04 CC 02 00 05 41 42 43 44 45";
        let Some(Reply::Data(d)) = read(named, Ask::Name, 4) else {
            panic!("no name");
        };
        assert_eq!(name(&d).as_deref(), Some("ABCDE"));
        assert_eq!(name(b"ABCDE").as_deref(), Some("ABCDE"));
        assert_eq!((name(b""), name(b"\0")), (None, None));
        // Another counter, sender, kind, item or report, and a length past the end.
        for hex in [
            "05 00 04 01 CA 12 02 00 55",
            "05 00 01 00 CA 12 02 00 55",
            "05 00 04 00 0A 12 02 00 55",
            "05 00 04 00 CA 12 03 00 55",
            "06 00 04 00 CA 12 02 00 55",
        ] {
            assert_eq!(read(hex, Ask::Battery, 0), None, "{hex}");
        }
        assert_eq!(reply(&p(NAME)[..9], Ask::Name, 4, 0), None);
    }

    /// Section 11: whatever is asked, of whom and with which counter.
    #[test]
    fn only_the_two_reads_can_go_out() {
        for ask in [Ask::Battery, Ask::Name] {
            for to in SUPPORTED.iter().map(|d| address(d.pid.unwrap()).unwrap()) {
                for counter in 0..=255 {
                    let m = ask.message(to, counter);
                    assert_eq!(m[4], 0x46);
                    assert!([[0x12, 0x02], [0x02, 0x00]].contains(&[m[5], m[6]]));
                    assert!(m[1] == 4 || m[1] == 8);
                    assert!(m[0] == 5 && m[2] == 0 && m[7..].iter().all(|b| *b == 0));
                }
            }
        }
    }

    #[test]
    fn a_level_above_100_shows_no_level() {
        let mut h = headset("05 00 04 00 CA 12 02 00 FF 0F A0", NAME);
        h.read().unwrap();
        assert_eq!(h.battery(), None);
        // The headset is there all the same.
        assert_eq!(h.notes()[1..], ["Headset: ABCDE"]);
    }

    #[test]
    fn name_and_battery_are_read_once_a_minute() {
        let mut h = headset("05 00 04 00 CA 12 02 01 55 0F A0", NAME);
        h.read().unwrap();
        let level = h.battery().map(|b| (b.percent, b.charging));
        assert_eq!(level, Some((85, true)));
        assert_eq!(h.notes()[1..], ["Headset: ABCDE"]);
        let first = [p("05 04 00 00 46 02 00"), p("05 04 00 01 46 12 02")];
        assert_eq!(h.io.mock.writes(), first);
        // Nothing before the minute is over.
        h.read().unwrap();
        assert_eq!(h.io.mock.writes().len(), 2);
        h.due = None;
        h.read().unwrap();
        assert_eq!(h.io.mock.writes()[2..], [p("05 04 00 02 46 12 02")]);
        // After a sleep it may be another headset.
        h.wake().unwrap();
        assert_eq!(h.battery(), None);
        h.read().unwrap();
        assert_eq!(h.io.mock.writes()[3], p("05 04 00 03 46 02 00"));
    }

    #[test]
    fn a_headset_that_is_off_is_not_an_error() {
        let mut h = headset("05 00 04 00 C6 FE F3", NAME);
        h.read().unwrap();
        assert_eq!((h.battery(), h.connected), (None, false));
        assert_eq!(h.notes()[1..], ["Headset not connected."]);
        assert!(h.name.is_none(), "read again when it is back");
        // No answer at all: it waits without holding the device up, then gives in.
        let mut h = headset("", "");
        h.read().unwrap();
        h.pending.as_mut().expect("still waiting").until = Instant::now();
        h.read().unwrap();
        assert!(h.pending.is_none() && !h.connected);
        assert_eq!(h.io.mock.writes().len(), 1);
    }

    #[test]
    fn a_headset_that_refuses_is_not_asked_again() {
        let mut h = headset("05 00 04 00 C6 FE F6", "05 00 04 00 C6 FE FF");
        h.read().unwrap();
        assert_eq!(h.name, Some(None));
        assert_eq!(h.notes()[1..], ["The headset doesn't tell its battery."]);
        h.due = None;
        h.read().unwrap();
        assert_eq!(h.io.mock.writes().len(), 2);
    }

    #[test]
    fn a_flood_of_other_reports_ends_the_wait() {
        let mut h = headset("", "");
        h.ask(Ask::Name).unwrap();
        for _ in 0..=SKIP {
            h.io.mock.push_reply(p("05 00 04 00 0A 13 01"));
        }
        h.read().unwrap();
        assert!(h.pending.is_none());
    }

    #[test]
    fn only_the_makers_collection_is_opened() {
        for d in SUPPORTED {
            let part = |number, page, usage| {
                let i = Interface {
                    vid: VID,
                    pid: d.pid.unwrap(),
                    number,
                    usage_page: page,
                    usage,
                    collection: None,
                };
                crate::Matcher::new(&[]).find(&i).map(|m| m.entry.driver)
            };
            let usage = d.usage.unwrap();
            assert_eq!(part(3, 0xFF00, usage), Some(DRIVER));
            // Telephony, volume, and the other line's usage.
            assert_eq!(part(3, 0x0B, 5), None);
            assert_eq!(part(3, 0x0C, 1), None);
            assert_eq!(part(3, 0xFF00, 6 - usage), None);
            assert_eq!(part(0, 0xFF00, usage), None);
        }
        assert_eq!(address(0x24CB), None);
    }
}
