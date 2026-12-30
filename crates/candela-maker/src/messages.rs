//! The messages a package may send to its device, listed in the package.
//!
//! Every message a module sends is compared with this list first; one that isn't on it
//! never goes out. So whoever wants to know what a package can do to a device reads
//! the list, not the code. Messages the device keeps in its memory are marked and
//! counted: such a memory wears out. Messages that set a fan or a pump say where its speed
//! is, so that no module, whatever is wrong with it, runs one slower than its package
//! allows.

use crate::manifest::Fan;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Messages a product may list.
pub const MAX_MESSAGES: usize = 64;
/// The longest report.
pub const MAX_LEN: usize = 4096;
/// The longest message of raw data: a whole picture for a screen.
pub const MAX_DATA: usize = 1 << 20;
/// The longest data on a serial port where some of it has a limit. A message that was begun
/// always goes out whole, so it has to be one that the slowest port sends in a few seconds.
pub(crate) const MAX_SLOW: usize = 4096;
/// Stored messages a module may send in a row, and how long until one more may go: a
/// device that is told to store something all the time gets 144 a day, not thousands.
const STORED_IN_A_ROW: usize = 10;
const STORED_EVERY: Duration = Duration::from_secs(600);

/// How a message goes out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Report {
    /// An output report.
    Output,
    /// A feature report.
    Feature,
    /// An output report on the control pipe.
    OutputControl,
    /// Bytes as they are, on the device's bulk endpoint or its serial port.
    Data,
}

impl Report {
    /// The number a module names it by.
    pub fn from_number(n: i32) -> Option<Self> {
        match n {
            0 => Some(Report::Output),
            1 => Some(Report::Feature),
            2 => Some(Report::OutputControl),
            3 => Some(Report::Data),
            _ => None,
        }
    }

    /// The most bytes one may have.
    pub fn longest(self) -> usize {
        if self == Report::Data { MAX_DATA } else { MAX_LEN }
    }

    /// Whether the device can't tell a message sent as `other` from one sent like this.
    fn same_way(self, other: Report) -> bool {
        let way = |r| match r {
            Report::Output | Report::OutputControl => 0,
            Report::Feature => 1,
            Report::Data => 2,
        };
        way(self) == way(other)
    }
}

/// One kind of message, by how it starts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub report: Report,
    /// Its first bytes in hexadecimal, the report id first (`data` has none); `??` for any
    /// byte: `"00 A0 ??"`.
    pub starts: String,
    /// The longest it may be, with the report id. `data` with a limit (`speeds`, `frees`,
    /// `stores`) always has this length: nothing says where a shorter one ends.
    pub length: usize,
    /// The device keeps it in its memory.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stores: bool,
    /// The fans and pumps it sets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speeds: Vec<Speed>,
    /// The fans and pumps it gives back to the device's own control.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frees: Vec<String>,
    /// What it does, for people who read the list.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub about: String,
}

/// Where a message has the speed of a fan or pump.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Speed {
    /// The fan's or pump's id in the package.
    pub fan: String,
    /// The place of its speed in the message; the report id is 0.
    pub at: usize,
    /// The number for full speed; one above 255 takes two bytes, the higher first.
    #[serde(default = "hundred")]
    pub full: u16,
    /// The lower byte is the first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub low_first: bool,
    /// The number that gives it back to the device's own control, if there is one: above
    /// `full`, so that it is never a speed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hands_back: Option<u16>,
}

fn hundred() -> u16 {
    100
}

impl Speed {
    fn wide(&self) -> bool {
        self.full > 255 || self.hands_back.is_some_and(|v| v > 255)
    }

    fn number(&self, data: &[u8]) -> u16 {
        let first = byte(data, self.at);
        if !self.wide() {
            return first.into();
        }
        let both = [first, byte(data, self.at + 1)];
        if self.low_first { u16::from_le_bytes(both) } else { u16::from_be_bytes(both) }
    }

    /// Whether the speed in `data` is one that `fan` may run at.
    fn fits(&self, fan: &Fan, data: &[u8]) -> bool {
        // (A module may round down what Candela asked for; it never becomes 0.)
        let least = ((fan.lowest * f32::from(self.full) / 100.0).floor() as u16).max(1);
        match self.number(data) {
            0 => fan.can_stop,
            v if v <= self.full => v >= least,
            v => fan.hands_back && self.hands_back == Some(v),
        }
    }
}

