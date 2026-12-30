//! The link to the board: every request goes out through [`Port::send`], the one
//! write, past the gate; every reply is matched to its request by its first bytes
//! (section 5), skipping reports that belong to something else.
//!
//! Every write to the board, the lighting's and the keys' ([`Port::for_keys`]), and
//! every report read from it go through one watched handle ([`Watched`]): a report that
//! answers no request of Candela's is another program's, and after one Candela sends
//! nothing for a while (section 14, question 18).
//!
//! The values each set that went out wrote are kept ([`Port::sent`]): what the board shows
//! as far as Candela's own requests tell.

use super::gate::{Gate, SET, VERSION, VIAL, VIAL_READ};
use crate::hid_util::{HidIo, classify};
use crate::qmk_guard::{Pauses, Watched};
#[cfg(test)]
use crate::qmk_guard::Watch;
use candela_core::{DeviceError, DeviceResult};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Bytes in every request and reply, without hidapi's report-number byte.
pub(super) const REPORT_LEN: usize = 32;
/// Byte 0 of a reply when the firmware has no handler for the request (section 5).
pub(super) const UNHANDLED: u8 = 0xFF;
/// How long a reply may take (section 8).
pub(super) const REPLY_TIMEOUT: Duration = Duration::from_millis(100);
/// At most this many reports are dropped in a row: those queued before the first
/// request, or other reports between a request and its reply.
pub(super) const DRAIN_MAX: usize = 64;

/// A reply, as hidapi returns it: 32 bytes, no report number.
pub(super) type Reply = [u8; REPORT_LEN];

/// Which reply bytes tell that a report answers a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Matching {
    /// Byte 0 is the request's command, or FF; bytes 1 to `n` come back as sent:
    /// the argument bytes the firmware doesn't write (section 5).
    Kept(usize),
    /// The Vial read, whose reply writes bytes 0 to 12 (byte 0 included, so the
    /// command can't be matched): bytes 13 on come back as sent, and byte 12 is the
    /// VialRGB flag, 00 or 01 (section 14, question 11).
    VialRead,
}

/// One request: its 32 bytes, padded with 00, and how its reply is recognised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Request {
    pub bytes: Reply,
    matching: Matching,
}

impl Request {
    fn new(start: &[u8], matching: Matching) -> Self {
        let mut bytes = [0u8; REPORT_LEN];
        bytes[..start.len()].copy_from_slice(start);
        Self { bytes, matching }
    }

    /// The protocol-version read, `01` (4.1).
    pub(super) fn version() -> Self {
        Self::new(&[VERSION], Matching::Kept(0))
    }

    /// A channel request of protocol 11 to 13 (4.2): command, channel, value
    /// number, then the value bytes. The reply keeps channel and value number.
    pub(super) fn channel(cmd: u8, channel: u8, value: u8, bytes: &[u8]) -> Self {
        let mut start = vec![cmd, channel, value];
        start.extend_from_slice(bytes);
        Self::new(&start, Matching::Kept(2))
    }

    /// A request of protocol 9 or VialRGB (4.3, 4.4): command, value number or
    /// sub-command, then its bytes. The reply keeps byte 1.
    pub(super) fn short(cmd: u8, value: u8, bytes: &[u8]) -> Self {
        let mut start = vec![cmd, value];
        start.extend_from_slice(bytes);
        Self::new(&start, Matching::Kept(1))
    }

    /// The Vial read, `FE 00` (section 6).
    pub(super) fn vial_read() -> Self {
        Self::new(&[VIAL, VIAL_READ], Matching::VialRead)
    }

    /// For a set: the bytes that tell what it sets (those its reply keeps), and its value
    /// bytes.
    fn sets(&self) -> Option<(&[u8], &[u8])> {
        match self.matching {
            Matching::Kept(n) if n > 0 && self.bytes[0] == SET => {
                Some((&self.bytes[1..=n], &self.bytes[n + 1..]))
            }
            _ => None,
        }
    }

    /// Whether `reply` answers this request.
    pub(super) fn answered_by(&self, reply: &Reply) -> bool {
        match self.matching {
            Matching::Kept(n) => {
                (reply[0] == self.bytes[0] || reply[0] == UNHANDLED)
                    && reply[1..=n] == self.bytes[1..=n]
            }
            Matching::VialRead => reply[12] <= 1 && reply[13..] == self.bytes[13..],
        }
    }
}

/// The bytes as hex, for logs and messages.
pub(super) fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The board's HID handle behind the gate.
pub(super) struct Port<I> {
    link: Watched<I>,
    /// What may go out ([`Gate`]).
    pub gate: Gate,
    timeout: Duration,
    /// The value bytes of the last set that went out, by the bytes that tell what it sets
    /// (those its reply keeps: the channel and value number, or the value number).
    sent: HashMap<Vec<u8>, Vec<u8>>,
}

impl<I: HidIo> Port<I> {
    pub(super) fn new(io: I, gate: Gate) -> Self {
        Self {
            link: Watched::new(io),
            gate,
            timeout: REPLY_TIMEOUT,
            sent: HashMap::new(),
        }
    }

