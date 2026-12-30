//! The messages of docs/protocols/hyperx-headsets.md: how each request is built
//! (sections 4 and 6), the allow-list every packet passes before it goes out
//! (sections 6 and 11), and what the replies say (sections 4, 5 and 10).
//!
//! The allow-list is exact: a packet goes out only if it is byte for byte one of
//! the requests of section 6. The only freedom is in the colours of the Cloud
//! Alpha 2's ring frames, and in the two sidetone bytes of its audio block, which
//! may differ from the block read just before and from nothing else.

use candela_core::Rgb;

/// Requests and answers of the Cloud Alpha 2 base and of the dongles, in bytes.
pub const LEN_64: usize = 64;
/// Requests and answers of the Alpha S control box and of the wired Cloud III.
pub const LEN_62: usize = 62;

/// A request of `len` bytes that starts with `head`, the rest zeros.
fn padded(head: &[u8], len: usize) -> Vec<u8> {
    let mut v = vec![0u8; len];
    v[..head.len()].copy_from_slice(head);
    v
}

fn zeros_from(p: &[u8], from: usize) -> bool {
    p.get(from..).is_some_and(|rest| rest.iter().all(|&b| b == 0))
}

// ---------------------------------------------------------------------------
// Cloud Alpha 2 Wireless base station (variant A)
// ---------------------------------------------------------------------------

/// The LEDs of the dial ring (section 9; question 4 asks whether it is 20).
pub const RING_LEDS: usize = 21;
/// LEDs in the first ring page: 60 colour bytes.
const PAGE0_LEDS: usize = 20;

/// Is the headset linked to the base.
pub const ASK_LINK: [u8; 2] = [0x52, 0x01];
/// The battery.
pub const ASK_BATTERY: [u8; 2] = [0x50, 0x02];
/// The audio block.
pub const ASK_BLOCK: [u8; 2] = [0x60, 0x02];
/// Writes the audio block (only from the block just read, section 7.1).
pub const WRITE_BLOCK: [u8; 2] = [0x60, 0x01];
/// The three reports of a ring frame (section 4.1).
const RING_PAGE0: [u8; 4] = [0x44, 0x02, 0x00, 0x00];
const RING_PAGE1: [u8; 4] = [0x44, 0x02, 0x01, 0x00];
const RING_SHOW: [u8; 4] = [0x44, 0x01, 0x02, 0x00];

/// The audio block: 12 bytes, read and written whole.
pub const BLOCK_LEN: usize = 12;
pub type Block = [u8; BLOCK_LEN];
/// Block bytes Candela may change: sidetone on/off and its level.
pub const BLOCK_SIDETONE: usize = 4;
pub const BLOCK_LEVEL: usize = 5;
const BLOCK_DIAL: usize = 8;
const BLOCK_PRESET: usize = 11;
/// The highest sidetone level, 0x14.
pub const ALPHA2_LEVEL_MAX: u8 = 20;

/// One of the base's read requests, padded to 64 bytes.
pub fn alpha2_request(cmd: [u8; 2]) -> Vec<u8> {
    padded(&cmd, LEN_64)
}

/// The audio-block write: `60 01` and the block from offset 2.
pub fn alpha2_block_write(block: &Block) -> Vec<u8> {
    let mut v = padded(&WRITE_BLOCK, LEN_64);
    v[2..2 + BLOCK_LEN].copy_from_slice(block);
    v
}

/// The three reports of one ring frame: LEDs 0 to 19, LED 20, then "show".
/// Missing colours are black.
pub fn ring_frame(colors: &[Rgb]) -> [Vec<u8>; 3] {
    let rgb = |i: usize| colors.get(i).map_or([0, 0, 0], |c| [c.r, c.g, c.b]);
    let mut page0 = padded(&RING_PAGE0, LEN_64);
    for i in 0..PAGE0_LEDS {
        page0[4 + 3 * i..7 + 3 * i].copy_from_slice(&rgb(i));
    }
    let mut page1 = padded(&RING_PAGE1, LEN_64);
    page1[4..7].copy_from_slice(&rgb(PAGE0_LEDS));
    [page0, page1, padded(&RING_SHOW, LEN_64)]
}