/// Byte `at` of a message as the device gets it: the system fills a short one up with
/// zeros.
fn byte(data: &[u8], at: usize) -> u8 {
    data.get(at).copied().unwrap_or(0)
}

/// Reads bytes written as `"00 A0 ??"`; `None` stands for any byte.
fn pattern(text: &str) -> Result<Vec<Option<u8>>, String> {
    text.split_whitespace()
        .map(|b| match b {
            "??" => Ok(None),
            b if b.len() == 2 => {
                u8::from_str_radix(b, 16).map(Some).map_err(|_| format!("{b:?} isn't a byte in hexadecimal"))
            }
            b => Err(format!("{b:?} isn't a byte: write two digits each, with spaces between")),
        })
        .collect()
}

/// Reads bytes written as `"00 A0 01"`.
pub fn bytes(text: &str) -> Result<Vec<u8>, String> {
    pattern(text)?.into_iter().map(|b| b.ok_or_else(|| "?? can't be sent".to_string())).collect()
}

impl Message {
    /// Whether it is on the list to restrict something (what is stored, a fan) and not
    /// only to allow it.
    pub fn limits(&self) -> bool {
        self.stores || !self.speeds.is_empty() || !self.frees.is_empty()
    }

    /// Whether the device may take a message of this kind for one of `other`: `??` and
    /// everything after its start may be any byte.
    pub(crate) fn may_be(&self, other: &Message) -> Result<bool, String> {
        let (mine, theirs) = (pattern(&self.starts)?, pattern(&other.starts)?);
        // (What follows data that is too short is the next message, whatever that is.)
        let free = |i| if i < self.length || self.report == Report::Data { None } else { Some(0) };
        let fits = |(i, want): (usize, &Option<u8>)| match (mine.get(i).copied().unwrap_or_else(|| free(i)), want) {
            (Some(a), Some(b)) => a == *b,
            _ => true,
        };
        Ok(self.report.same_way(other.report) && theirs.iter().enumerate().all(fits))
    }

    pub fn check(&self) -> Result<(), String> {
        let starts = pattern(&self.starts)?;
        if starts.is_empty() || starts[0].is_none() {
            return Err(format!("starts {:?}: at least its first byte (the report id), written out", self.starts));
        }
        let longest = self.report.longest();
        if !(starts.len()..=longest).contains(&self.length) {
            return Err(format!("length {}: from its own start to {longest} bytes", self.length));
        }
        for s in &self.speeds {
            if s.full == 0 || s.at == 0 || s.at + usize::from(s.wide()) >= self.length {
                return Err(format!("starts {:?}: where the speed of {:?} is", self.starts, s.fan));
            }
            if s.hands_back.is_some_and(|v| v <= s.full) {
                return Err(format!("starts {:?}: hands_back has to be above full, or it is a speed", self.starts));
            }
        }
        Ok(())
    }
}

/// Checks the data of a device where some of it has a limit: a device counts bytes, so what
/// it may take for the same message has the same length in every entry.
pub(crate) fn check_lengths(messages: &[Message], serial: bool) -> Result<(), String> {
    let data: Vec<&Message> = messages.iter().filter(|m| m.report == Report::Data).collect();
    if !data.iter().any(|m| m.limits()) {
        return Ok(());
    }
    if let Some(m) = data.iter().find(|m| serial && m.length > MAX_SLOW) {
        return Err(format!(
            "data {:?}: at most {MAX_SLOW} bytes on a serial port where some data sets speeds or is stored; send it in parts",
            m.starts
        ));
    }
    for (i, m) in data.iter().enumerate() {
        for o in &data[..i] {
            if m.length != o.length && (m.may_be(o)? || o.may_be(m)?) {
                return Err(format!(
                    "data {:?} and {:?} may begin alike but have different lengths: the device couldn't tell where one ends",
                    o.starts, m.starts
                ));
            }
        }
    }
    Ok(())
}

