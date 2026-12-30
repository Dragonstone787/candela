//! The bridge chip's messages (section 4.2), what may go out ([`allowed`]), and the
//! exchanges of sections 6 and 7 over any [`Link`].
//!
//! [`Bridge::send`] is the only place where a message leaves, and the gate is asked
//! right before it. Nothing outside this file can name a register: reads are the
//! constants of [`Read`], the page selections a model's own [`Page`]s, the channel
//! selections the [`Channel`]s of a model's own table, and the bridge only lets
//! the selections out once the power supply said it is a model of section 6.3 that
//! fits its product id.

use super::wire;
use crate::corsair_guard::Guard;
use candela_core::{DeviceError, DeviceResult};
use std::time::{Duration, Instant};

/// What carries the bytes to the power supply's bridge and back: the serial port
/// Linux's own driver makes for it ([`super::Serial`]), or a way in to Silicon Labs'
/// parts ([`super::PipeLink`]: raw USB, or Silicon Labs' library on Windows).
pub(crate) trait Link: Send {
    /// Sends `bytes` whole.
    fn write(&mut self, bytes: &[u8]) -> DeviceResult<()>;
    /// What arrives within `timeout`, into `buf`; 0 when nothing does.
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize>;
    /// Drops what arrived and wasn't read.
    fn flush(&mut self) -> DeviceResult<()>;
    fn now(&self) -> Instant {
        Instant::now()
    }
    fn pause(&mut self, d: Duration) {
        std::thread::sleep(d);
    }
}

impl<T: Link + ?Sized> Link for Box<T> {
    fn write(&mut self, bytes: &[u8]) -> DeviceResult<()> {
        (**self).write(bytes)
    }
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        (**self).read(buf, timeout)
    }
    fn flush(&mut self) -> DeviceResult<()> {
        (**self).flush()
    }
    fn now(&self) -> Instant {
        (**self).now()
    }
    fn pause(&mut self, d: Duration) {
        (**self).pause(d);
    }
}

/// Section 8: how long an answer may take.
const ANSWER: Duration = Duration::from_millis(200);
/// Section 7, step 2: the set-up message's answer may take this long, and the
/// message goes out up to three times, this far apart.
const SET_UP_ANSWER: Duration = Duration::from_secs(2);
const SET_UP_TRIES: usize = 3;
const SET_UP_GAP: Duration = Duration::from_millis(7);
/// Section 6.4: the pauses of the newer family's reads.
const NEWER_GAP: Duration = Duration::from_millis(1);
/// How long the newer family may say "busy" before the read or selection is given
/// up. The description gives no limit: the reader's answer time.
const BUSY_MAX: Duration = ANSWER;
/// How long to wait for the lock other Corsair programs share (section 8).
const LOCK_WAIT_MS: u32 = 500;

/// The two families of section 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Family {
    /// `1C00` and `1C02`: the Corsair Link dongle and the AX1500i.
    Dongle,
    /// `1C11`, the AX1600i: the bridge is asked whether each transaction has
    /// finished (section 6.4).
    Newer,
}

/// The bridge's command bytes (section 4.2) and its forms Candela sends.
mod command {
    pub const VERSION: u8 = 0x00;
    pub const FETCH: u8 = 0x08;
    pub const SET_UP: u8 = 0x11;
    pub const STATUS: u8 = 0x12;
    pub const TRANSACTION: u8 = 0x13;
    /// Kinds of transaction.
    pub const WRITE_THEN_READ: u8 = 0x03;
    pub const WRITE_ONLY: u8 = 0x01;
    /// Section 4.2: device address 02, 100 kHz, nothing preloaded.
    pub const SET_UP_MESSAGE: [u8; 7] = [SET_UP, 0x02, 0x64, 0x00, 0x00, 0x00, 0x00];
    /// A read sends the register from memory place 6 (one byte) and puts the answer
    /// at place 7; a write sends register and value from place 4 (two bytes).
    pub const READ_FROM: [u8; 3] = [0x06, 0x01, 0x07];
    pub const WRITE_FROM: [u8; 2] = [0x04, 0x02];
    pub const ANSWER_AT: u8 = 0x07;
}

