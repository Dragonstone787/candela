//! The Logi Bolt receiver: the names and batteries of the mice and keyboards behind
//! it. Readings only: no lighting, no settings, nothing near the pairing.
//!
//! **Experimental.** Nobody has run it on a receiver yet. Built from section 17 of
//! [`docs/protocols/logitech-hidpp.md`](../../../../docs/protocols/logitech-hidpp.md)
//! alone; section numbers in comments are that description's.
//!
//! The protocol in short: short register reads go to the receiver itself (index
//! 0xFF), long HID++ 2.0 requests to the device in a slot (1 to 6). The receiver
//! keeps a record and a name for each slot, so a sleeping device is named too.
//!
//! The quirks:
//!
//! - **The pairing can't be reached.** Messages aren't bytes here but [`Ask`]s: four
//!   questions for the receiver and six for a slot, each made in [`Ask::message`] and
//!   nowhere else. No register write, no search, no pairing, no unpairing, no update
//!   mode can be put into words with them (section 17.4).
//! - A question keeps a sleeping device's radio busy: a device is asked when its link
//!   comes up, when it says its battery changed, and every ten minutes. One that is
//!   off or asleep isn't asked again until the receiver reports its link; where the
//!   receiver doesn't report links, every ten minutes.
//! - Interfaces 0 and 1 are the keyboard and mouse the PC sees, and `046d:ab07` is the
//!   receiver waiting for firmware: neither is ever opened.
//! - Section 17.6 prefers a battery the Linux kernel shows. Candela reads none of
//!   those, so it asks here on Linux too.

use super::protocol::{self, Incoming, LONG, LONG_LEN, SHORT, SHORT_LEN};
use crate::hid_util::{self, HidHandle, HidIo};
use crate::read_only::{ReadOnly, Source, describe, sensor};
use candela_core::device::Battery;
use candela_core::{
    Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, SensorKind, SensorReading,
};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The receiver in normal use.
pub(super) const PID: u16 = 0xC548;
/// The same receiver waiting for firmware (section 17.1).
pub(crate) const UPDATE_PID: u16 = 0xAB07;
const SLOTS: u8 = 6;

/// How long an answer may take; one retry follows (Candela's choice, section 8).
const ANSWER: Duration = Duration::from_millis(500);
/// Other programs go first (section 17.3).
const YIELD: Duration = Duration::from_millis(200);
/// Between questions to a device that has nothing to say.
const AGAIN: Duration = Duration::from_secs(600);
/// A device whose link just came up may not be ready yet (section 17.3, step 4).
const SETTLE: Duration = Duration::from_millis(10);
/// Two collections (Windows): how long one is listened to before the other.
const SLICE: Duration = Duration::from_millis(5);
/// Reports read in one look at most.
const LOOK: usize = 64;

/// A pairing slot, 1 to 6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slot(u8);

impl Slot {
    fn new(n: u8) -> Option<Self> {
        (1..=SLOTS).contains(&n).then_some(Self(n))
    }

    fn all() -> impl Iterator<Item = Self> {
        (1..=SLOTS).map(Self)
    }
}

/// The features of a device Candela asks for (section 17.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Feature {
    Name,
    /// Percent and charging state.
    Unified,
    Level,
    Voltage,
}

/// The battery features in the order section 10 prefers them.
const BATTERIES: [Feature; 3] = [Feature::Unified, Feature::Level, Feature::Voltage];

impl Feature {
    fn number(self) -> u16 {
        match self {
            Feature::Name => protocol::feature::NAME,
            Feature::Unified => protocol::feature::BATTERY_UNIFIED,
            Feature::Level => protocol::feature::BATTERY_LEVEL,
            Feature::Voltage => protocol::feature::BATTERY_VOLTAGE,
        }
    }
}

/// Where a device has a feature, as it said itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct At {
    slot: Slot,
    feature: Feature,
    index: u8,
}