/// Why a message doesn't go out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It isn't on the list.
    NotListed,
    /// Data that hasn't the length of its entry, for a device where that could hide a limit.
    NotWhole,
    /// The device stores it, and too many of those went out already.
    TooManyStored,
    /// It would run this fan or pump slower than the package allows.
    TooSlow(String),
    /// Candela may not set this device's fans now.
    FansLeft,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::NotListed => write!(f, "it isn't on the package's list"),
            Refused::NotWhole => write!(
                f,
                "its length isn't the one on the package's list. Some of this device's data sets speeds or is stored, so \
                 all of it goes out at exactly the listed length"
            ),
            Refused::TooManyStored => write!(f, "too many messages that the device stores"),
            Refused::TooSlow(fan) => write!(f, "its speed for {fan} isn't one the package allows"),
            Refused::FansLeft => write!(f, "the device's fans are left alone"),
        }
    }
}

#[derive(Clone, Debug)]
struct Kind {
    report: Report,
    starts: Vec<Option<u8>>,
    length: usize,
    stores: bool,
    speeds: Vec<(Speed, Fan)>,
    frees: Vec<String>,
    /// It is here only for what it restricts.
    only_limits: bool,
}

impl Kind {
    fn limits(&self) -> bool {
        self.stores || !self.speeds.is_empty() || !self.frees.is_empty()
    }

    /// Whether the message is one of this kind, as the list has it. `whole`: data only at its
    /// full length.
    fn is(&self, report: Report, data: &[u8], whole: bool) -> bool {
        let least = if report == Report::Data && whole { self.length } else { self.starts.len() };
        !self.only_limits
            && self.report == report
            && (least..=self.length).contains(&data.len())
            && self.concerns(report, data)
    }

    /// Whether the device may take it for one of this kind: whatever its length, and by
    /// either way for output reports. What this kind says about speeds and the memory
    /// then counts.
    fn concerns(&self, report: Report, data: &[u8]) -> bool {
        // (Data that is too short is filled up by what is sent next, whatever that is.)
        let open = |i| report == Report::Data && i >= data.len();
        self.report.same_way(report)
            && self.starts.iter().enumerate().all(|(i, want)| open(i) || want.is_none_or(|w| w == byte(data, i)))
    }
}

/// Lines a module may write to the log while its device is open.
const LOG_LINES: u32 = 50;

/// A product's list, ready to compare with.
#[derive(Clone, Debug)]
pub struct Allowed {
    list: Vec<Kind>,
    /// Data has no ends: the device counts bytes to know where the next message begins. As
    /// soon as some of it has a limit, all of it goes out at exactly the listed length, or
    /// a message without one could end early and carry another inside.
    whole: bool,
    /// Whether its fans may be set.
    drives: bool,
    /// When the last stored messages went out.
    stored: VecDeque<Instant>,
    /// How many lines the module may still write to the log, over all its starts.
    pub(crate) lines: u32,
}

impl Allowed {
    /// The list `messages` of a product with `fans`. `drives`: whether they may be set.
    pub fn new(messages: &[Message], fans: &[Fan], drives: bool) -> Result<Self, String> {
        let kind = |m: &Message| {
            let speed = |s: &Speed| {
                let fan = fans.iter().find(|f| f.id == s.fan).ok_or_else(|| format!("there is no fan {:?}", s.fan))?;
                if s.hands_back.is_some() && !fan.hands_back {
                    return Err(format!("fan {:?} doesn't say that it hands_back", s.fan));
                }
                Ok((s.clone(), fan.clone()))
            };
            if let Some(f) = m.frees.iter().find(|id| !fans.iter().any(|f| f.id == **id && f.hands_back)) {
                return Err(format!("frees: there is no fan {f:?} that hands_back"));
            }
            Ok(Kind {
                report: m.report,
                starts: pattern(&m.starts)?,
                length: m.length,
                stores: m.stores,
                speeds: m.speeds.iter().map(speed).collect::<Result<_, String>>()?,
                frees: m.frees.clone(),
                only_limits: false,
            })
        };
        let mut out = Self { list: messages.iter().map(kind).collect::<Result<_, String>>()?, whole: false, drives, stored: VecDeque::new(), lines: LOG_LINES };
        out.see_whole();
        Ok(out)
    }