/// The registers of section 6.2 this driver reads, and the two it selects with,
/// which it reads back after each selection (section 5, 6.2).
pub(crate) mod reg {
    pub const PAGE: u8 = 0x00;
    pub const INPUT_VOLTAGE: u8 = 0x88;
    pub const INPUT_CURRENT: u8 = 0x89;
    pub const VOLTAGE: u8 = 0x8B;
    pub const CURRENT: u8 = 0x8C;
    pub const TEMPERATURE_1: u8 = 0x8D;
    pub const TEMPERATURE_2: u8 = 0x8E;
    pub const FAN: u8 = 0x90;
    pub const POWER: u8 = 0x96;
    pub const INPUT_POWER: u8 = 0x97;
    pub const MODEL: u8 = 0x9A;
    pub const FIRMWARE: u8 = 0x9B;
    pub const CHANNEL: u8 = 0xE7;
    pub const CHANNEL_CURRENT: u8 = 0xE8;
    pub const CHANNEL_POWER: u8 = 0xE9;
}

/// One register read: which register and how many bytes. Only the constants below
/// exist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Read {
    register: u8,
    len: u8,
}

impl Read {
    const fn word(register: u8) -> Self {
        Self { register, len: 2 }
    }

    pub(crate) const PAGE: Self = Self { register: reg::PAGE, len: 1 };
    pub(crate) const CHANNEL: Self = Self { register: reg::CHANNEL, len: 1 };
    pub(crate) const MODEL: Self = Self { register: reg::MODEL, len: 7 };
    pub(crate) const FIRMWARE: Self = Self { register: reg::FIRMWARE, len: 3 };
    pub(crate) const INPUT_VOLTAGE: Self = Self::word(reg::INPUT_VOLTAGE);
    pub(crate) const INPUT_CURRENT: Self = Self::word(reg::INPUT_CURRENT);
    pub(crate) const INPUT_POWER: Self = Self::word(reg::INPUT_POWER);
    pub(crate) const VOLTAGE: Self = Self::word(reg::VOLTAGE);
    pub(crate) const CURRENT: Self = Self::word(reg::CURRENT);
    pub(crate) const POWER: Self = Self::word(reg::POWER);
    pub(crate) const TEMPERATURE_1: Self = Self::word(reg::TEMPERATURE_1);
    pub(crate) const TEMPERATURE_2: Self = Self::word(reg::TEMPERATURE_2);
    pub(crate) const FAN: Self = Self::word(reg::FAN);
    pub(crate) const CHANNEL_CURRENT: Self = Self::word(reg::CHANNEL_CURRENT);
    pub(crate) const CHANNEL_POWER: Self = Self::word(reg::CHANNEL_POWER);

    /// How many bytes it gives.
    pub(crate) fn bytes(self) -> usize {
        usize::from(self.len)
    }
}

/// Every read the Corsair Link dongle (`1C00`) gets: section 7's round, the identity
/// and firmware, and the two selections read back. Not EE, not 8F (section 6.2).
const DONGLE_READS: [Read; 15] = [
    Read::PAGE,
    Read::CHANNEL,
    Read::MODEL,
    Read::FIRMWARE,
    Read::INPUT_VOLTAGE,
    Read::INPUT_CURRENT,
    Read::INPUT_POWER,
    Read::VOLTAGE,
    Read::CURRENT,
    Read::POWER,
    Read::TEMPERATURE_1,
    Read::TEMPERATURE_2,
    Read::FAN,
    Read::CHANNEL_CURRENT,
    Read::CHANNEL_POWER,
];

/// The AX1500i (`1C02`): the dongle's without 8D, which Corsair's own software never
/// reads on it (section 6.2).
const AX1500I_READS: [Read; 14] = [
    Read::PAGE,
    Read::CHANNEL,
    Read::MODEL,
    Read::FIRMWARE,
    Read::INPUT_VOLTAGE,
    Read::INPUT_CURRENT,
    Read::INPUT_POWER,
    Read::VOLTAGE,
    Read::CURRENT,
    Read::POWER,
    Read::TEMPERATURE_2,
    Read::FAN,
    Read::CHANNEL_CURRENT,
    Read::CHANNEL_POWER,
];

/// Section 6.4, what Candela reads on `1C11`: the reads that need no selection, the
/// pages' and the channels' (the lead's decision 1), and the two selections read
/// back. Not 8D, 8F, E9 or EE: Corsair's own software never reads them there.
const NEWER_READS: [Read; 13] = [
    Read::PAGE,
    Read::CHANNEL,
    Read::MODEL,
    Read::FIRMWARE,
    Read::INPUT_VOLTAGE,
    Read::INPUT_CURRENT,
    Read::INPUT_POWER,
    Read::VOLTAGE,
    Read::CURRENT,
    Read::POWER,
    Read::TEMPERATURE_2,
    Read::FAN,
    Read::CHANNEL_CURRENT,
];

