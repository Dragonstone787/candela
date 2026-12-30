//! The power supplies' messages (sections 3, 4.1, 5.1 and 6.1 of the description),
//! the allow-list every write passes, and the formats of the values.
//!
//! A request is one 64-byte output report without a report id, written as 65 bytes
//! with the absent id 00 in front; an answer is one 64-byte input report. Byte 0 of
//! a request says what it is (03 a read, 02 a write, FE the wake-up message), byte 1
//! names the register (03 in the wake-up message), byte 2 is the rail number in the
//! rail selection and 00 otherwise, and the rest is zeros.
//!
//! [`check`] is the allow-list. It lets through the three kinds of message section 1
//! allows, each exactly as section 6.1 shapes it: the wake-up message `FE 03 00`, the
//! rail selection `02 00 rr` for the three rails, and reads `03 rr 00` of the
//! registers this driver reads (section 7.1). Everything else is refused, every row
//! of section 11 among it: no fan mode, fan duty or OCP mode is ever written, and no
//! write but the rail selection exists.

/// Bytes in a request and in an answer (section 3).
pub(crate) const MESSAGE: usize = 64;
/// A request as written: the absent report id 00, then the message.
pub(crate) const REPORT: usize = MESSAGE + 1;

/// Byte 0 of a request.
pub(crate) mod kind {
    /// A read.
    pub const READ: u8 = 0x03;
    /// A write. The rail selection is the only one Candela makes.
    pub const WRITE: u8 = 0x02;
    /// The wake-up message.
    pub const WAKE: u8 = 0xFE;
}

/// Byte 1 of the wake-up message.
const WAKE_COMMAND: u8 = 0x03;
/// The command of the rail selection (byte 1 of `02 00 rr`).
const SELECT_RAIL: u8 = 0x00;
/// Byte 1 of an answer to a command the model doesn't know.
const UNKNOWN: u8 = 0x00;
/// Byte 1 of an answer when the power supply wants the wake-up message first.
const WAKE_FIRST: u8 = 0xFE;

/// The registers this driver reads (section 6.1), in the order of section 7.1.
pub(crate) mod reg {
    pub const INPUT_VOLTAGE: u8 = 0x88;
    pub const INPUT_CURRENT: u8 = 0x89;
    /// Near the voltage regulators.
    pub const TEMPERATURE_1: u8 = 0x8D;
    /// The case.
    pub const TEMPERATURE_2: u8 = 0x8E;
    pub const FAN_SPEED: u8 = 0x90;
    /// One byte, percent: a reading only (section 11 forbids writing it).
    pub const FAN_DUTY: u8 = 0x3B;
    pub const OUTPUT_POWER: u8 = 0xEE;
    /// Since power-on: four bytes, seconds.
    pub const UPTIME: u8 = 0xD2;
    /// The selected rail's voltage, current and power.
    pub const RAIL_VOLTAGE: u8 = 0x8B;
    pub const RAIL_CURRENT: u8 = 0x8C;
    pub const RAIL_POWER: u8 = 0x96;
    /// Read once when the power supply is opened.
    pub const VENDOR: u8 = 0x99;
    pub const PRODUCT: u8 = 0x9A;
    /// One byte: 00 the power supply's own curve, 01 a fixed duty.
    pub const FAN_MODE: u8 = 0xF0;
    /// One byte: 02 several rails, anything else one.
    pub const OCP_MODE: u8 = 0xD8;
}

/// Every register a read may name. Section 6.1 also lists the limits (40, 44, 46,
/// 4F) and the total uptime (D1); section 7.1 reads none of them, so neither does
/// this driver, and the allow-list keeps them out too.
const READABLE: [u8; 15] = [
    reg::INPUT_VOLTAGE,
    reg::INPUT_CURRENT,
    reg::TEMPERATURE_1,
    reg::TEMPERATURE_2,
    reg::FAN_SPEED,
    reg::FAN_DUTY,
    reg::OUTPUT_POWER,
    reg::UPTIME,
    reg::RAIL_VOLTAGE,
    reg::RAIL_CURRENT,
    reg::RAIL_POWER,
    reg::VENDOR,
    reg::PRODUCT,
    reg::FAN_MODE,
    reg::OCP_MODE,
];

/// One of the three output rails the rail selection picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rail {
    V12,
    V5,
    V3_3,
}

impl Rail {
    pub(crate) const ALL: [Rail; 3] = [Rail::V12, Rail::V5, Rail::V3_3];

    /// The rail number of the rail selection.
    pub(crate) fn number(self) -> u8 {
        match self {
            Rail::V12 => 0x00,
            Rail::V5 => 0x01,
            Rail::V3_3 => 0x02,
        }
    }

    /// The start of its sensors' ids.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Rail::V12 => "12v",
            Rail::V5 => "5v",
            Rail::V3_3 => "3v3",
        }
    }

    /// Its name in the sensors' labels.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Rail::V12 => "12 V",
            Rail::V5 => "5 V",
            Rail::V3_3 => "3.3 V",
        }
    }
}

fn request(kind: u8, command: u8, parameter: u8) -> [u8; REPORT] {
    let mut r = [0u8; REPORT];
    r[1] = kind;
    r[2] = command;
    r[3] = parameter;
    r
}

