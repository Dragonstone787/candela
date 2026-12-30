//! The receivers' messages and replies (sections 3 to 6 of the description), and the
//! gate every message passes ([`allowed`]).

use crate::lianli_wireless::{Family, Mac, SL_FLEX_BRIGHTEST, SL_FLEX_COUNT, cl_filter};

/// Bytes of every message and every reply.
pub const LEN: usize = 64;

/// The four commands Candela sends (section 6.2). There is no other: what section 11
/// forbids has no name here, and [`allowed`] refuses it.
const VERSION: u8 = 0x10;
const COLORS: u8 = 0x11;
const STATUS: u8 = 0x12;
const DUTIES: u8 = 0x13;

/// The most fans on a receiver.
const SLOTS: usize = 4;
/// The most LEDs in one colour message.
const PER_MESSAGE: usize = 20;
/// Byte 3 of a frame's last colour message.
const LAST: u8 = 2;
/// A shorter status is invalid (section 4.2).
const STATUS_LEN: usize = 42;

pub type Message = [u8; LEN];

fn message(command: u8) -> Message {
    let mut m = [0; LEN];
    m[0] = command;
    m
}

/// Asks for the firmware's version ([`version`]).
pub fn version_request() -> Message {
    message(VERSION)
}

/// Asks for the status ([`Status::parse`]).
pub fn status_request() -> Message {
    message(STATUS)
}

/// A receiver, by its product id (section 2.3).
#[derive(Debug, PartialEq, Eq)]
pub struct Model {
    pub pid: u16,
    pub family: Family,
    /// LEDs a fan counts for on the wire.
    leds: usize,
    /// The lowest duty its fans are ever sent, of 255, and the same in percent.
    floor: u8,
    pub lowest: u8,
    /// It gets live colours by cable. Only where a public driver streams them (third
    /// check): on the others the gate refuses every colour message.
    pub streams: bool,
}

const fn model(pid: u16, family: Family, leds: usize, floor: u8, lowest: u8) -> Model {
    Model {
        pid,
        family,
        leds,
        floor,
        lowest,
        streams: matches!(pid, 0x0105 | 0x0107),
    }
}

/// Lian Li's program looks for `43A8:0108` too, but gives it no meaning: it isn't
/// here, so nothing opens it.
pub static MODELS: [Model; 7] = [
    model(0x0101, Family::TlFlex { lcd: false }, 26, 28, 11),
    model(0x0102, Family::TlFlex { lcd: true }, 26, 28, 11),
    model(0x0103, Family::SlInfFlex { lcd: false }, 44, 26, 10),
    model(0x0104, Family::SlInfFlex { lcd: true }, 44, 26, 10),
    model(0x0105, Family::P28V2, 9, 20, 8),
    model(0x0106, Family::SlFlex, SL_FLEX_COUNT, 36, 14),
    model(0x0107, Family::ClFlex, 24, 26, 10),
];

impl Model {
    /// The CL FLEX skips three duties on the radio (section 6.1). Nobody says whether
    /// it does by cable too, so they aren't sent there either.
    fn skipped(&self, duty: u8) -> u8 {
        if self.family.filtered() {
            cl_filter(duty)
        } else {
            duty
        }
    }
}

/// The fans on a receiver, as its status gives them. Only [`Status::group`] makes one,
/// and the gate lets duties and colours out for one only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    model: &'static Model,
    /// 1 to 4.
    fans: u8,
    /// The receiver sits at the right end.
    right: bool,
}

impl Group {
    pub fn model(&self) -> &'static Model {
        self.model
    }

    pub fn fans(&self) -> u8 {
        self.fans
    }

    pub fn right(&self) -> bool {
        self.right
    }

    /// The duty byte for `percent`, never below the model's floor. So never 0, whose
    /// effect isn't known, nor 6, which hands the fans to the motherboard's header.
    /// Not-a-number counts as full speed.
    pub fn duty(&self, percent: f32) -> u8 {
        let byte = if percent.is_nan() {
            255
        } else {
            (percent.clamp(0.0, 100.0) * 255.0 / 100.0).round() as u8
        };
        self.model.skipped(byte.max(self.model.floor))
    }

    /// All the fans at `duty`; a slot without a fan gets 0.
    pub fn duties(&self, duty: u8) -> Message {
        let mut m = message(DUTIES);
        m[1..=usize::from(self.fans)].fill(duty);
        m
    }

    fn may_run_at(&self, duties: &[u8]) -> bool {
        let (used, unused) = duties.split_at(usize::from(self.fans));
        used.iter()
            .all(|&d| d >= self.model.floor && d == self.model.skipped(d))
            && zeros(unused)
    }

    fn may_show(&self, m: &[u8]) -> bool {
        let total = usize::from(self.fans) * self.model.leds;
        let (first, count) = (usize::from(m[1]), usize::from(m[2]));
        if first >= total || first % PER_MESSAGE != 0 || count != PER_MESSAGE.min(total - first) {
            return false;
        }
        let last = if first + count == total { LAST } else { 0 };
        let (colors, unused) = m[4..].split_at(3 * count);
        let sum = |led: &[u8]| led.iter().map(|&c| u32::from(c)).sum::<u32>();
        m[3] == last
            && zeros(unused)
            && (self.model.family != Family::SlFlex
                || colors.chunks(3).all(|led| sum(led) <= SL_FLEX_BRIGHTEST))
    }
}