/// The reads a power supply with product id `pid` may get; none for an id Candela
/// doesn't open.
fn reads_of(pid: u16) -> &'static [Read] {
    match pid {
        super::DONGLE => &DONGLE_READS,
        super::AX1500I => &AX1500I_READS,
        super::AX1600I => &NEWER_READS,
        _ => &[],
    }
}

/// The main pages (section 6.1): which rail the page registers show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    V12,
    V5,
    V3_3,
    /// The AX1500i and AX1600i only.
    Minus12,
    /// The AX1500i and AX1600i only.
    Standby5,
}

impl Page {
    fn number(self) -> u8 {
        match self {
            Page::V12 => 0,
            Page::V5 => 1,
            Page::V3_3 => 2,
            Page::Minus12 => 3,
            Page::Standby5 => 4,
        }
    }
}

/// Pages 0 to 2, and 0 to 4 (section 6.1).
const THREE_PAGES: [Page; 3] = [Page::V12, Page::V5, Page::V3_3];
const FIVE_PAGES: [Page; 5] = [Page::V12, Page::V5, Page::V3_3, Page::Minus12, Page::Standby5];

/// What a 12 V channel feeds (section 6.3), where a source matched it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Feeds {
    /// A GPU/CPU connector, counted from 1 (the AX1600i, by the reader's matching).
    GpuCpu(u8),
    /// The 24-pin connector (the AX1600i).
    Pin24,
    /// The SATA/PATA connectors (the AX1600i).
    SataPata,
    /// Not matched to a connector: shown by its number.
    Unmatched,
}

/// One 12 V channel of a model: the value register E7 takes for it, counted from 1
/// as Corsair's own software counts (section 6.3). Only the models' tables make
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Channel {
    index: u8,
    pub(crate) feeds: Feeds,
}

impl Channel {
    /// Its number, the value E7 takes.
    pub(crate) fn number(self) -> u8 {
        self.index
    }
}

/// Channels 1 to N, not matched to connectors.
const fn numbered<const N: usize>() -> [Channel; N] {
    let mut out = [Channel { index: 1, feeds: Feeds::Unmatched }; N];
    let mut i = 0;
    while i < N {
        out[i].index = i as u8 + 1;
        i += 1;
    }
    out
}

/// Section 6.3: 1 to 10 on the GPU/CPU connectors, 11 on the 24-pin, 12 on SATA/PATA.
const fn ax1600i() -> [Channel; 12] {
    let mut out = numbered::<12>();
    let mut i = 0;
    while i < 10 {
        out[i].feeds = Feeds::GpuCpu(i as u8 + 1);
        i += 1;
    }
    out[10].feeds = Feeds::Pin24;
    out[11].feeds = Feeds::SataPata;
    out
}

/// Section 6.3, each model's channels: the values E7 takes. The AX1500i's order is
/// likely the AX1600i's, but not checked, so its channels go by number; the AX760i
/// and AX860i get none. The AX1200i gets 1 to 9 only: under the owner's rule a
/// selection goes out only where a public open-source driver sends it, and 10's only
/// source on this model is a prototype without a licence (the lead's decision).
const AX1200I_CHANNELS: [Channel; 9] = numbered();
const AX1500I_CHANNELS: [Channel; 12] = numbered();
const AX1600I_CHANNELS: [Channel; 12] = ax1600i();

/// The models section 6.3 knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Model {
    Ax760i,
    Ax860i,
    Ax1200i,
    Ax1500i,
    Ax1600i,
}

