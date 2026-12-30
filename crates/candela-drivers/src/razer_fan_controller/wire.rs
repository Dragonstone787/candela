//! The controller's messages (sections 4 to 6), and the allow-list: nothing but
//! these leaves the driver.

/// A message with the leading 00 hidapi wants for a device without report ids.
pub(super) const LEN: usize = 91;
pub(super) const PORTS: usize = 8;
/// The firmware raises anything from 1 to 32 % to this. 0 stops the fan, and
/// nothing would start it again after a crash, so Candela never sends less.
pub(super) const LOWEST: u8 = 33;

const AT_STATUS: usize = 1;
const AT_NUMBER: usize = 2;
const AT_LEN: usize = 6;
const AT_COMMAND: usize = 7;
const AT_DATA: usize = 9;
const AT_CHECK: usize = 89;

/// Message numbers run from 0 to 31.
pub(super) const NUMBERS: u8 = 32;
/// The ports are 5 to 12 in the messages.
const FIRST_PORT: u8 = 5;
/// The mode in which a port runs the duty it is given: the only one Candela sets
/// (section 11 forbids the controller's own three).
const FIXED_DUTY: u8 = 0x04;

/// What Candela asks of the controller: all of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    Firmware,
    Serial,
    /// What is plugged into each port.
    Connected,
    /// Puts a port (0 to 7) on a fixed duty.
    FixedDuty(u8),
    /// A port's duty, percent.
    Duty(u8, u8),
    /// A port's speed.
    Speed(u8),
}

impl Ask {
    /// The command and its payload, padded to its length.
    fn parts(self) -> ([u8; 2], Vec<u8>) {
        let (command, len, data): ([u8; 2], usize, Vec<u8>) = match self {
            Ask::Firmware => ([0x00, 0x87], 0x04, vec![]),
            Ask::Serial => ([0x00, 0x82], 0x10, vec![]),
            Ask::Connected => ([0x00, 0xB5], 0x50, vec![]),
            Ask::FixedDuty(p) => ([0x0D, 0x02], 0x04, vec![1, p + FIRST_PORT, FIXED_DUTY]),
            Ask::Duty(p, duty) => ([0x0D, 0x0D], 0x03, vec![1, p + FIRST_PORT, duty]),
            Ask::Speed(p) => ([0x0D, 0x81], 0x06, vec![1, p + FIRST_PORT]),
        };
        let mut data = data;
        data.resize(len, 0);
        (command, data)
    }

    pub(super) fn message(self, number: u8) -> [u8; LEN] {
        let (command, data) = self.parts();
        let mut m = [0u8; LEN];
        m[AT_NUMBER] = number;
        m[AT_LEN] = data.len() as u8;
        m[AT_COMMAND..AT_COMMAND + 2].copy_from_slice(&command);
        m[AT_DATA..AT_DATA + data.len()].copy_from_slice(&data);
        m[AT_CHECK] = check(&m);
        m
    }

    /// Every message Candela may send, but for its number.
    fn all() -> impl Iterator<Item = Ask> {
        let ports = 0..PORTS as u8;
        [Ask::Firmware, Ask::Serial, Ask::Connected]
            .into_iter()
            .chain(ports.flat_map(|p| {
                [Ask::FixedDuty(p), Ask::Speed(p)]
                    .into_iter()
                    .chain((LOWEST..=100).map(move |d| Ask::Duty(p, d)))
            }))
    }
}

/// Exclusive-or of bytes 3 to 88 (of a whole message).
pub(super) fn check(m: &[u8]) -> u8 {
    m[3..AT_CHECK].iter().fold(0, |x, b| x ^ b)
}

/// The allow-list, asked right before the only write.
pub(super) fn allowed(m: &[u8]) -> Result<(), String> {
    let number = m.get(AT_NUMBER).copied().unwrap_or(NUMBERS);
    if number < NUMBERS && Ask::all().any(|ask| ask.message(number) == m) {
        return Ok(());
    }
    Err(format!(
        "not one of the fan controller's messages: {:02X?} ({} bytes)",
        &m[..m.len().min(12)],
        m.len()
    ))
}

/// What one read of the answer says about a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Answer {
    /// Another message's, or still working: read again.
    NotYet,
    Done(Vec<u8>),
    /// It failed or timed out in the controller: worth a second try.
    Failed,
    /// The controller doesn't take it: no second try.
    Invalid,
}

/// What `got` says about `request`. One with a wrong check value is damaged, and
/// counts as none (third check, question 8): it could give a wrong speed or list of
/// fans.
pub(super) fn answer(request: &[u8; LEN], got: &[u8]) -> Answer {
    let ours = got.len() == LEN
        && got[AT_CHECK] == check(got)
        && got[AT_NUMBER] == request[AT_NUMBER]
        && got[AT_COMMAND..AT_DATA] == request[AT_COMMAND..AT_DATA];
    if !ours {
        return Answer::NotYet;
    }
    match got[AT_STATUS] {
        0x02 => Answer::Done(got[AT_DATA..AT_CHECK].to_vec()),
        0x03 | 0x04 => Answer::Failed,
        0x05 => Answer::Invalid,
        // 01: working on it; 00: the request itself, not looked at yet.
        _ => Answer::NotYet,
    }
}

/// What is plugged into a port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Plugged {
    Nothing,
    /// Its speed can be set.
    FourWire,
    /// Its speed can only be read.
    ThreeWire,
}

/// The ports of a "fans connected" answer; `None` when it isn't one.
pub(super) fn connected(data: &[u8]) -> Option<[Plugged; PORTS]> {
    let ports = data.strip_prefix(&[0x05, PORTS as u8])?;
    let mut out = [Plugged::Nothing; PORTS];
    for (port, &b) in out.iter_mut().zip(ports.get(..PORTS)?) {
        *port = match b {
            1 => Plugged::FourWire,
            2 => Plugged::ThreeWire,
            // An unknown value counts as nothing: no duty goes to such a port.
            _ => Plugged::Nothing,
        };
    }
    Some(out)
}

/// A port's speed, high byte first.
pub(super) fn rpm(data: &[u8]) -> Option<u32> {
    let bytes: [u8; 4] = data.get(2..6)?.try_into().ok()?;
    Some(u32::from_be_bytes(bytes))
}
