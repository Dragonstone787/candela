//! What the keys of a QMK keyboard do, read and changed over VIA's protocol: a part the
//! drivers of such keyboards share ([`crate::keychron_qmk`], [`crate::via`]), on the
//! interface they opened for the lighting.
//!
//! Built from Candela's description of the protocol, `docs/protocols/via-keymaps.md`,
//! alone. What the numbers mean, the rules for them and the boards' shapes are in
//! [`candela_core::keymap`]; here are the requests.
//!
//! - **Only known boards** ([`Board::of`]): the keyboard tells neither the size of its
//!   matrix nor its shape, and with a wrong size every key would be another one. What the
//!   blocks of the map say is held against single keys read by their cell.
//! - **Reading** asks for the version, the number of layers, the room for macros, the map
//!   in blocks of at most 28 bytes, both ways each knob turns on each layer, and on
//!   Keychron's own firmware the layer in use. It changes nothing.
//! - **Writing** is one key at a time and only what the user asked for: read it, write it,
//!   read it again. The keyboard answers a write it doesn't carry out like one it does, so
//!   only the second read proves it. The keyboard stores it at once and for good.
//!
//! Every request goes out through [`Link::ask`], past the allow-list ([`gate`]). A reply
//! is known by the bytes that come back as sent; reports that belong to the lighting or
//! that nobody asked for are skipped.

mod gate;

// Its keyboard made of the description's words serves the VIA and Keychron drivers' tests too.
#[cfg(test)]
pub(crate) mod tests;

use crate::hid_util::{HidIo, classify};
use crate::qmk_guard;
use candela_core::keymap::own::order;
use candela_core::keymap::rules::may_write;
use candela_core::keymap::{Board, Cell, Change, KeepsKeys, Keys, Map, NotWritten, Numbers, Saved, Spot, Turn};
use candela_core::{DeviceError, DeviceResult};
use gate::{Gate, Known};
use std::ops::Range;
use std::time::{Duration, Instant};

/// Bytes in every request and reply, without hidapi's report-number byte.
const REPORT_LEN: usize = 32;
/// Byte 0 of a reply when the firmware has no handler for the request.
const UNHANDLED: u8 = 0xFF;
/// The most bytes of the map one request may ask for (4.3): the firmware doesn't check it
/// and works past its buffer beyond that.
const BLOCK_MAX: usize = 28;

/// How long a reply may take (section 8): a read, sent once more without one; a write,
/// never sent twice, because one in many has the keyboard erase its memory first.
const READ_TIMEOUT: Duration = Duration::from_millis(500);
const WRITE_TIMEOUT: Duration = Duration::from_secs(3);
/// Before a key that doesn't have its new number yet is read once more.
const READ_AGAIN_AFTER: Duration = Duration::from_millis(100);
/// Other reports skipped at most while waiting for one reply.
const SKIP_MAX: usize = 64;

const VERSION: u8 = 0x01;
const READ_KEY: u8 = 0x04;
const WRITE_KEY: u8 = 0x05;
const MACRO_COUNT: u8 = 0x0C;
const LAYER_COUNT: u8 = 0x11;
const READ_BLOCK: u8 = 0x12;
const READ_KNOB: u8 = 0x14;
const WRITE_KNOB: u8 = 0x15;
/// Keychron's own requests: its protocol, its features, the layer in use.
const KEYCHRON_PROTOCOL: u8 = 0xA0;
const KEYCHRON_FEATURES: u8 = 0xA2;
const KEYCHRON_LAYER: u8 = 0xA3;
/// The report Keychron's newer firmware sends after a factory reset.
const RESET_REPORT: [u8; 2] = [0xA7, 0x11];

type Report = [u8; REPORT_LEN];

/// One request, padded with 00, and which bytes of its reply hold the answer; all others
/// come back as sent (section 5).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Request {
    bytes: Report,
    answer: Range<usize>,
}

impl Request {
    fn new(start: &[u8], answer: Range<usize>) -> Self {
        let mut bytes = [0; REPORT_LEN];
        bytes[..start.len()].copy_from_slice(start);
        Self { bytes, answer }
    }

    fn version() -> Self {
        Self::new(&[VERSION], 1..3)
    }

    fn layer_count() -> Self {
        Self::new(&[LAYER_COUNT], 1..2)
    }

    fn macro_count() -> Self {
        Self::new(&[MACRO_COUNT], 1..2)
    }

    /// `len` bytes of the map from `offset` on.
    fn block(offset: u16, len: u8) -> Self {
        let [high, low] = offset.to_be_bytes();
        Self::new(&[READ_BLOCK, high, low, len], 4..4 + usize::from(len))
    }