impl Model {
    pub(crate) const ALL: [Model; 5] = [Model::Ax760i, Model::Ax860i, Model::Ax1200i, Model::Ax1500i, Model::Ax1600i];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Model::Ax760i => "AX760i",
            Model::Ax860i => "AX860i",
            Model::Ax1200i => "AX1200i",
            Model::Ax1500i => "AX1500i",
            Model::Ax1600i => "AX1600i",
        }
    }

    /// How its model text starts (section 2).
    fn starts(self) -> &'static str {
        match self {
            Model::Ax760i => "AX760",
            Model::Ax860i => "AX860",
            Model::Ax1200i => "AX1200",
            Model::Ax1500i => "AX1500",
            Model::Ax1600i => "AX1600",
        }
    }

    /// The product id its model text must come with (section 7, step 4): the
    /// dongle's for the three on it.
    fn pid(self) -> u16 {
        match self {
            Model::Ax1500i => super::AX1500I,
            Model::Ax1600i => super::AX1600I,
            _ => super::DONGLE,
        }
    }

    pub(crate) fn family(self) -> Family {
        match self {
            Model::Ax1600i => Family::Newer,
            _ => Family::Dongle,
        }
    }

    /// Its main pages (section 6.1).
    pub(crate) fn pages(self) -> &'static [Page] {
        match self {
            Model::Ax1500i | Model::Ax1600i => &FIVE_PAGES,
            _ => &THREE_PAGES,
        }
    }

    pub(crate) fn channels(self) -> &'static [Channel] {
        match self {
            Model::Ax760i | Model::Ax860i => &[],
            Model::Ax1200i => &AX1200I_CHANNELS,
            Model::Ax1500i => &AX1500I_CHANNELS,
            Model::Ax1600i => &AX1600I_CHANNELS,
        }
    }
}

/// What the model text says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Said {
    /// One of the five models of section 2, and the one its product id is for.
    Model(Model),
    /// Text, but not one of those (or not for this product id): an unknown model.
    Other(String),
}

/// The model text of an answer to [`Read::MODEL`] from a power supply with product id
/// `pid`. `None` when it isn't plain text.
pub(crate) fn said(pid: u16, answer: &[u8]) -> Option<Said> {
    let bytes: Vec<u8> = answer.iter().copied().take_while(|&b| b != 0).collect();
    if bytes.is_empty() || !bytes.iter().all(|b| (0x20..=0x7E).contains(b)) {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?.trim().to_string();
    if text.is_empty() {
        return None;
    }
    // A model whose text doesn't fit the product id is no model of the table: the
    // channels it would be sent are another model's (the builder's choice).
    Some(
        Model::ALL
            .into_iter()
            .find(|m| text.starts_with(m.starts()) && m.pid() == pid)
            .map_or(Said::Other(text), Said::Model),
    )
}

/// What came back for a set-up, a transaction or a status question (section 4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ack {
    Done,
    Busy,
    Failed,
}

fn ack(data: &[u8]) -> Ack {
    match data {
        [] | [0x00] => Ack::Done,
        [0x80] => Ack::Busy,
        // Another status byte, or more than one: the description knows none.
        _ => Ack::Failed,
    }
}

/// The first bytes of a message, for errors and the log.
fn head(data: &[u8]) -> String {
    let bytes: Vec<String> = data.iter().take(8).map(|b| format!("{b:02X}")).collect();
    format!("{} ({} bytes)", bytes.join(" "), data.len())
}

/// The allow-list (sections 6 and 11): whether `data` (before coding) may go out to a
/// power supply with product id `pid` that said it is `model` (`None`: not yet, or a
/// model the table doesn't have). It lets through the set-up message, the reads of
/// that id and their fetches (8D on `1C00` only, E9 on the dongle family only), the
/// bridge version (dongle family) and the status question (newer family), and, to a
/// model of section 6.3 whose product id is `pid` only, the two selections: one of
/// the model's main pages (0 to 2, or 0 to 4 on the AX1500i and AX1600i), and a
/// channel of the model's table. Nothing goes to an id Candela doesn't open.
/// Everything else is refused, every row of section 11 among it.
pub(crate) fn allowed(pid: u16, model: Option<Model>, data: &[u8]) -> Result<(), String> {
    use command::*;
    let reads = reads_of(pid);
    let refused = || Err(format!("refused to send {}: not on the allow-list of section 6", head(data)));
    let Some(family) = super::family_of(pid) else {
        return refused();
    };
    let ok = match *data {
        [SET_UP, ..] => data == SET_UP_MESSAGE.as_slice(),
        [VERSION] => family == Family::Dongle,
        [STATUS] => family == Family::Newer,
        [TRANSACTION, WRITE_THEN_READ, a, b, c, n, r] => {
            [a, b, c] == READ_FROM && reads.iter().any(|x| (x.register, x.len) == (r, n))
        }
        [FETCH, ANSWER_AT, n] => reads.iter().any(|x| x.len == n),
        [TRANSACTION, WRITE_ONLY, a, b, register, value] if [a, b] == WRITE_FROM => match model {
            Some(m) if m.pid() == pid && register == reg::PAGE => m.pages().iter().any(|p| p.number() == value),
            Some(m) if m.pid() == pid && register == reg::CHANNEL => m.channels().iter().any(|c| c.index == value),
            _ => false,
        },
        _ => false,
    };
    if ok { Ok(()) } else { refused() }
}