    /// The list `messages` of an update. What the product's own list `usual` says about fans
    /// and the memory holds meanwhile, and no fan is set.
    pub fn updating(messages: &[Message], usual: &[Message], fans: &[Fan]) -> Result<Self, String> {
        let limits: Vec<Message> = usual.iter().filter(|m| m.limits()).cloned().collect();
        let mut out = Self::new(messages, &[], false)?;
        let limits = Self::new(&limits, fans, false)?.list;
        out.list.extend(limits.into_iter().map(|k| Kind { only_limits: true, ..k }));
        out.see_whole();
        Ok(out)
    }

    fn see_whole(&mut self) {
        self.whole = self.list.iter().any(|k| k.report == Report::Data && k.limits());
    }

    /// Whether `data` may go out now, and notes it if the device stores it. Where
    /// several entries fit, all that they say counts.
    pub fn admit(&mut self, report: Report, data: &[u8], now: Instant) -> Result<(), Refused> {
        if !self.list.iter().any(|k| k.is(report, data, self.whole)) {
            let short = self.list.iter().any(|k| k.is(report, data, false));
            return Err(if short { Refused::NotWhole } else { Refused::NotListed });
        }
        let kinds: Vec<&Kind> = self.list.iter().filter(|k| k.concerns(report, data)).collect();
        // (Whichever of them the device takes it for, it ends where the message does.)
        if self.whole && report == Report::Data && kinds.iter().any(|k| k.length != data.len()) {
            return Err(Refused::NotWhole);
        }
        if !self.drives && kinds.iter().any(|k| !k.speeds.is_empty() || !k.frees.is_empty()) {
            return Err(Refused::FansLeft);
        }
        for (speed, fan) in kinds.iter().flat_map(|k| &k.speeds) {
            if !speed.fits(fan, data) {
                return Err(Refused::TooSlow(fan.name.clone()));
            }
        }
        if !kinds.iter().any(|k| k.stores) {
            return Ok(());
        }
        while self.stored.front().is_some_and(|t| now.saturating_duration_since(*t) >= STORED_EVERY * STORED_IN_A_ROW as u32) {
            self.stored.pop_front();
        }
        if self.stored.len() >= STORED_IN_A_ROW {
            return Err(Refused::TooManyStored);
        }
        self.stored.push_back(now);
        Ok(())
    }

    /// Whether `data` leaves fan `id` at full speed or gives it back, and no other fan at
    /// less.
    pub fn makes_safe(&self, report: Report, data: &[u8], id: &str) -> bool {
        self.slows_nothing_but(report, data, "")
            && self.concerned(report, data).any(|k| {
                k.speeds.iter().any(|(s, _)| s.fan == id) || k.frees.iter().any(|f| f == id)
            })
    }

    /// Whether `data` sets no fan but `id` to less than full speed.
    pub fn slows_nothing_but(&self, report: Report, data: &[u8], id: &str) -> bool {
        let full = |s: &Speed| {
            let v = s.number(data);
            v == s.full || s.hands_back == Some(v)
        };
        self.concerned(report, data).flat_map(|k| &k.speeds).all(|(s, _)| s.fan == id || full(s))
    }