/// Whether an audio block may be shown and written back (section 5): sidetone
/// 0 or 1, a level up to 0x14 and a preset from 1 to 3.
pub fn block_valid(b: &Block) -> bool {
    b[BLOCK_SIDETONE] <= 1
        && b[BLOCK_LEVEL] <= ALPHA2_LEVEL_MAX
        && (1..=3).contains(&b[BLOCK_PRESET])
}

/// Whether the base may be sent `p`. `fresh` is the audio block read just
/// before, if the next packet may write it back.
pub fn alpha2_allowed(p: &[u8], fresh: Option<&Block>) -> Result<(), &'static str> {
    if p.len() != LEN_64 {
        return Err("not a 64-byte report");
    }
    let head = [p[0], p[1]];
    if (head == ASK_LINK || head == ASK_BATTERY || head == ASK_BLOCK) && zeros_from(p, 2) {
        return Ok(());
    }
    if p[..4] == RING_PAGE0 {
        return Ok(());
    }
    if p[..4] == RING_PAGE1 && zeros_from(p, 7) {
        return Ok(());
    }
    if p[..4] == RING_SHOW && zeros_from(p, 4) {
        return Ok(());
    }
    if head == WRITE_BLOCK {
        let fresh = fresh.ok_or("an audio block that wasn't read just before")?;
        if !zeros_from(p, 2 + BLOCK_LEN) {
            return Err("bytes after the audio block");
        }
        let mut block = [0u8; BLOCK_LEN];
        block.copy_from_slice(&p[2..2 + BLOCK_LEN]);
        if !block_valid(fresh) || !block_valid(&block) {
            return Err("an invalid audio block");
        }
        let other_changed = (0..BLOCK_LEN)
            .filter(|&i| i != BLOCK_SIDETONE && i != BLOCK_LEVEL)
            .any(|i| block[i] != fresh[i]);
        if other_changed {
            return Err("an audio block that changes more than the sidetone");
        }
        return Ok(());
    }
    Err("not in the allow-list")
}

/// What the base reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alpha2Report {
    /// The answer to `52 01`: the headset is linked.
    Link(bool),
    /// The answer to `50 02`; `None` if it is invalid.
    Battery(Option<Alpha2Battery>),
    /// The answer to `60 02`; `None` if the block is invalid.
    Block(Option<Block>),
    /// An acknowledgement of `cmd sub`.
    Ack { cmd: u8, sub: u8, accepted: bool },
    /// `FB 0A`: the headset linked or went away.
    Linked(bool),
    /// `FB 13 00 ll`: the battery changed.
    Level(u8),
    /// Anything else: other programs' replies, unknown notifications.
    Other,
}

/// The battery reply (section 4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alpha2Battery {
    pub percent: u8,
    pub charging: bool,
    pub celsius: i16,
    pub millivolts: u16,
}

pub fn alpha2_parse(r: &[u8]) -> Alpha2Report {
    match r {
        [0x53, 0x01, link, ..] => Alpha2Report::Link(*link == 0x01),
        [0x51, 0x02, pct, chg, t0, t1, v0, v1, ..] => {
            Alpha2Report::Battery((*pct <= 100).then_some(Alpha2Battery {
                percent: *pct,
                charging: *chg == 0x01,
                celsius: i16::from_le_bytes([*t0, *t1]),
                millivolts: u16::from_le_bytes([*v0, *v1]),
            }))
        }
        [0x61, 0x02, ..] if r.len() >= 4 + BLOCK_LEN => {
            let mut b = [0u8; BLOCK_LEN];
            b.copy_from_slice(&r[4..4 + BLOCK_LEN]);
            Alpha2Report::Block(block_valid(&b).then_some(b))
        }
        [0xFF, result, ..] if r.len() >= 16 => Alpha2Report::Ack {
            cmd: r[14],
            sub: r[15],
            accepted: *result == 0x01,
        },
        [0xFB, 0x0A, 0x01, ..] => Alpha2Report::Linked(true),
        [0xFB, 0x0A, 0x00, ..] => Alpha2Report::Linked(false),
        [0xFB, 0x13, 0x00, pct, ..] if *pct <= 100 => Alpha2Report::Level(*pct),
        _ => Alpha2Report::Other,
    }
}