/// Why a message's exchange gave nothing to use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Miss {
    /// A damaged answer, or one that says the transaction failed (section 5).
    Failed,
    /// Another program kept the lock Corsair programs share (Windows).
    Busy,
}

/// What a read or a selection gave: its value, or why not. A missing answer is
/// [`DeviceError::Timeout`].
pub(crate) type Got<T> = DeviceResult<Result<T, Miss>>;

/// The lock other Corsair programs share (section 8): [`Guard`], or a test's.
pub(crate) trait Shared: Send {
    /// Held until what it gives is dropped; `None` when another program kept it all
    /// of `timeout_ms`.
    fn hold(&self, timeout_ms: u32) -> Option<Box<dyn std::any::Any>>;
}

impl Shared for Guard {
    fn hold(&self, timeout_ms: u32) -> Option<Box<dyn std::any::Any>> {
        self.lock(timeout_ms).map(|held| Box::new(held) as Box<dyn std::any::Any>)
    }
}

/// The bridge of one power supply, set up, over its link.
pub(crate) struct Bridge<L> {
    link: L,
    /// Its product id: the gate goes by it.
    pid: u16,
    family: Family,
    /// What it said it is: until then (and for a model the table doesn't have) no
    /// selection goes out.
    model: Option<Model>,
    lock: Box<dyn Shared>,
    /// The shared lock is held now, for a group of messages ([`Bridge::locked`]).
    held: bool,
}

impl<L: Link> Bridge<L> {
    /// Section 7, steps 1 and 2: the input emptied, then the set-up message, sent up to
    /// three times. [`DeviceError::Timeout`]: no answer to any.
    pub(crate) fn start(link: L, pid: u16, lock: Box<dyn Shared>) -> DeviceResult<Self> {
        let Some(family) = super::family_of(pid) else {
            return Err(DeviceError::Protocol(format!("{pid:04X} isn't a power supply Candela reads")));
        };
        let mut b = Self {
            link,
            pid,
            family,
            model: None,
            lock,
            held: false,
        };
        b.link.flush()?;
        let mut last = None;
        for i in 0..SET_UP_TRIES {
            if i > 0 {
                b.link.pause(SET_UP_GAP);
            }
            match b.locked(|b| b.exchange(&command::SET_UP_MESSAGE, SET_UP_ANSWER)) {
                Ok(Ok(a)) if ack(&a) == Ack::Done => return Ok(b),
                Ok(Ok(_)) => last = Some(Miss::Failed),
                Ok(Err(m)) => last = Some(m),
                Err(DeviceError::Timeout) => {}
                Err(e) => return Err(e),
            }
        }
        Err(match last {
            None => DeviceError::Timeout,
            Some(Miss::Busy) => {
                DeviceError::Io("another program kept the lock Corsair programs share".into())
            }
            Some(Miss::Failed) => {
                DeviceError::Protocol("the bridge didn't take the set-up message".into())
            }
        })
    }

    pub(crate) fn family(&self) -> Family {
        self.family
    }

    #[cfg(test)]
    pub(crate) fn model(&self) -> Option<Model> {
        self.model
    }

    /// The only place where a message leaves: the gate, then what is left over from
    /// before dropped, then the coded bytes.
    fn send(&mut self, data: &[u8]) -> DeviceResult<()> {
        allowed(self.pid, self.model, data).map_err(DeviceError::Protocol)?;
        self.link.flush()?;
        self.link.write(&wire::encode(data))
    }

