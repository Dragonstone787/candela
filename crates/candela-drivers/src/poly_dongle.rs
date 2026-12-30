//! The Poly BT700 and Plantronics BT600 dongles: the battery of the headset behind them.
//! Readings only.
//!
//! **Experimental.** Nobody has run it on a device yet. Built from the written
//! description in [`docs/protocols/poly.md`](../../../docs/protocols/poly.md) and
//! Candela's own code alone; section numbers in comments are that description's.
//!
//! The protocol in short: HID output report 07, answered by input report 07 of 63 bytes.
//! The dongle and the headset are greeted once, then the battery is asked for.
//!
//! The quirks:
//!
//! - **Nothing can be set.** [`Ask::message`] is the only place a message is made: two
//!   greetings and one read. Beside them only the BT600's opening report goes out,
//!   which a BT700 can't get ([`Model::opening`]).
//! - Only the maker's collection is opened. The telephone buttons belong to the system:
//!   calls and mute stay as they are.
//! - Every report to a BT700 has 504 bytes; it refuses a shorter one.
//! - There is no error message: a headset that is off says nothing. It shows as not
//!   connected and is greeted again a minute later. A dongle that says nothing itself
//!   is opened afresh.
//! - The battery comes in steps, so the value moves in tens on some headsets.

use crate::hid_util::{self, HidIo};
use crate::read_only::{ReadOnly, Source, answer, describe, drain};
use crate::{Opened, SupportedDevice};
use candela_core::device::Battery;
use candela_core::{Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, SensorReading};
use hidapi::HidApi;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "poly_dongle";
const VID: u16 = 0x047F;

/// Section 8: once a minute at the most.
const EVERY: Duration = Duration::from_secs(60);
/// How long an answer may take in all.
const ANSWER: Duration = Duration::from_secs(5);
/// How long one look for it lasts: a headset that is off doesn't hold up a pause.
const LOOK: Duration = Duration::from_millis(250);
/// Other reports skipped for one answer (section 7).
const SKIP: u32 = 64;
/// Greetings the dongle itself may leave unanswered before it is opened afresh.
const GIVE_UP: u32 = 3;

const fn entry(pid: u16, vendor: &'static str, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor,
        name,
        vid: VID,
        pid: Some(pid),
        interface: Some(3),
        usage_page: Some(0xFFA2),
        usage: Some(3),
        collection: None,
        experimental: true,
    }
}

/// Section 2.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0x02E6, "Poly", "BT700"),
    entry(0x02EE, "Plantronics", "BT600"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Model {
    Bt700,
    Bt600,
}

impl Model {
    fn of(pid: u16) -> Option<Self> {
        match pid {
            0x02E6 => Some(Model::Bt700),
            0x02EE => Some(Model::Bt600),
            _ => None,
        }
    }

    /// The bytes of an output report with its id.
    fn report(self) -> usize {
        match self {
            Model::Bt700 => 504,
            Model::Bt600 => 64,
        }
    }

    /// What goes out once after opening (section 3). The BT700 has that report in
    /// another collection and must not get it.
    fn opening(self) -> Option<[u8; 2]> {
        match self {
            Model::Bt700 => None,
            Model::Bt600 => Some([0x06, 0x01]),
        }
    }
}

/// Everything Candela asks (section 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    GreetDongle,
    GreetHeadset,
    Battery,
}

impl Ask {
    /// The one place a message is made. The greetings' length is one too many, as it
    /// has to be.
    fn message(self, model: Model) -> Vec<u8> {
        let head: [u8; 11] = match self {
            Ask::GreetDongle => [7, 1, 1, 0x10, 7, 0x00, 0, 0, 1, 1, 2],
            Ask::GreetHeadset => [7, 1, 1, 0x10, 7, 0x20, 0, 0, 1, 1, 2],
            Ask::Battery => [7, 1, 1, 0x10, 6, 0x20, 0, 0, 2, 0x0A, 0x1A],
        };
        let mut m = head.to_vec();
        m.resize(model.report(), 0);
        m
    }

    /// Whether `r` answers this. There is no counter: kind, group, item and sender
    /// have to fit.
    fn answered_by(self, r: &[u8]) -> bool {
        let (from, tail) = match self {
            Ask::GreetDongle => (0x00, [8, 1, 2]),
            Ask::GreetHeadset => (0x02, [8, 1, 2]),
            Ask::Battery => (0x02, [3, 0x0A, 0x1A]),
        };
        r.len() >= 11 && r[..4] == [7, 1, 1, 0x10] && r[5] == from && r[8..11] == tail
    }
}