    /// The number at one spot.
    fn read(at: Spot) -> Self {
        Self::new(&address(at, READ_KEY, READ_KNOB), 4..6)
    }

    /// A new number for one spot.
    fn write(at: Spot, number: u16) -> Self {
        let mut start = address(at, WRITE_KEY, WRITE_KNOB).to_vec();
        start.extend(number.to_be_bytes());
        Self::new(&start, 0..0)
    }

    fn keychron_protocol() -> Self {
        Self::new(&[KEYCHRON_PROTOCOL], 1..REPORT_LEN)
    }

    fn keychron_features() -> Self {
        Self::new(&[KEYCHRON_FEATURES], 1..REPORT_LEN)
    }

    /// The layer in use: the lowest, then the highest a layer key switched on. The FF comes
    /// back from firmware that only knows the first.
    fn keychron_layer() -> Self {
        Self::new(&[KEYCHRON_LAYER, 0x00, 0xFF], 1..3)
    }

    /// Whether `reply` answers this request.
    fn answered_by(&self, reply: &Report) -> bool {
        (0..REPORT_LEN).all(|i| self.answer.contains(&i) || reply[i] == self.bytes[i])
    }

    /// Whether `reply` says the firmware doesn't know it.
    fn unhandled_in(&self, reply: &Report) -> bool {
        reply[0] == UNHANDLED && reply[1..] == self.bytes[1..]
    }
}

/// The first four bytes that name a spot: command, layer, then row and column, or knob and
/// direction.
fn address(at: Spot, key: u8, knob: u8) -> [u8; 4] {
    match at {
        Spot::Key { layer, cell: Cell { row, col } } => [key, layer, row, col],
        Spot::Knob { layer, knob: k, turn } => [knob, layer, k, u8::from(turn == Turn::Right)],
    }
}

/// The keys of a keyboard whose shape is known: what its driver keeps between two calls.
pub(crate) struct KeyStore {
    ids: (u16, u16),
    board: Board,
    /// Its answers to the last read.
    last: Option<Keys>,
}

impl KeyStore {
    /// For the keyboard with these USB numbers; `None` for one whose shape isn't known.
    /// Sends nothing.
    pub(crate) fn of(vid: u16, pid: u16) -> Option<Self> {
        Some(Self { ids: (vid, pid), board: Board::of(vid, pid)?, last: None })
    }

    /// Its USB numbers.
    pub(crate) fn ids(&self) -> (u16, u16) {
        self.ids
    }

    /// Its shape.
    pub(crate) fn board(&self) -> &Board {
        &self.board
    }

    /// With the keyboard's handle, to read and change its keys.
    pub(crate) fn on<'a, I: HidIo>(&'a mut self, io: &'a mut I) -> Box<dyn KeepsKeys + 'a> {
        Box::new(Open { store: self, io })
    }
}

/// A keyboard's keys and its handle.
struct Open<'a, I> {
    store: &'a mut KeyStore,
    io: &'a mut I,
}

impl<I: HidIo> KeepsKeys for Open<'_, I> {
    fn ids(&self) -> (u16, u16) {
        self.store.ids
    }

    fn board(&self) -> &Board {
        &self.store.board
    }

    fn read_keys(&mut self) -> DeviceResult<Keys> {
        let KeyStore { ids, board, last } = &mut *self.store;
        *last = None;
        let mut link = Link::new(self.io, *ids, board);
        link.drop_queued();
        // Twice at most: once more after a factory reset in between.
        for _ in 0..2 {
            link.reset = false;
            let keys = read_all(&mut link, board)?;
            if !link.reset {
                *last = Some(keys.clone());
                // With another number of layers the table doesn't say what each is for.
                if board.roles.len() != usize::from(keys.map.layers) {
                    board.roles.clear();
                }
                return Ok(keys);
            }
        }
        Err(DeviceError::Protocol("the keyboard was reset while Candela read its keys".into()))
    }

    fn write_key(&mut self, change: &Change, saved: &Saved) -> Result<(), NotWritten> {
        let keys = match &self.store.last {
            Some(keys) => keys.clone(),
            None => self.read_keys()?,
        };
        let KeyStore { ids, board, last } = &mut *self.store;
        let own = Numbers::of(keys.protocol).map(|n| order(board, n, &saved.map)).unwrap_or_default();
        may_write(change, *ids, board, &keys, &own, saved).map_err(NotWritten::Refused)?;
        let mut link = Link::new(self.io, *ids, board);
        link.gate.known = Some(Known::of(&keys));
        let written = write_one(&mut link, change);
        // What it holds now, as far as it said so.
        if let Some(last) = last {
            match written {
                Ok(()) => last.map.set(change.at, change.to),
                Err(NotWritten::Changed(now) | NotWritten::NotTaken(now)) => last.map.set(change.at, now),
                Err(_) => {}
            }
        }
        written
    }
}