/// The game/chat dial, −5 (game side) to +5 (chat side).
pub fn dial_step(b: &Block) -> Option<i8> {
    (0x7B..=0x85).contains(&b[BLOCK_DIAL]).then(|| (i16::from(b[BLOCK_DIAL]) - 0x80) as i8)
}

/// The active EQ preset, 1 to 3 (read only: choosing one is forbidden).
pub fn eq_preset(b: &Block) -> u8 {
    b[BLOCK_PRESET]
}

// ---------------------------------------------------------------------------
// Cloud Alpha S control box (variant S)
// ---------------------------------------------------------------------------

/// The status read's parameter.
pub const ALPHA_S_STATUS: u8 = 0x09;
/// The sidetone toggle's parameter.
pub const ALPHA_S_TOGGLE_SIDETONE: u8 = 0x07;
/// The control requests' header: report 06, kind 01, target 9B, channel 00,
/// module 68 4A 8E (section 4.2).
const ALPHA_S_HEAD: [u8; 10] = [0x06, 0x00, 0x01, 0x00, 0x9B, 0x00, 0x00, 0x68, 0x4A, 0x8E];
/// The report the box answers with, fetched by GET_REPORT.
pub const ALPHA_S_REPORT: u8 = 0x06;
/// The report its buttons send by themselves.
pub const ALPHA_S_BUTTONS: u8 = 0x0A;

/// A control request with this parameter, padded to 62 bytes.
pub fn alpha_s_request(param: u8) -> Vec<u8> {
    let mut v = padded(&ALPHA_S_HEAD, LEN_62);
    v[10] = param;
    v
}

/// Whether the box may be sent `p`: the status read and the sidetone toggle,
/// exactly; the toggle only with `settings` (not to a device a rule opened).
pub fn alpha_s_allowed(p: &[u8], settings: bool) -> Result<(), &'static str> {
    let ok = [ALPHA_S_STATUS, ALPHA_S_TOGGLE_SIDETONE];
    let ok = if settings { &ok[..] } else { &ok[..1] };
    if ok.iter().any(|&param| p == alpha_s_request(param).as_slice()) {
        Ok(())
    } else {
        Err("not in the allow-list")
    }
}

/// Whether `reply` answers `request` (section 4.2): report 06, the same target
/// and channel, and bit 7 of offset 5 set.
pub fn alpha_s_answers(reply: &[u8], request: &[u8]) -> bool {
    reply.len() > 6
        && reply[0] == ALPHA_S_REPORT
        && reply[4] == request[4]
        && reply[6] == request[6]
        && reply[5] & 0x80 != 0
}

/// The status reply's contents.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AlphaSStatus {
    pub surround: bool,
    pub sidetone: bool,
    pub muted: bool,
    /// How far each channel is turned down, in dB (zero or below).
    pub game_db: f64,
    pub chat_db: f64,
}

impl AlphaSStatus {
    /// Candela's balance: −8 (all game) to +8 (all chat).
    pub fn balance(&self) -> i8 {
        balance_step(self.chat_db) - balance_step(self.game_db)
    }
}

/// A signed 8.8 fixed-point number, big-endian, in dB.
fn fixed_db(hi: u8, lo: u8) -> f64 {
    f64::from(i16::from_be_bytes([hi, lo])) / 256.0
}

pub fn alpha_s_status(r: &[u8]) -> Option<AlphaSStatus> {
    if r.len() < 22 {
        return None;
    }
    Some(AlphaSStatus {
        surround: r[12] & 0x02 != 0,
        sidetone: r[14] & 0x01 != 0,
        muted: r[14] & 0x02 != 0,
        game_db: fixed_db(r[16], r[17]),
        chat_db: fixed_db(r[20], r[21]),
    })
}