    /// The answer to the last message, within `wait`: its data bytes, or
    /// [`Miss::Failed`] for a damaged one (the input is emptied then).
    fn answer(&mut self, wait: Duration) -> Got<Vec<u8>> {
        let deadline = self.link.now() + wait;
        let mut frame = Vec::new();
        let mut buf = [0u8; wire::FRAME_MAX];
        loop {
            let left = deadline.saturating_duration_since(self.link.now());
            if left.is_zero() {
                if frame.is_empty() {
                    return Err(DeviceError::Timeout);
                }
                // Part of an answer, and no end.
                self.link.flush()?;
                return Ok(Err(Miss::Failed));
            }
            let n = self.link.read(&mut buf, left)?;
            for &b in &buf[..n] {
                frame.push(b);
                if b == wire::END || frame.len() >= wire::FRAME_MAX {
                    return Ok(match wire::decode(&frame) {
                        Some(data) => Ok(data),
                        None => {
                            self.link.flush()?;
                            Err(Miss::Failed)
                        }
                    });
                }
            }
        }
    }

    fn exchange(&mut self, data: &[u8], wait: Duration) -> Got<Vec<u8>> {
        self.send(data)?;
        self.answer(wait)
    }

    /// Runs `f` holding the lock other Corsair programs share (section 8): one hold for
    /// all `f` sends; inside a group that holds it already, no other.
    fn locked<T>(&mut self, f: impl FnOnce(&mut Self) -> Got<T>) -> Got<T> {
        if self.held {
            return f(self);
        }
        let Some(_hold) = self.lock.hold(LOCK_WAIT_MS) else {
            return Ok(Err(Miss::Busy));
        };
        self.held = true;
        let got = f(self);
        self.held = false;
        got
    }

    /// A transaction's acknowledgement.
    fn acknowledged(&mut self, data: &[u8]) -> Got<Ack> {
        Ok(self.exchange(data, ANSWER)?.map(|a| ack(&a)))
    }

    /// The bridge's version, major and minor (section 4.2; dongle family).
    pub(crate) fn version(&mut self) -> Got<(u8, u8)> {
        let got = self.locked(|b| b.exchange(&[command::VERSION], ANSWER))?;
        Ok(got.and_then(|a| match a[..] {
            [_, v] => Ok((v >> 4, v & 0x0F)),
            _ => Err(Miss::Failed),
        }))
    }

    /// One whole read under one lock (sections 6.1, 6.4 and 8): the transaction, for the
    /// newer family the status until it isn't busy, then the bytes fetched.
    pub(crate) fn read(&mut self, r: Read) -> Got<Vec<u8>> {
        self.locked(|b| match b.family {
            Family::Dongle => b.dongle_read(r),
            Family::Newer => b.newer_read(r),
        })
    }

    fn transaction(r: Read) -> [u8; 7] {
        use command::*;
        let [a, b, c] = READ_FROM;
        [TRANSACTION, WRITE_THEN_READ, a, b, c, r.len, r.register]
    }

    fn fetch(&mut self, r: Read) -> Got<Vec<u8>> {
        let got = self.exchange(&[command::FETCH, command::ANSWER_AT, r.len], ANSWER)?;
        Ok(got.and_then(|a| if a.len() == r.bytes() { Ok(a) } else { Err(Miss::Failed) }))
    }

    fn dongle_read(&mut self, r: Read) -> Got<Vec<u8>> {
        // "Busy" isn't described for this family: the reading is skipped.
        match self.acknowledged(&Self::transaction(r))? {
            Ok(Ack::Done) => self.fetch(r),
            Ok(_) => Ok(Err(Miss::Failed)),
            Err(m) => Ok(Err(m)),
        }
    }

    /// Section 6.4: `12` after a transaction, until the bridge says it isn't busy.
    fn finished(&mut self) -> Got<()> {
        let since = self.link.now();
        loop {
            self.link.pause(NEWER_GAP);
            match self.acknowledged(&[command::STATUS])? {
                Ok(Ack::Done) => return Ok(Ok(())),
                Ok(Ack::Busy) if self.link.now().duration_since(since) < BUSY_MAX => {}
                Ok(_) | Err(_) => return Ok(Err(Miss::Failed)),
            }
        }
    }

    fn newer_read(&mut self, r: Read) -> Got<Vec<u8>> {
        match self.acknowledged(&Self::transaction(r))? {
            Ok(Ack::Done | Ack::Busy) => {}
            Ok(Ack::Failed) | Err(_) => return Ok(Err(Miss::Failed)),
        }
        if let Err(m) = self.finished()? {
            return Ok(Err(m));
        }
        self.link.pause(NEWER_GAP);
        let got = self.fetch(r);
        self.link.pause(NEWER_GAP);
        got
    }