/// Everything Candela says on this receiver's interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    /// The receiver: does it report links?
    Notifications,
    /// The receiver: the connection state.
    Connections,
    /// The receiver: what is paired in a slot.
    Record(Slot),
    /// The receiver: its name for the device in a slot.
    Name(Slot),
    /// A device: is it there? With a number it repeats.
    Ping(Slot, u8),
    /// A device: where does it have this feature?
    Find(Slot, Feature),
    /// A device: how long is its name?
    NameLength(At),
    /// A device: its name from this character on.
    NamePart(At, u8),
    /// A device: its battery.
    Battery(At),
}

impl Ask {
    /// The one place a message is made.
    fn message(self) -> Vec<u8> {
        match self {
            Ask::Notifications => protocol::read_register(protocol::REG_NOTIFICATIONS),
            Ask::Connections => protocol::read_register(protocol::REG_CONNECTIONS),
            Ask::Record(s) => protocol::read_long_register(protocol::REG_PAIRING, 0x50 + s.0),
            Ask::Name(s) => {
                let mut m = protocol::read_long_register(protocol::REG_PAIRING, 0x60 + s.0);
                m[5] = 1;
                m
            }
            Ask::Ping(s, n) => protocol::ping(s.0, n),
            Ask::Find(s, f) => protocol::find_feature(s.0, f.number()),
            // Index 0 is the root feature, which answers other questions.
            Ask::NameLength(at) => protocol::request(at.slot.0, at.index.max(1), 0, &[]),
            Ask::NamePart(at, from) => protocol::request(at.slot.0, at.index.max(1), 1, &[from]),
            Ask::Battery(at) => {
                let function = u8::from(at.feature == Feature::Unified);
                protocol::request(at.slot.0, at.index.max(1), function, &[])
            }
        }
    }
}

/// Why a question got no answer.
#[derive(Debug)]
enum Fail {
    Io(DeviceError),
    Timeout,
    /// The receiver answers for a slot: 9 or 4 asleep or off, 8 empty, 1 HID++ 1.0.
    Receiver(u8),
    /// The device itself says no.
    Device(u8),
}

impl From<Fail> for DeviceError {
    fn from(f: Fail) -> Self {
        match f {
            Fail::Io(e) => e,
            Fail::Timeout => DeviceError::Timeout,
            Fail::Receiver(c) | Fail::Device(c) => {
                DeviceError::Protocol(format!("the receiver answered error {c}"))
            }
        }
    }
}

/// The receiver's vendor interface: one node on Linux, two collections on Windows.
struct Wire<I> {
    long: I,
    short: Option<I>,
    /// What came in that nobody asked for.
    events: VecDeque<Vec<u8>>,
    ping: u8,
}