/// The battery in an answer, and the minutes of talk left (section 10).
fn battery(r: &[u8]) -> Option<(Battery, u16)> {
    if r.len() < 16 || r[12] < 2 {
        return None;
    }
    let percent = u32::from(r[11]) * 100 / (u32::from(r[12]) - 1);
    let battery = Battery {
        percent: percent.min(100) as u8,
        charging: r[13] != 0,
    };
    Some((battery, u16::from_be_bytes([r[14], r[15]])))
}

/// A question that waits for its answer.
#[derive(Clone, Copy, Debug)]
struct Pending {
    ask: Ask,
    until: Instant,
    skipped: u32,
}

struct Dongle<I> {
    io: I,
    info: DeviceInfo,
    model: Model,
    /// The BT600's opening report went out.
    opened: bool,
    /// Both were greeted and the last answer came.
    greeted: bool,
    /// Greetings in a row the dongle itself left unanswered.
    silent: u32,
    pending: Option<Pending>,
    /// When the next round starts; `None`: now.
    due: Option<Instant>,
    battery: Option<(Battery, u16)>,
    connected: bool,
}

impl<I: HidIo> Dongle<I> {
    fn new(io: I, model: Model, info: DeviceInfo) -> Self {
        Self {
            io,
            info,
            model,
            opened: false,
            greeted: false,
            silent: 0,
            pending: None,
            due: None,
            battery: None,
            connected: false,
        }
    }

    fn ask(&mut self, ask: Ask) -> DeviceResult<()> {
        if !self.opened {
            if let Some(m) = self.model.opening() {
                self.io.write(&m)?;
            }
            self.opened = true;
        }
        // An answer that came late isn't this question's.
        drain(&mut self.io)?;
        self.io.write(&ask.message(self.model))?;
        self.pending = Some(Pending {
            ask,
            until: Instant::now() + ANSWER,
            skipped: 0,
        });
        Ok(())
    }

    /// Looks for the answer. `Ok(None)`: it may still come; `Ok(Some(None))`: it
    /// didn't.
    fn look(&mut self, p: &mut Pending) -> DeviceResult<Option<Option<Vec<u8>>>> {
        let left = p.until.saturating_duration_since(Instant::now());
        let found = answer(&mut self.io, left.min(LOOK), |r| {
            if p.ask.answered_by(r) {
                return Some(Some(r.to_vec()));
            }
            p.skipped += 1;
            (p.skipped > SKIP).then_some(None)
        });
        match found {
            Ok(r) => Ok(Some(r)),
            Err(DeviceError::Timeout) if Instant::now() < p.until => Ok(None),
            Err(DeviceError::Timeout) => Ok(Some(None)),
            Err(e) => Err(e),
        }
    }

    /// Takes the answer in and names the next question of the round.
    fn take(&mut self, ask: Ask, reply: Option<Vec<u8>>) -> DeviceResult<Option<Ask>> {
        let Some(r) = reply else {
            self.greeted = false;
            self.connected = false;
            self.battery = None;
            if ask == Ask::GreetDongle {
                self.silent += 1;
                if self.silent >= GIVE_UP {
                    tracing::warn!("{}: the dongle doesn't answer", self.info.name);
                    return Err(DeviceError::Disconnected);
                }
            }
            return Ok(None);
        };
        Ok(match ask {
            Ask::GreetDongle => {
                self.silent = 0;
                Some(Ask::GreetHeadset)
            }
            Ask::GreetHeadset => {
                self.greeted = true;
                Some(Ask::Battery)
            }
            Ask::Battery => {
                self.connected = true;
                self.battery = battery(&r);
                None
            }
        })
    }
}