/// The vendor app's balance step for one channel's attenuation (section 4.2).
pub fn balance_step(db: f64) -> i8 {
    const STEPS: [(f64, i8); 8] = [
        (-1.0, 0),
        (-3.0, -1),
        (-6.0, -2),
        (-10.0, -3),
        (-14.0, -4),
        (-20.0, -5),
        (-30.0, -6),
        (-40.0, -7),
    ];
    STEPS.iter().find(|&&(from, _)| db >= from).map_or(-8, |&(_, step)| step)
}

// ---------------------------------------------------------------------------
// Cloud III, wired (variant W)
// ---------------------------------------------------------------------------

/// The feature report of every Cloud III message.
pub const CLOUD3_REPORT: u8 = 0x20;
/// Sets sidetone on (01) or off (00).
const CLOUD3_SET_SIDETONE: u8 = 0x86;
/// Reads sidetone on/off.
pub const CLOUD3_READ_SIDETONE: u8 = 0x06;
/// Sets the sidetone level.
const CLOUD3_SET_LEVEL: u8 = 0x85;
/// Reads the sidetone level.
pub const CLOUD3_READ_LEVEL: u8 = 0x05;
/// The level's range on the wire (55 values).
pub const CLOUD3_LEVEL_MIN: u8 = 0xC4;
pub const CLOUD3_LEVEL_MAX: u8 = 0xFA;

pub fn cloud3_set_sidetone(on: bool) -> Vec<u8> {
    padded(&[CLOUD3_REPORT, CLOUD3_SET_SIDETONE, u8::from(on)], LEN_62)
}

/// The level write; `None` outside 0xC4 to 0xFA.
pub fn cloud3_set_level(raw: u8) -> Option<Vec<u8>> {
    (CLOUD3_LEVEL_MIN..=CLOUD3_LEVEL_MAX)
        .contains(&raw)
        .then(|| padded(&[CLOUD3_REPORT, CLOUD3_SET_LEVEL, raw], LEN_62))
}

pub fn cloud3_read(cmd: u8) -> Vec<u8> {
    padded(&[CLOUD3_REPORT, cmd, 0x00], LEN_62)
}

/// Whether the headset may be sent `p`: the four commands of section 6, with
/// the values the description gives; the two sets only with `settings` (not to a
/// device a rule opened).
pub fn cloud3_allowed(p: &[u8], settings: bool) -> Result<(), &'static str> {
    if p.len() != LEN_62 || p[0] != CLOUD3_REPORT || !zeros_from(p, 3) {
        return Err("not in the allow-list");
    }
    match (p[1], p[2]) {
        (CLOUD3_SET_SIDETONE, 0 | 1) if settings => Ok(()),
        (CLOUD3_SET_LEVEL, v) if settings && (CLOUD3_LEVEL_MIN..=CLOUD3_LEVEL_MAX).contains(&v) => Ok(()),
        (CLOUD3_READ_SIDETONE | CLOUD3_READ_LEVEL, 0) => Ok(()),
        _ => Err("not in the allow-list"),
    }
}

/// The value an answer holds: 62 bytes with report 20 first.
pub fn cloud3_value(answer: &[u8]) -> Option<u8> {
    (answer.len() == LEN_62 && answer[0] == CLOUD3_REPORT).then(|| answer[2])
}

// ---------------------------------------------------------------------------
// Cloud Core Wireless and Cloud Stinger Core Wireless dongles (variant D)
// ---------------------------------------------------------------------------

/// The feature report of every dongle request.
pub const DONGLE_REPORT: u8 = 0xFF;
/// The battery request (section 4.4).
pub const DONGLE_BATTERY: [u8; 12] = [
    0xFF, 0x07, 0x00, 0xFD, 0x04, 0x0C, 0xF1, 0x02, 0x01, 0x04, 0xF0, 0x0C,
];
/// The Stinger's headset-on request.
pub const DONGLE_HEADSET_ON: [u8; 20] = [
    0xFF, 0x07, 0x00, 0xFD, 0x04, 0x00, 0x00, 0x02, 0x82, 0x03, 0x05, 0x29, 0x0F, 0x00, 0x00, 0x03,
    0x68, 0x10, 0x00, 0x00,
];