    /// Writes one byte to one of the two selection registers: on the newer family with
    /// `12` after it (section 6.4). `Ok` when it was acknowledged.
    fn select(&mut self, register: u8, value: u8) -> Got<()> {
        use command::*;
        let [a, b] = WRITE_FROM;
        let message = [TRANSACTION, WRITE_ONLY, a, b, register, value];
        self.locked(|bridge| {
            let ack = bridge.acknowledged(&message)?;
            match (bridge.family, ack) {
                (Family::Dongle, Ok(Ack::Done)) => Ok(Ok(())),
                (Family::Newer, Ok(Ack::Done | Ack::Busy)) => bridge.finished(),
                (_, Err(m)) => Ok(Err(m)),
                _ => Ok(Err(Miss::Failed)),
            }
        })
    }

    /// Writes `value` to a selection register and reads it back (sections 5 and
    /// 6.2): `Ok` only when it reads back as written.
    fn select_and_check(&mut self, register: u8, back: Read, value: u8) -> Got<()> {
        if let Err(m) = self.select(register, value)? {
            return Ok(Err(m));
        }
        let got = self.read(back)?;
        Ok(got.and_then(|v| if v[0] == value { Ok(()) } else { Err(Miss::Failed) }))
    }

    /// Selects main page `p` and reads the page register back (section 5): only a page
    /// that reads back is trusted. A page the model hasn't is refused by the gate.
    pub(crate) fn select_page(&mut self, p: Page) -> Got<()> {
        self.on_page(p, |_| Ok(()))
    }

    /// Selects main page `p`, reads it back and, when it reads back, runs `then` (that
    /// page's reads), all under one hold of the shared lock (section 8): another
    /// program can't select another page in between. `Ok` when it read back.
    pub(crate) fn on_page(&mut self, p: Page, then: impl FnOnce(&mut Self) -> DeviceResult<()>) -> Got<()> {
        self.locked(|b| match b.select_and_check(reg::PAGE, Read::PAGE, p.number())? {
            Ok(()) => then(b).map(Ok),
            Err(m) => Ok(Err(m)),
        })
    }

    /// Reads the page register back, which must still be main page 0 (a channel's
    /// readings are page 0's, section 6.2): otherwise nothing is written. Then
    /// selects 12 V channel `c` (section 6.3) of the model it said it is, reads
    /// register E7 back (section 7, step 2) and runs `then` (the channel's reads), all
    /// under one hold of the shared lock. A channel of another model's table is
    /// refused by the gate.
    pub(crate) fn on_channel(&mut self, c: Channel, then: impl FnOnce(&mut Self) -> DeviceResult<()>) -> Got<()> {
        self.locked(|b| {
            // A channel's readings are page 0's: no channel is written on another page.
            match b.read(Read::PAGE)? {
                Ok(v) if v[0] == Page::V12.number() => {}
                Ok(_) => return Ok(Err(Miss::Failed)),
                Err(m) => return Ok(Err(m)),
            }
            if let Err(m) = b.select_and_check(reg::CHANNEL, Read::CHANNEL, c.index)? {
                return Ok(Err(m));
            }
            then(b).map(Ok)
        })
    }

    #[cfg(test)]
    pub(crate) fn select_channel(&mut self, c: Channel) -> Got<()> {
        self.on_channel(c, |_| Ok(()))
    }

    /// Section 7, step 4: the model text, which a power supply with product id `pid`
    /// must answer with one of the five models before any selection goes out.
    pub(crate) fn identify(&mut self, pid: u16) -> Got<Said> {
        let got = self.read(Read::MODEL)?;
        let said = got.and_then(|a| said(pid, &a).ok_or(Miss::Failed));
        if let Ok(Said::Model(m)) = said {
            self.model = Some(m);
        }
        Ok(said)
    }

    /// The firmware revision a.b.c (register 9B).
    pub(crate) fn firmware(&mut self) -> Got<String> {
        let got = self.read(Read::FIRMWARE)?;
        Ok(got.map(|v| format!("{}.{}.{}", v[0], v[1], v[2])))
    }

    /// Sends any bytes through the one way out, for the gate's tests.
    #[cfg(test)]
    pub(crate) fn send_raw(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.send(data)
    }

    #[cfg(test)]
    pub(crate) fn set_model(&mut self, model: Option<Model>) {
        self.model = model;
    }
}