    fn concerned(&self, report: Report, data: &[u8]) -> impl Iterator<Item = &Kind> {
        self.list.iter().filter(move |k| k.concerns(report, data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn message(report: Report, starts: &str, length: usize, stores: bool) -> Message {
        Message { report, starts: starts.into(), length, stores, speeds: Vec::new(), frees: Vec::new(), about: String::new() }
    }

    #[test]
    fn only_listed_messages_go_out() {
        let list = [message(Report::Output, "00 A0 ?? 01", 65, false), message(Report::Feature, "05", 9, false)];
        let mut allowed = Allowed::new(&list, &[], true).unwrap();
        let now = Instant::now();
        let mut ask = |r, d: &[u8]| allowed.admit(r, d, now);
        assert_eq!(ask(Report::Output, &[0, 0xA0, 7, 1, 9, 9]), Ok(()));
        assert_eq!(ask(Report::Output, &[0, 0xA0, 7, 2]), Err(Refused::NotListed), "another command");
        assert_eq!(ask(Report::Output, &[0, 0xA0, 7]), Err(Refused::NotListed), "cut short: which one is it?");
        assert_eq!(ask(Report::Output, &[0; 66]), Err(Refused::NotListed));
        let mut long = vec![0, 0xA0, 7, 1];
        long.resize(66, 0);
        assert_eq!(ask(Report::Output, &long), Err(Refused::NotListed), "too long");
        assert_eq!(ask(Report::Feature, &[0, 0xA0, 7, 1]), Err(Refused::NotListed), "sent another way");
        assert_eq!(ask(Report::Feature, &[5, 1, 2]), Ok(()));
        assert_eq!(ask(Report::Output, &[]), Err(Refused::NotListed));
    }

    #[test]
    fn stored_messages_are_counted() {
        // The general entry doesn't take the mark off the special one.
        let list = [message(Report::Output, "00", 65, false), message(Report::Output, "00 5A", 65, true)];
        let mut allowed = Allowed::new(&list, &[], true).unwrap();
        let start = Instant::now();
        for _ in 0..STORED_IN_A_ROW {
            assert_eq!(allowed.admit(Report::Output, &[0, 0x5A], start), Ok(()));
        }
        assert_eq!(allowed.admit(Report::Output, &[0, 0x5A], start), Err(Refused::TooManyStored));
        assert_eq!(allowed.admit(Report::Output, &[0, 0x01], start), Ok(()), "the others go on");
        // In a day never more than the plain rate and one burst.
        let mut sent = 0;
        for minute in 0..24 * 60 {
            if allowed.admit(Report::Output, &[0, 0x5A], start + Duration::from_secs(minute * 60)).is_ok() {
                sent += 1;
            }
        }
        assert!((130..=155).contains(&sent), "{sent} in a day");
    }

    #[test]
    fn a_speed_below_the_lowest_never_goes_out() {
        let fan = |id: &str, more: serde_json::Value| {
            let mut f = serde_json::json!({ "id": id, "name": id, "lowest": 40, "safe": [] });
            f.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            serde_json::from_value::<Fan>(f).unwrap()
        };
        let fans = [fan("pump", serde_json::json!({ "kind": "pump", "hands_back": true })), fan("fan", serde_json::json!({ "can_stop": true }))];
        let list: Vec<Message> = serde_json::from_value(serde_json::json!([
            { "report": "output", "starts": "00 A4 01", "length": 9, "speeds": [{ "fan": "pump", "at": 3 }] },
            { "report": "output", "starts": "00 A4 00", "length": 9, "speeds": [{ "fan": "fan", "at": 3, "full": 255 }] },
            { "report": "output", "starts": "00 A6", "length": 9, "speeds": [
                { "fan": "pump", "at": 2, "full": 1000, "hands_back": 65535 },
                { "fan": "fan", "at": 4, "full": 1000, "low_first": true }] },
            { "report": "output", "starts": "00 A4", "length": 12 },
            { "report": "output_control", "starts": "00 A4", "length": 12 }
        ]))
        .unwrap();
        list.iter().try_for_each(Message::check).unwrap();
        let mut allowed = Allowed::new(&list, &fans, true).unwrap();
        let mut ask = |d: &[u8]| allowed.admit(Report::Output, d, Instant::now());
        let slow = |f: &str| Err(Refused::TooSlow(f.into()));
        assert_eq!(ask(&[0, 0xA4, 1, 40]), Ok(()));
        // (The last entry takes this message too: it doesn't take the limit off it.)
        assert_eq!(ask(&[0, 0xA4, 1, 39]), slow("pump"));
        assert_eq!(ask(&[0, 0xA4, 1, 0]), slow("pump"), "a pump never stops");
        assert_eq!(ask(&[0, 0xA4, 1, 255]), slow("pump"), "who knows what that does");
        assert_eq!(ask(&[0, 0xA4, 1]), slow("pump"), "without the speed: the device reads 0");
        assert_eq!(ask(&[0, 0xA4]), Ok(()), "the fan, stopped, which it may be");
        let mut long = vec![0, 0xA4, 1, 5];
        long.resize(12, 0);
        assert_eq!(ask(&long), slow("pump"), "longer than its own entry, but another one takes it");
        assert_eq!((ask(&[0, 0xA4, 0, 0]), ask(&[0, 0xA4, 0, 102])), (Ok(()), Ok(())));
        assert_eq!(ask(&[0, 0xA4, 0, 60]), slow("fan"));
        let both = |pump: u16, fan: u16| [[0, 0xA6], pump.to_be_bytes(), fan.to_le_bytes()].concat();
        assert_eq!((ask(&both(400, 1000)), ask(&both(65535, 400))), (Ok(()), Ok(())));
        assert_eq!((ask(&both(300, 1000)), ask(&both(400, 300))), (slow("pump"), slow("fan")));
        assert_eq!(allowed.admit(Report::OutputControl, &[0, 0xA4, 1, 5], Instant::now()), slow("pump"), "the other way in");
        // One step below is no rounding when that is nothing.
        let mut slowest = fans.clone();
        slowest[0].lowest = 20.0;
        let mut coarse = list.clone();
        coarse[0].speeds[0].full = 4;
        let mut steps = Allowed::new(&coarse, &slowest, true).unwrap();
        assert_eq!(steps.admit(Report::Output, &[0, 0xA4, 1, 0], Instant::now()), slow("pump"));
        let mut left = Allowed::new(&list, &fans, false).unwrap();
        assert_eq!(left.admit(Report::Output, &[0, 0xA4, 1, 100], Instant::now()), Err(Refused::FansLeft));
        let frees = serde_json::json!([{ "report": "output", "starts": "00 A7", "length": 9, "frees": ["pump"] }]);
        let frees: Vec<Message> = serde_json::from_value(frees).unwrap();
        for (drives, answer) in [(true, Ok(())), (false, Err(Refused::FansLeft))] {
            let mut allowed = Allowed::new(&frees, &fans, drives).unwrap();
            assert_eq!(allowed.admit(Report::Output, &[0, 0xA7], Instant::now()), answer);
            assert!(allowed.makes_safe(Report::Output, &[0, 0xA7], "pump"));
            assert!(!allowed.makes_safe(Report::Output, &[0, 0xA7], "fan"));
        }
        assert!(Allowed::new(&list, &fans[..1], true).is_err(), "a fan the package doesn't have");
        let mut none = fans.clone();
        none[0].hands_back = false;
        assert!(Allowed::new(&list, &none, true).is_err(), "nothing takes the pump back");
        let mut zero = list[0].clone();
        zero.speeds[0].hands_back = Some(0);
        assert!(zero.check().is_err(), "0 is a stopped pump");
    }

    #[test]
    fn an_update_keeps_the_products_limits() {
        let fan: Fan = serde_json::from_value(serde_json::json!({ "id": "pump", "name": "Pump", "kind": "pump", "lowest": 40, "safe": [] })).unwrap();
        let usual: Vec<Message> = serde_json::from_value(serde_json::json!([
            { "report": "output", "starts": "00 A4 01", "length": 9, "speeds": [{ "fan": "pump", "at": 3 }] },
            { "report": "output", "starts": "00 5A", "length": 9, "stores": true },
            { "report": "output", "starts": "00 80", "length": 9 }
        ]))
        .unwrap();
        let wide = [message(Report::OutputControl, "00", 65, false)];
        let mut allowed = Allowed::updating(&wide, &usual, &[fan]).unwrap();
        let mut ask = |d: &[u8]| allowed.admit(Report::OutputControl, d, Instant::now());
        assert_eq!(ask(&[0, 0xB0]), Ok(()));
        assert_eq!(ask(&[0, 0xA4, 1, 100]), Err(Refused::FansLeft), "not even full speed");
        for _ in 0..STORED_IN_A_ROW {
            assert_eq!(ask(&[0, 0x5A]), Ok(()));
        }
        assert_eq!(ask(&[0, 0x5A]), Err(Refused::TooManyStored));
        assert_eq!(allowed.admit(Report::Output, &[0, 0x80], Instant::now()), Err(Refused::NotListed), "the usual list allows nothing");
        // The same, found before anything is sent.
        let hits = |starts: &str, length| message(Report::OutputControl, starts, length, false).may_be(&usual[0]).unwrap();
        assert!(hits("00", 65) && hits("00 ?? 01", 9) && hits("00 A4", 3) && hits("00 A4 01 05 06", 9));
        assert!(!hits("00", 2), "too short: the device reads 0");
        assert!(!hits("00 A4 00", 9) && !hits("01", 9) && !hits("00 B0", 65));
        assert!(!message(Report::Feature, "00", 65, false).may_be(&usual[0]).unwrap());
    }

    #[test]
    fn a_list_is_checked() {
        assert!(message(Report::Output, "00 a0 ??", 65, false).check().is_ok());
        for bad in ["", "?? 01", "0", "0x00", "00a0", "zz"] {
            assert!(message(Report::Output, bad, 65, false).check().is_err(), "{bad:?}");
        }
        assert!(message(Report::Output, "00 01 02", 2, false).check().is_err(), "shorter than its start");
        assert!(message(Report::Output, "00", MAX_LEN + 1, false).check().is_err());
        assert_eq!(bytes("00 ff").unwrap(), [0, 255]);
        assert!(bytes("00 ??").is_err());
    }

    #[test]
    fn data_with_a_limit_is_never_cut_short() {
        let fan = json!({ "id": "fan", "name": "Fan", "lowest": 20, "can_stop": true, "safe": [] });
        let fans = [serde_json::from_value(fan).unwrap()];
        let list = json!([{ "report": "data", "starts": "F0", "length": 3, "speeds": [{ "fan": "fan", "at": 1 }] },
                          { "report": "data", "starts": "FF D8", "length": MAX_DATA }, { "report": "data", "starts": "10", "length": 8 },
                          { "report": "output", "starts": "F0", "length": 8 }]);
        let list: Vec<Message> = serde_json::from_value(list).unwrap();
        list.iter().for_each(|m| m.check().unwrap());
        let mut a = Allowed::new(&list, &fans, true).unwrap();
        let mut ask = |r, d: &[u8]| a.admit(r, d, Instant::now());
        assert_eq!(ask(Report::Data, &[0xF0, 50, 0]), Ok(()));
        assert_eq!(ask(Report::Data, &[0xF0, 10, 0]), Err(Refused::TooSlow("Fan".into())));
        assert_eq!(ask(Report::Data, &[0xF0]), Err(Refused::NotWhole), "what comes next would be its speed");
        // Eight bytes to the device: this one would end early, and set the fan to 5 %.
        assert_eq!(ask(Report::Data, &[0x10, 1]), Err(Refused::NotWhole));
        assert_eq!(ask(Report::Data, &[0x10, 1, 2, 3, 4, 5, 6, 7]), Ok(()));
        let picture = [&[0xFF, 0xD8][..], &[7; 100_000]].concat();
        assert_eq!(ask(Report::Data, &picture), Err(Refused::NotWhole));
        assert_eq!(ask(Report::Output, &[0xF0, 10]), Ok(()), "a report is another message");
        assert_eq!(ask(Report::Output, &picture), Err(Refused::NotListed));
        let long = json!({ "report": "output", "starts": "F0", "length": 5000 });
        assert!(serde_json::from_value::<Message>(long).unwrap().check().unwrap_err().contains("4096"));
        // Two entries for the same bytes: which length does the device count to?
        let twins = |more: Value| -> Vec<Message> {
            serde_json::from_value(json!([{ "report": "data", "starts": "10", "length": 8 }, more])).unwrap()
        };
        let stored = twins(json!({ "report": "data", "starts": "10 5A", "length": 9, "stores": true }));
        let mut a = Allowed::new(&stored, &[], true).unwrap();
        for long in [8, 9] {
            let m = [&[0x10, 0x5A][..], &vec![0; long - 2]].concat();
            assert_eq!(a.admit(Report::Data, &m, Instant::now()), Err(Refused::NotWhole));
        }
        assert!(check_lengths(&stored, false).unwrap_err().contains("different lengths"));
        assert!(check_lengths(&list, false).is_ok() && check_lengths(&list[1..], true).is_ok());
        assert!(check_lengths(&list, true).unwrap_err().contains("4096"), "a slow port");
        assert!(check_lengths(&twins(json!({ "report": "data", "starts": "10 5A", "length": 8, "stores": true })), true).is_ok());
        assert!(check_lengths(&twins(json!({ "report": "data", "starts": "10", "length": 9 })), true).is_ok(), "no limits");
        // Without any limit on it, data may be shorter.
        let mut a = Allowed::new(&list[1..], &fans, true).unwrap();
        assert_eq!(a.admit(Report::Data, &picture, Instant::now()), Ok(()));
        assert_eq!(a.admit(Report::Data, &[0x10, 1], Instant::now()), Ok(()));
    }
}