/// One frame (section 4.3): `colors` is red, green and blue of every LED in wire
/// order.
pub fn frame(colors: &[u8]) -> Vec<Message> {
    let total = colors.len() / 3;
    colors
        .chunks(3 * PER_MESSAGE)
        .enumerate()
        .map(|(k, part)| {
            let (first, count) = (k * PER_MESSAGE, part.len() / 3);
            let mut m = message(COLORS);
            m[1] = first as u8;
            m[2] = count as u8;
            m[3] = if first + count == total { LAST } else { 0 };
            m[4..4 + part.len()].copy_from_slice(part);
            m
        })
        .collect()
}

fn zeros(bytes: &[u8]) -> bool {
    bytes.iter().all(|&b| b == 0)
}

/// The allow-list, asked right before the only write: the two requests, and for a
/// known `group` its duties and, on a receiver that [`Model::streams`], its colours.
/// Everything else is refused.
pub fn allowed(m: &[u8], group: Option<&Group>) -> Result<(), String> {
    let fine = m.len() == LEN
        && match (m[0], group) {
            (VERSION | STATUS, _) => zeros(&m[1..]),
            (DUTIES, Some(g)) => g.may_run_at(&m[1..]),
            (COLORS, Some(g)) => g.model.streams && g.may_show(m),
            _ => false,
        };
    if fine {
        Ok(())
    } else {
        let start = &m[..m.len().min(5)];
        Err(format!("Candela never sends {start:02x?}…"))
    }
}

/// What a receiver says of itself (section 4.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    /// The group's address, the same by radio.
    pub address: Mac,
    /// The wireless controller it is bound to; zeros without one.
    pub controller: Mac,
    device_type: u8,
    /// The number of fans, and 10 more with the receiver at the right end.
    count: u8,
    types: [u8; SLOTS],
    rpm: [u16; SLOTS],
    /// Its lighting follows the motherboard.
    pub follows_board: bool,
}

impl Status {
    pub fn parse(reply: &[u8]) -> Option<Self> {
        if reply.len() < STATUS_LEN || reply[0] != STATUS {
            return None;
        }
        // The high four bits are flags.
        let rpm =
            |fan: usize| u16::from_be_bytes([reply[29 + 2 * fan] & 0x0F, reply[30 + 2 * fan]]);
        Some(Self {
            address: reply[1..7].try_into().ok()?,
            controller: reply[7..13].try_into().ok()?,
            device_type: reply[19],
            count: reply[20],
            types: reply[25..29].try_into().ok()?,
            rpm: std::array::from_fn(rpm),
            follows_board: reply[29] & 0x40 != 0,
        })
    }

    /// How many fans it reports, and whether the receiver sits at the right end.
    fn fans(&self) -> (u8, bool) {
        match self.count {
            c @ 10.. => (c - 10, true),
            c => (c, false),
        }
    }

    /// `known`, with the fans this status reports beyond it: they get full speed with
    /// the others, whatever they are.
    pub fn with_added(&self, known: Group) -> Group {
        let (fans, _) = self.fans();
        let added = self.device_type == 0 && fans > known.fans && usize::from(fans) <= SLOTS;
        Group {
            fans: if added { fans } else { known.fans },
            ..known
        }
    }

    /// Its fans, if they are ones Candela may drive on `model` (section 7); else why
    /// they are left alone.
    pub fn group(&self, model: &'static Model) -> Result<Group, String> {
        if self.address == [0; 6] {
            return Err("it reports no address".into());
        }
        if self.device_type != 0 {
            return Err(format!(
                "it reports device type {}, no fans",
                self.device_type
            ));
        }
        let (fans, right) = self.fans();
        if !(1..=SLOTS as u8).contains(&fans) {
            return Err(format!("it reports {fans} fans"));
        }
        let types = &self.types[..usize::from(fans)];
        if types.iter().any(|&t| Family::of(t) != model.family) {
            return Err(format!("it reports other fans (types {types:?})"));
        }
        Ok(Group { model, fans, right })
    }

    /// The first fan's type code.
    pub fn first_type(&self) -> u8 {
        self.types[0]
    }

    /// The speed of `group`'s slowest fan, so that one that stands still shows.
    pub fn slowest(&self, group: &Group) -> Option<u32> {
        let fans = &self.rpm[..usize::from(group.fans)];
        fans.iter().map(|&rpm| u32::from(rpm)).min()
    }
}

/// The version in the reply to [`version_request`]: text, or a number.
pub fn version(reply: &[u8]) -> Option<String> {
    let text = reply.get(3..19)?;
    if text.starts_with(b"202") {
        let text = text
            .iter()
            .take_while(|b| b.is_ascii_graphic() || **b == b' ');
        let text: String = text.map(|&b| char::from(b)).collect();
        return Some(text.trim_end().to_string());
    }
    let number = u16::from_be_bytes([reply[1], reply[2]]);
    (number != 0).then(|| number.to_string())
}