    /// Keeps the end of each pause for the handles opened after this one on `path`; a
    /// pause the handle before began goes on ([`Pauses`]).
    pub(super) fn at(mut self, path: &str, pauses: Pauses) -> Self {
        self.link = self.link.at(path, pauses);
        self
    }

    /// What the last set that went out like `req` wrote: its value bytes, zeros after.
    pub(super) fn sent(&self, req: &Request) -> Option<&[u8]> {
        let (what, _) = req.sets()?;
        self.sent.get(what).map(Vec::as_slice)
    }

    /// Counts the replies to these commands too ([`crate::qmk_guard::KEYCHRONS_OWN`]).
    pub(super) fn also_counting(mut self, commands: &'static [u8]) -> Self {
        self.link = self.link.also_counting(commands);
        self
    }

    /// The board's handle for its keys, whose requests have an allow-list of their own
    /// ([`crate::via_keymap`]), watched as the lighting's are.
    pub(super) fn for_keys(&mut self) -> &mut Watched<I> {
        &mut self.link
    }

    /// Whether another program uses the board, so that Candela sends nothing now.
    pub(super) fn quiet(&self) -> bool {
        self.link.quiet()
    }

    /// Reads without waiting what is already there ([`Watched::listen`]).
    pub(super) fn listen(&mut self) {
        self.link.listen();
    }

    /// Whether a request was held back because another program uses the board.
    pub(super) fn take_held(&mut self) -> bool {
        self.link.take_held()
    }

    /// The opening is given up for another program ([`Watched::give_up`]).
    pub(super) fn give_up(&mut self) {
        self.gate = Gate::Closed;
        self.link.give_up();
    }

    /// The opening went through ([`Watched::opened`]).
    pub(super) fn opened(&mut self) {
        self.link.opened();
    }

    /// Waits, sending nothing, for the end of a pause, at most `most` ([`Watched::wait_quiet`]).
    pub(super) fn wait_quiet(&mut self, most: Duration) -> bool {
        self.link.wait_quiet(most)
    }

    /// The time on the watch's clock.
    pub(super) fn now(&self) -> Instant {
        self.link.watch.clock.now()
    }

    #[cfg(test)]
    pub(super) fn watch(&mut self) -> &mut Watch {
        &mut self.link.watch
    }

    /// Readies the handle for Candela's first request ([`Watched::ready`]): during a pause
    /// that the handle before began nothing is read or sent; otherwise the input reports
    /// queued are dropped (section 3; at most [`DRAIN_MAX`]), as after a reconnect they may
    /// be late replies to the handle before, and the opening listens for a moment.
    /// Everything after them counts. How many were dropped; an error while another program
    /// uses the board.
    pub(super) fn ready(&mut self) -> DeviceResult<usize> {
        self.link.ready(DRAIN_MAX)
    }

    /// The one write to the board's lighting: the request goes out only if the gate allows it.
    fn send(&mut self, req: &Request) -> DeviceResult<()> {
        let mut out = [0u8; REPORT_LEN + 1];
        out[1..].copy_from_slice(&req.bytes);
        if let Err(why) = self.gate.check(&out) {
            tracing::warn!("via: refused {}: {why}", hex(trimmed(&req.bytes)));
            return Err(DeviceError::Protocol(format!(
                "Candela refused to send {}: {why}",
                hex(trimmed(&req.bytes))
            )));
        }
        self.link.write(&out).map_err(classify)?;
        if let Some((what, value)) = req.sets() {
            self.sent.insert(what.to_vec(), value.to_vec());
        }
        Ok(())
    }

    /// Waits for the reply to `req`, skipping other reports, for at most the
    /// reply timeout.
    fn reply_to(&mut self, req: &Request) -> DeviceResult<Reply> {
        let deadline = Instant::now() + self.timeout;
        let mut buf = [0u8; REPORT_LEN];
        for _ in 0..=DRAIN_MAX {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let wait = i32::try_from(left.as_millis().max(1)).unwrap_or(i32::MAX);
            let n = match self.link.read_timeout(&mut buf, wait) {
                Ok(n) => n,
                Err(DeviceError::Timeout) => break,
                Err(e) => return Err(classify(e)),
            };
            if n >= REPORT_LEN && req.answered_by(&buf) {
                return Ok(buf);
            }
            tracing::trace!(
                "via: skipped a report that isn't the reply: {}",
                hex(&buf[..n.min(REPORT_LEN)])
            );
        }
        Err(DeviceError::Timeout)
    }

    /// Sends `req` and returns its reply (which may say FF: not handled).
    pub(super) fn ask(&mut self, req: &Request) -> DeviceResult<Reply> {
        self.send(req)?;
        self.reply_to(req)
    }

    /// [`Port::ask`], sent once more if no reply comes (the version read, section
    /// 7, Open, step 5). `None` when neither try got one.
    pub(super) fn ask_twice(&mut self, req: &Request) -> DeviceResult<Option<Reply>> {
        for _ in 0..2 {
            match self.ask(req) {
                Ok(reply) => return Ok(Some(reply)),
                Err(DeviceError::Timeout) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }
}

/// The request without its trailing zeros, for messages (at least 3 bytes).
fn trimmed(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    &bytes[..end.max(3).min(bytes.len())]
}