/// A dongle request, padded to 64 bytes.
pub fn dongle_request(head: &[u8]) -> Vec<u8> {
    padded(head, LEN_64)
}

/// Whether a dongle may be sent `p`: the battery request, and on the Stinger
/// the headset-on request, exactly. They look like reads of the radio chip's
/// memory, so no other request of their form may go out.
pub fn dongle_allowed(p: &[u8], stinger: bool) -> Result<(), &'static str> {
    if p == dongle_request(&DONGLE_BATTERY).as_slice() {
        return Ok(());
    }
    if stinger && p == dongle_request(&DONGLE_HEADSET_ON).as_slice() {
        return Ok(());
    }
    Err("not in the allow-list")
}

/// Whether `answer` is a fresh answer to `request` (section 5): at least 13
/// bytes, FE at offset 3, offset 2 not zero, and the request's offsets 5 and 4
/// at offsets 4 and 5.
pub fn dongle_fresh(answer: &[u8], request: &[u8]) -> bool {
    answer.len() >= 13
        && answer[0] == DONGLE_REPORT
        && answer[2] != 0
        && answer[3] == 0xFE
        && answer[4] == request[5]
        && answer[5] == request[4]
}

/// A dongle's charge state (offset 9 of the battery answer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Charge {
    Discharging,
    Charging,
    Full,
}

/// The battery answer: the charge state (`None` for a value the description
/// doesn't know) and the voltage in mV.
pub fn dongle_battery(answer: &[u8]) -> (Option<Charge>, u16) {
    let state = match answer[9] {
        0x03 => Some(Charge::Discharging),
        0x05 => Some(Charge::Charging),
        0x06 => Some(Charge::Full),
        _ => None,
    };
    (state, u16::from_le_bytes([answer[11], answer[12]]))
}

/// The headset-on answer: offset 11 is 01 when on, 03 when off.
pub fn dongle_headset_on(answer: &[u8]) -> Option<bool> {
    match answer.get(11) {
        Some(0x01) => Some(true),
        Some(0x03) => Some(false),
        _ => None,
    }
}

/// What the Stinger reports by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StingerEvent {
    /// Report 64: the headset was switched on or off.
    Power(bool),
    /// Report 65: the microphone's mute.
    Muted(bool),
}

/// Reports 64 and 65; everything else (the bogus consumer report 01 after
/// power-on among them) is nothing.
pub fn stinger_event(r: &[u8]) -> Option<StingerEvent> {
    match r {
        [0x64, 0x01, ..] => Some(StingerEvent::Power(true)),
        [0x64, 0x03, ..] => Some(StingerEvent::Power(false)),
        [0x65, flags, ..] => Some(StingerEvent::Muted(flags & 0x04 != 0)),
        _ => None,
    }
}

/// The Stinger Core Wireless' voltage curve (section 10): percent, mV while
/// discharging, mV while charging.
const CURVE: [(u8, u16, u16); 11] = [
    (0, 3517, 3400),
    (10, 3651, 3831),
    (20, 3700, 3871),
    (30, 3738, 3916),
    (40, 3763, 3930),
    (50, 3785, 3946),
    (60, 3838, 3967),
    (70, 3905, 4000),
    (80, 3954, 4050),
    (90, 4042, 4090),
    (100, 4121, 4130),
];

/// The charge in percent from the voltage, linear between the curve's points,
/// the fraction dropped.
pub fn percent_from_millivolts(mv: u16, charging: bool) -> u8 {
    let at = |i: usize| if charging { CURVE[i].2 } else { CURVE[i].1 };
    if mv <= at(0) {
        return 0;
    }
    if mv >= at(CURVE.len() - 1) {
        return 100;
    }
    let i = (1..CURVE.len()).find(|&i| mv < at(i)).unwrap_or(CURVE.len() - 1);
    let (lo, hi) = (u32::from(at(i - 1)), u32::from(at(i)));
    let (p_lo, p_hi) = (u32::from(CURVE[i - 1].0), u32::from(CURVE[i].0));
    (p_lo + (p_hi - p_lo) * (u32::from(mv) - lo) / (hi - lo)) as u8
}