impl<I: HidIo> Wire<I> {
    /// The next report before `deadline`.
    fn read(&mut self, deadline: Instant) -> DeviceResult<Option<Vec<u8>>> {
        let mut buf = [0u8; 64];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let slice = if self.short.is_some() {
                left.min(SLICE)
            } else {
                left
            };
            let both = std::iter::once((&mut self.long, slice))
                .chain(self.short.as_mut().map(|s| (s, Duration::ZERO)));
            for (io, wait) in both {
                match io.read_timeout(&mut buf, wait.as_millis() as i32) {
                    Ok(n) if n > 0 => return Ok(Some(buf[..n].to_vec())),
                    Ok(_) | Err(DeviceError::Timeout) => {}
                    Err(e) => return Err(e),
                }
            }
            if left.is_zero() {
                return Ok(None);
            }
        }
    }

    /// Keeps the notifications and events that wait; what else came in is dropped.
    fn look(&mut self) -> DeviceResult<()> {
        for _ in 0..LOOK {
            match self.read(Instant::now())? {
                Some(m) => self.keep(m),
                None => break,
            }
        }
        Ok(())
    }

    fn keep(&mut self, m: Vec<u8>) {
        if protocol::is_event(&m) && self.events.len() < LOOK {
            self.events.push_back(m);
        }
    }

    fn once(&mut self, ask: Ask) -> Result<Vec<u8>, Fail> {
        // An answer that came late isn't this question's.
        self.look().map_err(Fail::Io)?;
        let m = ask.message();
        let io = match (m[0], self.short.as_mut()) {
            (SHORT, Some(short)) => short,
            _ => &mut self.long,
        };
        io.write(&m).map_err(|e| match e {
            DeviceError::Timeout => Fail::Timeout,
            e => Fail::Io(e),
        })?;
        let deadline = Instant::now() + ANSWER;
        while let Some(r) = self.read(deadline).map_err(Fail::Io)? {
            match protocol::classify(&m, &r) {
                Incoming::Reply if whole(&r) => return Ok(r),
                Incoming::Error2(c) => return Err(Fail::Device(c)),
                Incoming::Error1(c) => return Err(Fail::Receiver(c)),
                _ => self.keep(r),
            }
        }
        Err(Fail::Timeout)
    }

    /// Asks, and once more when nothing comes.
    fn ask(&mut self, ask: Ask) -> Result<Vec<u8>, Fail> {
        match self.once(ask) {
            Err(Fail::Timeout) => self.once(ask),
            r => r,
        }
    }

    /// Whether the device in `slot` is there.
    fn ping(&mut self, slot: Slot) -> Result<(), Fail> {
        self.ping = self.ping.checked_add(1).unwrap_or(1);
        self.ask(Ask::Ping(slot, self.ping)).map(|_| ())
    }

    fn find(&mut self, slot: Slot, feature: Feature) -> Result<Option<At>, Fail> {
        match self.ask(Ask::Find(slot, feature)) {
            Ok(r) => Ok(protocol::lookup(&r).map(|(index, _)| At {
                slot,
                feature,
                index,
            })),
            Err(Fail::Device(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// The device's own name, longer than the receiver keeps it.
    fn name(&mut self, at: At) -> Result<Option<String>, Fail> {
        let len = usize::from(self.ask(Ask::NameLength(at))?[4]).min(super::NAME_MAX);
        let mut name = Vec::new();
        while name.len() < len {
            let part = self.ask(Ask::NamePart(at, name.len() as u8))?;
            name.extend_from_slice(&part[4..4 + (len - name.len()).min(16)]);
        }
        let name = protocol::text(&name).trim().to_string();
        Ok((!name.is_empty()).then_some(name))
    }

    /// `None`: the device doesn't know its level now.
    fn battery(&mut self, at: At) -> Result<Option<Battery>, Fail> {
        let r = self.ask(Ask::Battery(at))?;
        Ok(match at.feature {
            Feature::Name => None,
            Feature::Unified => Some(protocol::battery_unified(&r)),
            Feature::Level => protocol::battery_level(&r),
            Feature::Voltage => Some(protocol::battery_voltage(&r)),
        })
    }
}

/// A report of the length its id has.
fn whole(m: &[u8]) -> bool {
    match m.first() {
        Some(&SHORT) => m.len() >= SHORT_LEN,
        Some(&LONG) => m.len() >= LONG_LEN,
        _ => false,
    }
}

/// What the receiver keeps of a slot (section 17.2): the kind, whether the link is
/// up, and the wireless id. The serial number next to them is left where it is.
fn record(r: &[u8], slot: Slot) -> Option<(DeviceKind, bool, u16)> {
    (r.len() >= LONG_LEN && r[4] == 0x50 + slot.0).then(|| {
        (
            super::paired_kind(r[5] & 0x0F),
            r[5] & 0x40 == 0,
            u16::from_le_bytes([r[6], r[7]]),
        )
    })
}

fn kept_name(r: &[u8], slot: Slot) -> Option<String> {
    if r.len() < LONG_LEN || r[4] != 0x60 + slot.0 || r[5] != 1 {
        return None;
    }
    let len = usize::from(r[6]).min(13);
    let name = protocol::text(&r[7..7 + len]).trim().to_string();
    (!name.is_empty()).then_some(name)
}

/// The device in a slot.
struct Paired {
    slot: Slot,
    id: u16,
    kind: DeviceKind,
    name: String,
    /// The name came from the device itself.
    named: bool,
    linked: bool,
    /// Where its battery is; `None`: not looked up yet, `Some(None)`: it has none
    /// Candela reads.
    battery_at: Option<Option<At>>,
    battery: Option<Battery>,
    /// When it is asked next; `None`: when the receiver reports its link.
    due: Option<Instant>,
}

struct Receiver<I> {
    wire: Wire<I>,
    info: DeviceInfo,
    /// It tells when a link comes up or goes.
    reports_links: bool,
    paired: Vec<Paired>,
}

impl<I: HidIo> Receiver<I> {
    fn open(long: I, short: Option<I>, info: DeviceInfo) -> DeviceResult<Self> {
        let wire = Wire {
            long,
            short,
            events: VecDeque::new(),
            ping: 0,
        };
        let mut r = Self {
            wire,
            info,
            reports_links: false,
            paired: Vec::new(),
        };
        r.wire.ask(Ask::Connections)?;
        r.reports_links = match r.wire.ask(Ask::Notifications) {
            Ok(flags) => flags[5] & 1 != 0,
            Err(Fail::Receiver(_) | Fail::Device(_)) => false,
            Err(e) => return Err(e.into()),
        };
        for slot in Slot::all() {
            r.fill(slot)?;
        }
        if r.paired.is_empty() {
            return Err(DeviceError::Protocol(
                "nothing is paired to the receiver".into(),
            ));
        }
        r.serve()?;
        if let [only] = r.paired.as_slice() {
            r.info.name.clone_from(&only.name);
            r.info.kind = only.kind;
        }
        Ok(r)
    }

    /// Reads what is paired in `slot`. An error means nothing is.
    fn fill(&mut self, slot: Slot) -> DeviceResult<()> {
        self.paired.retain(|p| p.slot != slot);
        let r = match self.wire.ask(Ask::Record(slot)) {
            Ok(r) => r,
            Err(Fail::Receiver(_) | Fail::Device(_)) => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let Some((kind, linked, id)) = record(&r, slot) else {
            return Ok(());
        };
        let name = match self.wire.ask(Ask::Name(slot)) {
            Ok(r) => kept_name(&r, slot),
            Err(Fail::Receiver(_) | Fail::Device(_)) => None,
            Err(e) => return Err(e.into()),
        };
        self.paired.push(Paired {
            slot,
            id,
            kind,
            name: name.unwrap_or_else(|| format!("Logitech device {id:04x}")),
            named: false,
            linked,
            battery_at: None,
            battery: None,
            due: (linked || !self.reports_links).then(Instant::now),
        });
        self.paired.sort_by_key(|p| p.slot.0);
        Ok(())
    }

    /// Asks the devices whose time has come.
    fn serve(&mut self) -> DeviceResult<()> {
        for i in 0..self.paired.len() {
            if self.paired[i].due.is_none_or(|t| Instant::now() < t) {
                continue;
            }
            let p = &mut self.paired[i];
            match p.ask(&mut self.wire) {
                Ok(()) => {
                    p.linked = true;
                    p.due = Some(Instant::now() + AGAIN);
                }
                Err(Fail::Io(e)) => return Err(e),
                Err(why) => {
                    // An index that no longer holds is looked up again.
                    if matches!(why, Fail::Device(_)) {
                        p.battery_at = None;
                        p.due = Some(Instant::now() + AGAIN);
                        continue;
                    }
                    tracing::debug!("{}: {why:?}", p.name);
                    p.linked = false;
                    p.due = (!self.reports_links).then(|| Instant::now() + AGAIN);
                    if matches!(why, Fail::Timeout) {
                        // Not even the receiver spoke for it: is the receiver there?
                        self.wire.ask(Ask::Connections)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// What the receiver and the devices said by themselves.
    fn hear(&mut self) -> DeviceResult<()> {
        self.wire.look()?;
        while let Some(m) = self.wire.events.pop_front() {
            if let Some(c) = protocol::connection(&m) {
                let Some(slot) = Slot::new(c.slot) else {
                    continue;
                };
                let known = self
                    .paired
                    .iter_mut()
                    .find(|p| p.slot == slot && p.id == c.wireless_id);
                let Some(p) = known else {
                    self.fill(slot)?;
                    continue;
                };
                p.linked = !c.link_down;
                p.due = p.linked.then(|| {
                    // Bit 7: the device isn't ready yet.
                    let wait = if m[4] & 0x80 != 0 {
                        SETTLE
                    } else {
                        Duration::ZERO
                    };
                    Instant::now() + wait
                });
            } else if let Some(slot) = protocol::unpaired(&m).and_then(Slot::new) {
                // Gone, or a slot that wasn't known: its record tells.
                if m[3] == 0x02 || !self.paired.iter().any(|p| p.slot == slot) {
                    self.fill(slot)?;
                }
            } else if m[0] == LONG
                && let Some(p) = self.paired.iter_mut().find(|p| p.slot.0 == m[1])
                && let Some(Some(at)) = p.battery_at
                && at.index == m[2]
                && m[3] >> 4 == 0
            {
                // The older feature's event has the level in it.
                if at.feature == Feature::Level {
                    p.battery = protocol::battery_level(&m).or(p.battery);
                } else {
                    p.due = Some(Instant::now());
                }
            }
        }
        Ok(())
    }
}

impl Paired {
    fn ask<I: HidIo>(&mut self, wire: &mut Wire<I>) -> Result<(), Fail> {
        wire.ping(self.slot)?;
        let at = match self.battery_at {
            Some(at) => at,
            None => {
                let mut at = None;
                for f in BATTERIES {
                    at = wire.find(self.slot, f)?;
                    if at.is_some() {
                        break;
                    }
                }
                self.battery_at = Some(at);
                at
            }
        };
        if !self.named {
            if let Some(at) = wire.find(self.slot, Feature::Name)? {
                match wire.name(at) {
                    Ok(name) => self.name = name.unwrap_or(std::mem::take(&mut self.name)),
                    Err(Fail::Device(_)) => {}
                    Err(e) => return Err(e),
                }
            }
            self.named = true;
        }
        if let Some(at) = at {
            self.battery = wire.battery(at)?.or(self.battery);
        }
        Ok(())
    }
}

impl<I: HidIo> Source for Receiver<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn notes(&self) -> Vec<String> {
        let mut out = vec![
            "Untested. Candela only reads names and batteries: no lighting, no settings, and \
             nothing that touches the pairing."
                .to_string(),
        ];
        for p in &self.paired {
            out.push(match (p.battery, p.linked) {
                (Some(b), true) => format!("{}: {} %", p.name, b.percent),
                (Some(b), false) => format!("{}: {} % when it was last on", p.name, b.percent),
                (None, false) => format!("{}: asleep or off", p.name),
                (None, true) => format!("{}: no battery reading", p.name),
            });
        }
        out
    }

    fn wake(&mut self) -> DeviceResult<()> {
        // Links may have changed while the PC slept.
        for p in &mut self.paired {
            p.due = Some(Instant::now());
        }
        Ok(())
    }

    fn read(&mut self) -> DeviceResult<()> {
        self.hear()?;
        self.serve()
    }

    fn sensors(&self) -> Vec<SensorReading> {
        self.paired
            .iter()
            .filter(|p| p.linked)
            .filter_map(|p| {
                let label = format!("{} battery", p.name);
                let value = f64::from(p.battery?.percent);
                let key = format!("battery_{:04x}", p.id);
                Some(sensor(&self.info, &key, SensorKind::Other, label, value).with_unit("%"))
            })
            .collect()
    }

    /// The emptiest battery of the devices that are on.
    fn battery(&self) -> Option<Battery> {
        self.paired
            .iter()
            .filter(|p| p.linked)
            .filter_map(|p| p.battery)
            .min_by_key(|b| b.percent)
    }
}

/// Opens the receiver's vendor interface.
pub(super) fn open(
    found: &hidapi::DeviceInfo,
    long: HidHandle,
    short: Option<HidHandle>,
    name: &str,
) -> Result<Box<dyn Device>, String> {
    let id = hid_util::device_id(super::DRIVER, found);
    let info = describe(
        found,
        id,
        ("Logitech", name),
        DeviceKind::Controller,
        super::DRIVER,
    );
    std::thread::sleep(YIELD);
    let r = Receiver::open(long, short, info).map_err(|e| format!("Logitech {name}: {e}"))?;
    Ok(Box::new(ReadOnly::new(r)))
}

#[cfg(test)]
mod tests {
    use super::super::protocol::{CORDED, ROOT};
    use super::*;
    use crate::hid_util::MockIo;
    use crate::read_only::testing::{Answering, packet, test_info, value};
    use std::sync::{Arc, Mutex};

    fn short(hex: &str) -> Vec<u8> {
        packet(hex, SHORT_LEN)
    }

    fn long(hex: &str) -> Vec<u8> {
        packet(hex, LONG_LEN)
    }

    fn every_ask() -> Vec<Ask> {
        let mut all = vec![Ask::Notifications, Ask::Connections];
        for slot in Slot::all() {
            all.extend([Ask::Record(slot), Ask::Name(slot)]);
            all.extend((0..=255).map(|n| Ask::Ping(slot, n)));
            for feature in [
                Feature::Name,
                Feature::Unified,
                Feature::Level,
                Feature::Voltage,
            ] {
                all.push(Ask::Find(slot, feature));
                for index in 0..=255 {
                    let at = At {
                        slot,
                        feature,
                        index,
                    };
                    all.push(Ask::NameLength(at));
                    all.extend([0, 16, 32, 48, index].map(|from| Ask::NamePart(at, from)));
                    all.push(Ask::Battery(at));
                }
            }
        }
        all
    }

    /// Section 17.4, written out once more: every question there is, and none of the
    /// messages that write a register or come near the pairing.
    #[test]
    fn nothing_but_section_17_4_can_be_said() {
        let mut receiver: Vec<Vec<u8>> = Vec::new();
        for ask in every_ask() {
            let m = ask.message();
            if m[1] == CORDED {
                assert_eq!((m[0], m.len()), (SHORT, SHORT_LEN), "{ask:?}");
                assert!(m[2] == 0x81 || m[2] == 0x83, "{ask:?}: never 80 or 82");
                assert!([0x00, 0x02, 0xB5].contains(&m[3]), "{ask:?}");
                receiver.push(m);
                continue;
            }
            assert_eq!((m[0], m.len()), (LONG, LONG_LEN), "{ask:?}");
            assert!((1..=6).contains(&m[1]), "{ask:?}");
            assert_eq!(m[3] & 0x0F, protocol::SW_ID);
            if m[2] == ROOT {
                let feature = u16::from_be_bytes([m[4], m[5]]);
                let find = m[3] >> 4 == 0 && [0x0005, 0x1000, 0x1001, 0x1004].contains(&feature);
                let ping = m[3] >> 4 == 1 && feature == 0;
                assert!(find || ping, "{ask:?}");
            } else {
                // A name's length and parts, or a battery: never a function that sets.
                assert!(m[3] >> 4 <= 1 && m[5..].iter().all(|b| *b == 0), "{ask:?}");
            }
        }
        let mut allowed = vec![short("10 FF 81 00 00 00 00"), short("10 FF 81 02 00 00 00")];
        for s in 1..=6 {
            allowed.push(short(&format!("10 FF 83 B5 5{s} 00 00")));
            allowed.push(short(&format!("10 FF 83 B5 6{s} 01 00")));
        }
        assert_eq!(receiver, allowed);
        assert!(Slot::new(0).is_none() && Slot::new(7).is_none() && Slot::new(0xFF).is_none());
    }

    #[test]
    fn the_golden_packets_are_read() {
        let one = Slot(1);
        assert_eq!(
            Ask::Record(one).message(),
            short("10 FF 83 B5 51 00 00"),
            "the request"
        );
        let r = long("11 FF 83 B5 51 02 34 B0 AA BB CC DD");
        assert_eq!(record(&r, one), Some((DeviceKind::Mouse, true, 0xB034)));
        let r = long("11 FF 83 B5 51 42 34 B0 AA BB CC DD");
        assert_eq!(record(&r, one), Some((DeviceKind::Mouse, false, 0xB034)));
        assert_eq!(record(&r, Slot(2)), None, "another slot's");
        let r = long("11 FF 83 B5 61 01 0C 4D 58 20 4D 61 73 74 65 72 20 33 53");
        assert_eq!(kept_name(&r, one).as_deref(), Some("MX Master 3S"));
        let at = At {
            slot: one,
            feature: Feature::Unified,
            index: 8,
        };
        assert_eq!(Ask::Battery(at).message(), long("11 01 08 1C"));
        let b = protocol::battery_unified(&long("11 01 08 1C 55 04"));
        assert_eq!((b.percent, b.charging), (85, false));
        let up = protocol::connection(&short("10 01 41 10 22 34 B0")).unwrap();
        assert_eq!((up.slot, up.link_down, up.wireless_id), (1, false, 0xB034));
        let down = protocol::connection(&short("10 01 41 10 62 34 B0")).unwrap();
        assert!(down.link_down);
    }

    /// A stand-in receiver with an MX Master 3S in slot 1 and, once `more` is set, an
    /// MX Keys S in slot 3.
    #[derive(Default)]
    struct Fake {
        asleep: bool,
        silent: bool,
        more: bool,
        links: bool,
        /// It answers a part of the name in a report of seven bytes with this id.
        cut: Option<u8>,
        percent: u8,
    }

    impl Fake {
        fn answer(&self, m: &[u8]) -> Option<Vec<u8>> {
            if self.silent {
                return None;
            }
            let error = |code: u8| {
                let mut e = vec![0x10, m[1], 0x8F, m[2], m[3], code, 0];
                e.truncate(SHORT_LEN);
                Some(e)
            };
            let there = |slot: u8| slot == 1 || (slot == 3 && self.more);
            if m[1] == 0xFF {
                return match (m[3], m[4]) {
                    (0x00, _) => Some(short(if self.links {
                        "10 FF 81 00 00 01 00"
                    } else {
                        "10 FF 81 00"
                    })),
                    (0x02, _) => Some(short("10 FF 81 02 00 01 FF")),
                    (_, 0x51) => Some(long("11 FF 83 B5 51 02 34 B0 AA BB CC DD")),
                    (_, 0x61) => Some(long(
                        "11 FF 83 B5 61 01 0C 4D 58 20 4D 61 73 74 65 72 20 33 53",
                    )),
                    (_, 0x53) if self.more => Some(long("11 FF 83 B5 53 01 78 B3 AA BB CC DD")),
                    (_, 0x63) if self.more => {
                        Some(long("11 FF 83 B5 63 01 09 4D 58 20 4B 65 79 73 20 53"))
                    }
                    _ => error(3),
                };
            }
            if !there(m[1]) {
                return error(8);
            }
            if self.asleep {
                return error(9);
            }
            let mut r = m.to_vec();
            match (m[2], m[3] >> 4, m[4], m[5]) {
                (0, 1, ..) => (r[4], r[5]) = (4, 2),
                (0, 0, 0x10, 0x04) => r[4] = 8,
                (0, 0, 0x00, 0x05) if m[1] == 1 => r[4] = 3,
                (0, 0, ..) => r[4..].fill(0),
                (3, 0, ..) => r[4] = 21,
                (3, 1, ..) if self.cut.is_some() => {
                    r[0] = self.cut.unwrap_or(LONG);
                    r.truncate(SHORT_LEN);
                }
                (3, 1, at, _) => {
                    let name = &b"MX Master 3S for Mac "[usize::from(at)..];
                    let n = name.len().min(16);
                    r[4..4 + n].copy_from_slice(&name[..n]);
                }
                (8, 1, ..) => (r[4], r[5]) = (self.percent, 4),
                _ => return error(2),
            }
            Some(r)
        }
    }

    type Rule = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;
    type Opened = (Receiver<Answering<Rule>>, MockIo, Arc<Mutex<Fake>>);

    fn opened(fake: Fake) -> DeviceResult<Opened> {
        let mock = MockIo::new();
        let fake = Arc::new(Mutex::new(fake));
        let f = Arc::clone(&fake);
        let rule: Rule =
            Box::new(move |m: &[u8]| f.lock().unwrap().answer(m).into_iter().collect());
        let io = Answering {
            mock: mock.clone(),
            rule,
        };
        let r = Receiver::open(io, None, test_info("logitech_hidpp"))?;
        Ok((r, mock, fake))
    }

    #[test]
    fn a_mouse_is_named_and_its_battery_read() {
        let (mut r, mock, fake) = opened(Fake {
            percent: 85,
            links: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(r.info.name, "MX Master 3S for Mac");
        assert_eq!(r.info.kind, DeviceKind::Mouse);
        assert_eq!(r.battery().map(|b| b.percent), Some(85));
        assert_eq!(value(&r.sensors(), "battery_b034"), Some(85.0));
        let known: Vec<Vec<u8>> = every_ask().into_iter().map(Ask::message).collect();
        assert!(mock.writes().iter().all(|w| known.contains(w)));
        // Nothing to say: nothing asked.
        mock.clear();
        r.read().unwrap();
        assert!(mock.writes().is_empty());
        // Its event asks for the new level.
        fake.lock().unwrap().percent = 60;
        mock.push_reply(long("11 01 08 00 3C 04"));
        r.read().unwrap();
        assert_eq!(r.battery().map(|b| b.percent), Some(60));
        // Off: the last value is old, and nobody asks it.
        mock.push_reply(short("10 01 41 10 62 34 B0"));
        r.read().unwrap();
        assert_eq!((r.battery(), r.sensors().len()), (None, 0));
        assert!(r.notes()[1].contains("60 % when it was last on"));
        mock.clear();
        for _ in 0..3 {
            r.read().unwrap();
        }
        assert!(mock.writes().is_empty());
        // On again; its features needn't be looked up anew.
        mock.push_reply(short("10 01 41 10 22 34 B0"));
        r.read().unwrap();
        assert_eq!(mock.writes().len(), 2, "a ping and the battery");
        assert_eq!(r.battery().map(|b| b.percent), Some(60));
    }

    #[test]
    fn a_sleeping_device_is_left_alone_and_a_new_one_read() {
        let (mut r, mock, fake) = opened(Fake {
            asleep: true,
            links: true,
            percent: 50,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(r.info.name, "MX Master 3S", "the receiver knows its name");
        assert_eq!(r.battery(), None);
        mock.clear();
        r.read().unwrap();
        assert!(mock.writes().is_empty());
        // Another one is paired by the maker's app.
        {
            let mut f = fake.lock().unwrap();
            (f.asleep, f.more) = (false, true);
        }
        mock.push_reply(short("10 03 41 10 A1 78 B3"));
        r.read().unwrap();
        assert_eq!(value(&r.sensors(), "battery_b378"), Some(50.0));
        assert_eq!(r.paired[1].name, "MX Keys S");
        // And unpaired; the receiver's own pairing messages mean nothing here.
        fake.lock().unwrap().more = false;
        mock.push_reply(short("10 FF 4E 00 00 00 00"));
        mock.push_reply(short("10 03 40 02 00 00 00"));
        r.read().unwrap();
        assert_eq!(r.paired.len(), 1);
    }

    #[test]
    fn an_answer_that_is_cut_short_is_none() {
        for id in [SHORT, LONG] {
            let (r, ..) = opened(Fake {
                cut: Some(id),
                links: true,
                percent: 85,
                ..Default::default()
            })
            .unwrap();
            assert_eq!(r.info.name, "MX Master 3S", "the receiver's name for it");
        }
    }

    #[test]
    fn a_receiver_that_says_nothing_is_an_error() {
        assert!(matches!(
            opened(Fake {
                silent: true,
                ..Default::default()
            }),
            Err(DeviceError::Timeout)
        ));
        let (mut r, _, fake) = opened(Fake {
            percent: 85,
            ..Default::default()
        })
        .unwrap();
        fake.lock().unwrap().silent = true;
        r.wake().unwrap();
        assert!(matches!(r.read(), Err(DeviceError::Timeout)));
        // It doesn't report links: the device is asked again in ten minutes.
        assert!(r.paired[0].due.is_some());
    }
}