/// The wake-up message, `FE 03 00` (golden packet P1).
pub(crate) fn wake() -> [u8; REPORT] {
    request(kind::WAKE, WAKE_COMMAND, 0x00)
}

/// The rail selection, `02 00 rr` (P3 for the 12 V rail).
pub(crate) fn select(rail: Rail) -> [u8; REPORT] {
    request(kind::WRITE, SELECT_RAIL, rail.number())
}

/// A read of `register`, `03 rr 00` (P4 for the rail voltage).
pub(crate) fn read(register: u8) -> [u8; REPORT] {
    request(kind::READ, register, 0x00)
}

/// The first bytes of a report, for messages.
fn head(report: &[u8]) -> String {
    let bytes: Vec<String> = report.iter().take(5).map(|b| format!("{b:02X}")).collect();
    format!("{} ({} bytes)", bytes.join(" "), report.len())
}

/// Lets `report` (as written, with its report id) through when it is one of the
/// messages section 6.1 allows, or says why not.
pub(crate) fn check(report: &[u8]) -> Result<(), String> {
    let refuse = |why: &str| Err(format!("refused to send {}: {why}", head(report)));
    if report.len() != REPORT {
        return refuse("a request is 64 bytes after the report id");
    }
    if report[0] != 0x00 {
        return refuse("these power supplies have no numbered reports");
    }
    let msg = &report[1..];
    if msg[3..].iter().any(|&b| b != 0) {
        return refuse("bytes 3 to 63 of a request are zeros");
    }
    match (msg[0], msg[1], msg[2]) {
        (kind::WAKE, WAKE_COMMAND, 0x00) => Ok(()),
        (kind::WAKE, ..) => refuse("the wake-up message is FE 03 00"),
        (kind::WRITE, SELECT_RAIL, rail) if rail <= 0x02 => Ok(()),
        (kind::WRITE, SELECT_RAIL, _) => refuse("the rail selection names rail 00, 01 or 02"),
        (kind::WRITE, ..) => refuse(
            "the rail selection is the only write Candela makes: it never changes a power supply's settings",
        ),
        (kind::READ, register, 0x00) if READABLE.contains(&register) => Ok(()),
        (kind::READ, _, 0x00) => refuse("not a register this driver reads"),
        (kind::READ, ..) => refuse("a read has 00 in byte 2"),
        _ => refuse(
            "byte 0 of a request is 03 (a read), 02 (the rail selection) or FE (the wake-up message)",
        ),
    }
}

/// What an answer says about a request (section 5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reply {
    /// It answers the request: its bytes 0 and 1 echo the request's.
    Answer,
    /// The model doesn't know the command (byte 1 is 00).
    Unknown,
    /// The power supply wants the wake-up message first (byte 1 is FE).
    WakeFirst,
    /// It belongs to another request (another program's, or an older one).
    Other,
}

/// What `answer` (an input report) says about `request` (as written, with its
/// report id). Answers with FE in bytes 0 and 2, which FanControl discards (open
/// question 30), get no rule of their own: they go by bytes 0 and 1 like any other.
pub(crate) fn reply(request: &[u8; REPORT], answer: &[u8]) -> Reply {
    let (kind, command) = (request[1], request[2]);
    if answer.len() < 4 {
        return Reply::Other;
    }
    if answer[1] == WAKE_FIRST && kind != kind::WAKE {
        return Reply::WakeFirst;
    }
    if answer[0] != kind {
        return Reply::Other;
    }
    if answer[1] == command {
        // The rail selection's own command is 00: its echo is its answer.
        Reply::Answer
    } else if answer[1] == UNKNOWN {
        Reply::Unknown
    } else {
        Reply::Other
    }
}

/// A PMBus LINEAR11 value from its two bytes, low byte first: a signed 5-bit
/// exponent in the top bits, a signed 11-bit mantissa below (section 4.1).
pub(crate) fn linear11(lo: u8, hi: u8) -> f64 {
    let word = u16::from_le_bytes([lo, hi]);
    let exponent = i32::from(word >> 11);
    let exponent = if exponent >= 16 {
        exponent - 32
    } else {
        exponent
    };
    let mantissa = i32::from(word & 0x07FF);
    let mantissa = if mantissa >= 1024 {
        mantissa - 2048
    } else {
        mantissa
    };
    f64::from(mantissa) * 2f64.powi(exponent)
}

/// The LINEAR11 value of an answer.
pub(crate) fn linear_value(answer: &[u8]) -> f64 {
    linear11(answer[2], answer[3])
}

/// The four-byte count of seconds of an answer (the uptimes), low byte first.
pub(crate) fn seconds(answer: &[u8]) -> u32 {
    u32::from_le_bytes([answer[2], answer[3], answer[4], answer[5]])
}

/// The text of an answer: ASCII from byte 2 to the first 00, what is after it being
/// left over from older answers. `None` when it is empty or not plain text.
pub(crate) fn text(answer: &[u8]) -> Option<String> {
    let bytes: Vec<u8> = answer
        .get(2..)?
        .iter()
        .copied()
        .take_while(|&b| b != 0)
        .collect();
    if bytes.is_empty() || !bytes.iter().all(|b| (0x20..=0x7E).contains(b)) {
        return None;
    }
    let s = String::from_utf8(bytes).ok()?;
    let s = s.trim();
    (!s.is_empty()).then(|| s.chars().take(40).collect())
}