/// Reads everything (section 7, "Open" from step 2 on, and "Read everything").
fn read_all<I: HidIo>(link: &mut Link<'_, I>, board: &Board) -> DeviceResult<Keys> {
    let version = link.read(&Request::version())?.map(|r| u16::from_be_bytes([r[1], r[2]]));
    let protocol = match version {
        Some(v) if Numbers::of(v).is_some() => v,
        Some(v) => {
            return Err(DeviceError::Unsupported(format!(
                "the keyboard speaks VIA protocol {v}; Candela changes keys with 11, 12 and 13"
            )));
        }
        None => return Err(DeviceError::Unsupported("the keyboard's firmware was built without VIA, which its keys are changed with".into())),
    };
    let layers = link.read(&Request::layer_count())?.map_or(0, |r| r[1]);
    if !(1..=candela_core::keymap::does::LAYERS_MAX).contains(&layers) {
        return Err(DeviceError::Protocol(format!("the keyboard says it has {layers} layers")));
    }
    let mut map = Map::empty(layers, board.rows, board.cols, 0);
    link.gate.known = Some(Known { protocol, layers });
    let macros = link.read(&Request::macro_count())?.map_or(0, |r| r[1]);
    let size = 2 * map.keys.len();
    for offset in (0..size).step_by(BLOCK_MAX) {
        let len = BLOCK_MAX.min(size - offset);
        let request = Request::block(offset as u16, len as u8);
        let reply = link.read(&request)?.ok_or_else(|| not_known(&request))?;
        for (n, bytes) in map.keys[offset / 2..].iter_mut().zip(reply[request.answer.clone()].chunks_exact(2)) {
            *n = u16::from_be_bytes([bytes[0], bytes[1]]);
        }
    }
    check_size(link, board, &map)?;
    map.knobs = read_knobs(link, board, layers)?;
    let base = if gate::has_keychrons_own(link.gate.vendor) { layer_in_use(link)?.filter(|l| *l < layers) } else { None };
    Ok(Keys { protocol, map, macros, base })
}

/// Holds a few keys of each layer, read by their cell, against the map read in blocks:
/// with another size of the matrix they are other keys (section 7, "Open", step 5).
fn check_size<I: HidIo>(link: &mut Link<'_, I>, board: &Board, map: &Map) -> DeviceResult<()> {
    let mut cells: Vec<Cell> = board.cells().collect();
    cells.sort_unstable();
    for layer in 0..map.layers {
        for cell in [cells[0], cells[cells.len() / 2], cells[cells.len() - 1]] {
            let at = Spot::Key { layer, cell };
            let now = link.read_spot(at)?;
            if Some(now) != map.get(at) {
                return Err(DeviceError::Protocol(format!(
                    "the keyboard's {at} isn't where Candela's table has it, so Candela leaves its keys alone"
                )));
            }
        }
    }
    Ok(())
}

/// What turning each knob does on each layer; no knobs where the firmware has no list of
/// them.
fn read_knobs<I: HidIo>(link: &mut Link<'_, I>, board: &Board, layers: u8) -> DeviceResult<Vec<Vec<[u16; 2]>>> {
    let mut all = vec![Vec::new(); usize::from(layers)];
    for (layer, knobs) in (0..layers).zip(&mut all) {
        for knob in 0..board.knobs.len() as u8 {
            let mut both = [0; 2];
            for (turn, n) in [Turn::Left, Turn::Right].into_iter().zip(&mut both) {
                match link.read(&Request::read(Spot::Knob { layer, knob, turn }))? {
                    Some(r) => *n = u16::from_be_bytes([r[4], r[5]]),
                    None => return Ok(vec![Vec::new(); usize::from(layers)]),
                }
            }
            knobs.push(both);
        }
    }
    Ok(all)
}

/// The layer below all others now, where Keychron's firmware says it can be asked (section
/// 10). `None` where it can't, or doesn't answer.
fn layer_in_use<I: HidIo>(link: &mut Link<'_, I>) -> DeviceResult<Option<u8>> {
    let mut ask = |request: Request| match link.read(&request) {
        Err(DeviceError::Timeout) => Ok(None),
        r => r,
    };
    let Some(protocol) = ask(Request::keychron_protocol())? else { return Ok(None) };
    let Some(features) = ask(Request::keychron_features())? else { return Ok(None) };
    let first = match (protocol[1], protocol[3]) {
        (4.., _) => features[6],
        (_, 1 | 3) => features[1],
        (_, 2 | 4) => features[2],
        _ => return Ok(None),
    };
    if first & 1 == 0 {
        return Ok(None);
    }
    Ok(ask(Request::keychron_layer())?.map(|r| r[1]))
}