impl<I: HidIo> Source for Dongle<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn notes(&self) -> Vec<String> {
        let mut out = vec!["Untested. Candela only reads the battery.".to_string()];
        match self.battery {
            Some((b, minutes)) if !b.charging && minutes > 0 => {
                let (hours, minutes) = (minutes / 60, minutes % 60);
                out.push(format!("Talk time left: {hours} h {minutes} min"));
            }
            Some(_) => {}
            None if self.connected => out.push("No battery reading.".into()),
            None => out.push("Headset not connected.".into()),
        }
        out
    }

    fn wake(&mut self) -> DeviceResult<()> {
        // The dongle may have lost power, and its greeting with it.
        self.opened = false;
        self.greeted = false;
        self.silent = 0;
        self.connected = false;
        self.battery = None;
        self.pending = None;
        self.due = None;
        Ok(())
    }

    fn read(&mut self) -> DeviceResult<()> {
        if self.pending.is_none() {
            if self.due.is_some_and(|t| Instant::now() < t) {
                // Changes the headset reports wait here too; nobody needs them.
                return drain(&mut self.io);
            }
            self.due = Some(Instant::now() + EVERY);
            self.ask(if self.greeted {
                Ask::Battery
            } else {
                Ask::GreetDongle
            })?;
        }
        while let Some(mut p) = self.pending.take() {
            match self.look(&mut p)? {
                None => {
                    self.pending = Some(p);
                    break;
                }
                Some(reply) => {
                    if let Some(next) = self.take(p.ask, reply)? {
                        self.ask(next)?;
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
        self.battery.map(|(b, _)| b)
    }
}

/// Opens the maker's collection of a dongle.
pub fn open(api: &HidApi, found: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (open_device(api, found, entry), Vec::new())
}

fn open_device(
    api: &HidApi,
    found: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let model = Model::of(found.product_id())
        .filter(|_| found.vendor_id() == VID && entry.pid == Some(found.product_id()))
        .ok_or_else(|| format!("{DRIVER}: opens each id only as itself"))?;
    let io = hid_util::open_device(api, found)?;
    let info = describe(
        found,
        hid_util::device_id(DRIVER, found),
        (entry.vendor, entry.name),
        DeviceKind::Headset,
        DRIVER,
    );
    Ok(Box::new(ReadOnly::new(Dongle::new(io, model, info))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Interface;
    use crate::hid_util::MockIo;
    use crate::read_only::testing::{Answering, packet, test_info};
    use std::sync::{Arc, Mutex};

    const DONGLE: &str = "07 01 01 10 07 00 00 00 01 01 02";
    const HEADSET: &str = "07 01 01 10 07 20 00 00 01 01 02";
    const BATTERY: &str = "07 01 01 10 06 20 00 00 02 0A 1A";
    const FULL: &str = "07 01 01 10 0C 02 00 00 03 0A 1A 0A 0B 00 03 F6 01";
    const HALF: &str = "07 01 01 10 0C 02 00 00 03 0A 1A 05 0B 01 01 E0 01";

    type Rule = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;

    fn read(hex: &str) -> Option<(u8, bool, u16)> {
        battery(&packet(hex, 63)).map(|(b, m)| (b.percent, b.charging, m))
    }

    /// Who answers: 0 nobody, 1 the dongle, 2 the headset too.
    fn dongle(model: Model, who: u8) -> (Dongle<Answering<Rule>>, Arc<Mutex<u8>>) {
        let answers = Arc::new(Mutex::new(who));
        let who = Arc::clone(&answers);
        let rule: Rule = Box::new(move |m: &[u8]| {
            let who = *who.lock().unwrap();
            if m[0] != 7 || who == 0 || (m[5] == 0x20 && who < 2) {
                return Vec::new();
            }
            let hex = match (m[5], m[8]) {
                (0x00, 1) => "07 01 01 10 06 00 00 00 08 01 02",
                (0x20, 1) => "07 01 01 10 06 02 00 00 08 01 02",
                _ => HALF,
            };
            // A change message and a signal of another collection come first.
            vec![
                packet("07 01 01 10 0C 02 00 00 0A 0A 1A 00 0B", 63),
                vec![0x9B, 1],
                packet(hex, 63),
            ]
        });
        let io = Answering {
            mock: MockIo::new(),
            rule,
        };
        (Dongle::new(io, model, test_info(DRIVER)), answers)
    }

    #[test]
    fn messages_match_the_golden_packets() {
        for (model, len) in [(Model::Bt700, 504), (Model::Bt600, 64)] {
            for (ask, hex) in [
                (Ask::GreetDongle, DONGLE),
                (Ask::GreetHeadset, HEADSET),
                (Ask::Battery, BATTERY),
            ] {
                let m = ask.message(model);
                assert_eq!(m, packet(hex, len));
                // Section 11: a greeting or a read, never a write.
                assert!(m[8] == 1 || m[8] == 2);
            }
        }
        assert_eq!(Model::Bt600.opening(), Some([6, 1]));
        assert_eq!(Model::Bt700.opening(), None);
    }

    #[test]
    fn the_battery_answers_are_read() {
        assert_eq!(read(FULL), Some((100, false, 1014)));
        assert_eq!(read(HALF), Some((50, true, 480)));
        let invalid = "07 01 01 10 0C 02 00 00 03 0A 1A 00 01 00 00 00 00";
        assert_eq!(read(invalid), None);
        assert_eq!(battery(&packet(FULL, 17)[..15]), None);
        let over = "07 01 01 10 0C 02 00 00 03 0A 1A 0C 0B 00 00 00 00";
        assert_eq!(read(over), Some((100, false, 0)));
        // The other side's greeting isn't this one's.
        let greeted = packet("07 01 01 10 06 02 00 00 08 01 02", 63);
        assert!(Ask::GreetHeadset.answered_by(&greeted));
        assert!(!Ask::GreetDongle.answered_by(&greeted));
        assert!(!Ask::Battery.answered_by(&greeted) && !Ask::Battery.answered_by(&[7]));
    }

    #[test]
    fn a_bt700_is_greeted_once_and_asked_once_a_minute() {
        let (mut d, _) = dongle(Model::Bt700, 2);
        d.read().unwrap();
        let long = |hex: &str| packet(hex, 504);
        assert_eq!(
            d.io.mock.writes(),
            [long(DONGLE), long(HEADSET), long(BATTERY)]
        );
        let level = d.battery().map(|b| (b.percent, b.charging));
        assert_eq!(level, Some((50, true)));
        d.read().unwrap();
        assert_eq!(d.io.mock.writes().len(), 3, "the minute isn't over");
        d.due = None;
        d.read().unwrap();
        assert_eq!(d.io.mock.writes()[3..], [long(BATTERY)]);
        // After a sleep everything comes again.
        d.io.mock.clear();
        d.wake().unwrap();
        assert_eq!(d.battery(), None);
        d.read().unwrap();
        assert_eq!(d.io.mock.writes().len(), 3);
        assert!(d.io.mock.writes().iter().all(|w| w[0] == 7));
    }

    #[test]
    fn a_bt600_gets_its_opening_report_first() {
        let (mut d, _) = dongle(Model::Bt600, 2);
        d.read().unwrap();
        d.due = None;
        d.read().unwrap();
        let short = |hex: &str| packet(hex, 64);
        assert_eq!(
            d.io.mock.writes(),
            [
                vec![6, 1],
                short(DONGLE),
                short(HEADSET),
                short(BATTERY),
                short(BATTERY)
            ]
        );
    }

    /// Lets the question that waits run out.
    fn run_out<I: HidIo>(d: &mut Dongle<I>) -> DeviceResult<()> {
        d.due = None;
        d.read()?;
        d.pending.as_mut().expect("still waiting").until = Instant::now();
        d.read()
    }

    #[test]
    fn a_headset_that_is_off_is_not_an_error_but_a_silent_dongle_is() {
        let (mut d, who) = dongle(Model::Bt700, 2);
        d.read().unwrap();
        *who.lock().unwrap() = 1;
        run_out(&mut d).unwrap();
        assert_eq!(d.battery(), None);
        assert_eq!(d.notes()[1..], ["Headset not connected."]);
        // Back again: it is greeted before it is asked.
        *who.lock().unwrap() = 2;
        d.io.mock.clear();
        d.due = None;
        d.read().unwrap();
        assert_eq!(d.io.mock.writes().len(), 3);
        assert!(d.battery().is_some());
        *who.lock().unwrap() = 0;
        d.greeted = false;
        for _ in 1..GIVE_UP {
            run_out(&mut d).unwrap();
        }
        assert!(matches!(run_out(&mut d), Err(DeviceError::Disconnected)));
    }

    #[test]
    fn a_flood_of_other_reports_ends_the_wait() {
        let (mut d, _) = dongle(Model::Bt700, 0);
        d.ask(Ask::Battery).unwrap();
        for _ in 0..=SKIP {
            d.io.mock.push_reply(vec![0x9B, 1]);
        }
        d.read().unwrap();
        assert!(d.pending.is_none());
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
            assert_eq!(part(3, 0xFFA2, 3), Some(DRIVER));
            // Telephony, volume, and the maker's other collection.
            assert_eq!(part(3, 0x0B, 5), None);
            assert_eq!(part(3, 0x0C, 1), None);
            assert_eq!(part(3, 0xFFA0, 3), None);
            assert_eq!(part(0, 0xFFA2, 3), None);
        }
        assert_eq!(Model::of(0x02E7), None);
    }
}