/// Changes one key (section 7, "Change one key"). The caller checked the change against
/// the rules. Another program that begins to use the keyboard meanwhile holds back what
/// is still to go out ([`qmk_guard`]): before the write the key isn't changed; after it
/// the key went out, and only its reading back is owed ([`NotWritten::Unchecked`]).
fn write_one<I: HidIo>(link: &mut Link<'_, I>, change: &Change) -> Result<(), NotWritten> {
    let before = |e: DeviceError| if qmk_guard::held(&e) { NotWritten::Refused(qmk_guard::KEYS_REFUSED.into()) } else { e.into() };
    let after = |e: DeviceError| if qmk_guard::held(&e) { NotWritten::Unchecked } else { e.into() };
    let now = link.read_spot(change.at).map_err(before)?;
    if now == change.to {
        return Ok(());
    }
    if now != change.was {
        return Err(NotWritten::Changed(now));
    }
    link.gate.write = Some((change.at, change.to));
    let echo = link.ask(&Request::write(change.at, change.to), WRITE_TIMEOUT);
    link.gate.write = None;
    match echo {
        // Without its echo it may still be carried out: the read below tells.
        Ok(Some(_)) | Err(DeviceError::Timeout) => {}
        Ok(None) => return Err(NotWritten::Device(not_known(&Request::write(change.at, change.to)))),
        // Held back: it didn't go out.
        Err(e) => return Err(before(e)),
    }
    if link.read_spot(change.at).map_err(after)? == change.to {
        return Ok(());
    }
    std::thread::sleep(READ_AGAIN_AFTER);
    match link.read_spot(change.at).map_err(after)? {
        now if now == change.to => Ok(()),
        now => Err(NotWritten::NotTaken(now)),
    }
}

fn not_known(request: &Request) -> DeviceError {
    DeviceError::Unsupported(format!("the keyboard's firmware doesn't know the request {:02X}", request.bytes[0]))
}

/// The keyboard's handle behind the allow-list.
struct Link<'a, I> {
    io: &'a mut I,
    gate: Gate<'a>,
    /// The keyboard said meanwhile that it was reset.
    reset: bool,
}

impl<'a, I: HidIo> Link<'a, I> {
    fn new(io: &'a mut I, ids: (u16, u16), board: &'a Board) -> Self {
        Self { io, gate: Gate { vendor: ids.0, board, known: None, write: None }, reset: false }
    }

    /// Reads and drops what was queued before the first request.
    fn drop_queued(&mut self) {
        let mut buf = [0; REPORT_LEN];
        for _ in 0..SKIP_MAX {
            if !matches!(self.io.read_timeout(&mut buf, 0), Ok(n) if n > 0) {
                break;
            }
        }
    }

    /// Sends `request`, the one place anything is sent from, and waits for its reply;
    /// `None`: the firmware doesn't know it.
    fn ask(&mut self, request: &Request, timeout: Duration) -> DeviceResult<Option<Report>> {
        let mut out = [0; REPORT_LEN + 1];
        out[1..].copy_from_slice(&request.bytes);
        if let Err(why) = self.gate.check(&out) {
            tracing::warn!("via_keymap: refused a request: {why}");
            return Err(DeviceError::Protocol(format!("Candela refused to send a request: {why}")));
        }
        self.io.write(&out).map_err(classify)?;
        let deadline = Instant::now() + timeout;
        let mut buf = [0; REPORT_LEN];
        for _ in 0..=SKIP_MAX {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let wait = i32::try_from(left.as_millis().max(1)).unwrap_or(i32::MAX);
            let n = match self.io.read_timeout(&mut buf, wait) {
                Ok(n) => n,
                Err(DeviceError::Timeout) => break,
                Err(e) => return Err(classify(e)),
            };
            if n < REPORT_LEN {
                continue;
            }
            if request.answered_by(&buf) {
                return Ok(Some(buf));
            }
            if request.unhandled_in(&buf) {
                return Ok(None);
            }
            self.reset |= buf.starts_with(&RESET_REPORT);
        }
        Err(DeviceError::Timeout)
    }

    /// Asks something that changes nothing, once more without a reply.
    fn read(&mut self, request: &Request) -> DeviceResult<Option<Report>> {
        match self.ask(request, READ_TIMEOUT) {
            Err(DeviceError::Timeout) => self.ask(request, READ_TIMEOUT),
            r => r,
        }
    }

    /// The number at one spot now.
    fn read_spot(&mut self, at: Spot) -> DeviceResult<u16> {
        let request = Request::read(at);
        let reply = self.read(&request)?.ok_or_else(|| not_known(&request))?;
        Ok(u16::from_be_bytes([reply[4], reply[5]]))
    }
}
