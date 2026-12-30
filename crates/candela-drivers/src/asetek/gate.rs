//! The allow-list, and [`Port`], the one place where a message or a control request
//! leaves the driver.
//!
//! The allow-list is exactly section 6, by variant and product id, the complement of
//! section 11 (instruction 10):
//!
//! - G5 (`0c02`, `0c03`, `0c07`, `0c08`, `0c09`, `0c0a`): the configuration message in
//!   its one shape (only the colour and "lit" free, dark with no colour), the fan curve
//!   (six points, at full speed by 60 °C, no duty below Candela's fan floor), the pump
//!   with 32 to 42, the status request;
//! - G6 (`0c12`, `0c13`, `0c15`): the reads `AA`, `A9`, `31`, `41 c`; the pump `30` with
//!   50 to 100; a fan's duty `42 c` with Candela's floor to 100; a fan's curve `40 c`
//!   (seven points, as on G5); the still colour `56 02` with the same colour twice, and
//!   `55 01`; a fan channel `c` only below the model's count;
//! - `0c16`: the reads alone;
//! - control requests: `40 02 0002` (clear to send) on every one, `40 02 0001` (empty
//!   the buffers) on G5 only, index 0. Through Silicon Labs' library no control request
//!   goes out at all: the link empties both buffers before every write, on G6 too
//!   (FanControl's way), with the library's own call and no request of Candela's.
//!
//! Everything else is refused before the link sees a byte: the store message `21`, the
//! fixed fan duty `12`, `22`, `23`, the safety profile `4A` and `4B`, the pump mode `32`,
//! the alert's `5E` and `5F`, the other effects and Open Link Hub's LED mode, every
//! other control request, and anything at all to a device that isn't one of the ten
//! (`2433:b200`, `1b1c:0c04`). A USB reset isn't in [`super::link::Link`] at all.

use super::link::{Fault, Link, LinkResult};
use super::models::{Model, Variant, model_of};
use super::wire::{
    BRIDGE, CLEAR_TO_SEND, CONFIG_LEN, EMPTY_BUFFERS, FAN_LOWEST, FULL, FULL_BY, G5_CURVE_LEN, G5_PUMP_HIGHEST,
    G5_PUMP_LOWEST, G6_CURVE_LEN, Message, PUMP_FLOOR, command,
};
use crate::corsair_guard::{Guard, Held};
use std::time::{Duration, Instant};

/// How long to wait for the lock other Corsair programs share.
const LOCK_WAIT_MS: u32 = 500;
/// The longest answer read.
const READ_LEN: usize = 64;
/// Old G6 answers taken before a request, at most, and how long each read waits
/// (Open Link Hub empties pending input with a 5 ms read, section 3.2).
const DRAIN_MAX: usize = 8;
const DRAIN_WAIT: Duration = Duration::from_millis(5);
/// Through Silicon Labs' library, after an answer of unknown length was read only in
/// part ([`Message::answer_unknown`]), the next write to the cooler waits this long, in
/// the same opening or the next (whether closing and opening again take longer isn't
/// known), so that the rest of that answer has arrived before the flush empties it, and
/// isn't read as the start of the next answer (third fix round, point 6). It is waited
/// out before the lock other Corsair programs share is taken, so they don't wait for it
/// (fourth fix round, point 2). The only
/// serial speed the descriptions name is the 115200 baud Corsair's driver sets at each
/// opening (`corsair-axi.md` 3.5; there may be no serial line behind the bridge at
/// all, and then the bytes come faster): the longest answer, 32 bytes of 10 bits each
/// with start and stop bit, takes 320 / 115200 s, under 3 ms. 30 ms is ten times that
/// and more, and covers USB's 1 ms frames.
pub(crate) const REST_OF_ANSWER: Duration = Duration::from_millis(30);

/// What may go to one cooler.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Gate {
    model: &'static Model,
}

impl Gate {
    /// The gate of a device with these ids: one of the ten Corsair coolers, or none.
    pub fn for_device(vid: u16, pid: u16) -> Option<Self> {
        model_of(vid, pid).map(|model| Self { model })
    }

    pub fn model(&self) -> &'static Model {
        self.model
    }

    /// Whether the vendor control request `request`, `value`, `index` may go out.
    pub fn control(&self, request: u8, value: u16, index: u16) -> Result<(), String> {
        let ok = request == BRIDGE
            && index == 0
            && match value {
                CLEAR_TO_SEND => true,
                EMPTY_BUFFERS => self.model.variant == Variant::G5,
                _ => false,
            };
        if ok {
            Ok(())
        } else {
            Err(format!(
                "{}: the control request 40 {request:02X} {value:04X} {index:04X} isn't on the allow-list of the {}",
                super::DRIVER,
                self.model.name
            ))
        }
    }

    /// Whether message `m` may go out.
    pub fn message(&self, m: &[u8]) -> Result<(), String> {
        if allowed(self.model, m) {
            Ok(())
        } else {
            let hex: Vec<String> = m.iter().map(|b| format!("{b:02X}")).collect();
            Err(format!(
                "{}: [{}] isn't on the allow-list of the {}",
                super::DRIVER,
                hex.join(" "),
                self.model.name
            ))
        }
    }
}

/// The allow-list itself.
fn allowed(model: &Model, m: &[u8]) -> bool {
    use command::*;
    // Only a model of the table, as it is there.
    if model_of(super::models::CORSAIR, model.pid) != Some(model) {
        return false;
    }
    let fan = |c: u8| c < model.fans;
    let writes = !model.reads_only;
    match (model.variant, m) {
        (Variant::G5, [CONFIG, ..]) => writes && configuration(m),
        (Variant::G5, [CURVE, 0, points @ ..]) => writes && m.len() == G5_CURVE_LEN && curve::<6>(points),
        (Variant::G5, &[PUMP, level]) => writes && (G5_PUMP_LOWEST..=G5_PUMP_HIGHEST).contains(&level),
        (Variant::G5, [STATUS, 0, 0, 0]) => true,
        (Variant::G6, [FIRMWARE] | [LIQUID] | [PUMP_SPEED]) => true,
        (Variant::G6, &[FAN_SPEED, c]) => fan(c),
        (Variant::G6, &[PUMP_DUTY, p]) => writes && (PUMP_FLOOR..=FULL).contains(&p),
        (Variant::G6, &[FAN_DUTY, c, d]) => writes && fan(c) && (FAN_LOWEST..=FULL).contains(&d),
        (Variant::G6, [FAN_CURVE, c, points @ ..]) => {
            writes && fan(*c) && m.len() == G6_CURVE_LEN && curve::<7>(points)
        }
        (Variant::G6, &[COLOURS, 2, r, g, b, r2, g2, b2]) => writes && [r, g, b] == [r2, g2, b2],
        (Variant::G6, [SHIFT, 1]) => writes,
        _ => false,
    }
}

/// The G5 configuration message in its one shape (section 4.1): colour 1 and "lit"
/// free, dark with no colour; colour 2 none; the alert red at 45 °C and on; no fading
/// or blinking; PWM fans.
fn configuration(m: &[u8]) -> bool {
    let &[_, r, g, b, ref fixed_a @ .., lit, 0, 0, 1, 0, 1] = m else {
        return false;
    };
    m.len() == CONFIG_LEN
        && fixed_a == [0, 0, 0, 0xFF, 0, 0, 0x2D, 0, 0]
        && match lit {
            1 => true,
            0 => [r, g, b] == [0, 0, 0],
            _ => false,
        }
}

/// A curve of `N` points, temperatures then duties: temperatures rising, none above
/// 60 °C and the last at 60 °C; duties rising, none below Candela's fan floor or above
/// 100 %, the last 100 %. So every curve is at full speed by 60 °C.
fn curve<const N: usize>(points: &[u8]) -> bool {
    if points.len() != 2 * N {
        return false;
    }
    let (temps, duties) = points.split_at(N);
    let rising = |v: &[u8]| v.windows(2).all(|w| w[0] <= w[1]);
    rising(temps)
        && rising(duties)
        && temps.iter().all(|&t| t <= FULL_BY)
        && duties.iter().all(|d| (FAN_LOWEST..=FULL).contains(d))
        && temps.last() == Some(&FULL_BY)
        && duties.last() == Some(&FULL)
}

/// The link with its allow-list: the only way to the cooler.
pub(crate) struct Port<L> {
    link: L,
    gate: Gate,
    guard: Guard,
    /// How long an answer may take.
    reply: Duration,
    /// The next write to the cooler waits until then ([`REST_OF_ANSWER`]).
    rest_until: Option<Instant>,
}

#[cfg(test)]
thread_local! {
    /// Whether this thread held the shared lock while it waited out each rest.
    pub(crate) static RESTED_HOLDING: std::cell::RefCell<Vec<bool>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl<L: Link> Port<L> {
    pub fn new(link: L, gate: Gate, guard: Guard, reply: Duration) -> Self {
        Self {
            link,
            gate,
            guard,
            reply,
            rest_until: None,
        }
    }

    pub fn model(&self) -> &'static Model {
        self.gate.model
    }

    /// Whether the bridge's control requests go out on this way
    /// ([`Link::takes_requests`]): raw USB, not Silicon Labs' library.
    pub fn takes_requests(&self) -> bool {
        self.link.takes_requests()
    }

    /// The exchanges until [`Port::unhold`] share one opening of the cooler
    /// ([`Link::hold`]); the lock Corsair programs share is still taken for each.
    pub fn hold(&mut self) {
        self.link.hold();
    }

    pub fn unhold(&mut self) {
        self.link.unhold();
    }

    /// Takes the cooler, with the lock Corsair programs share, until the session ends;
    /// first waits out the rest an answer read in part asked for, without the lock.
    pub fn session(&mut self) -> LinkResult<Session<'_, L>> {
        self.rest();
        let held = self.guard.lock(LOCK_WAIT_MS).ok_or(Fault::Busy)?;
        self.link.take()?;
        Ok(Session { port: self, _held: held })
    }

    /// `m` and its answer, in a session of their own. A message off the list doesn't
    /// even take the cooler.
    pub fn exchange(&mut self, m: &Message) -> LinkResult<Vec<u8>> {
        self.gate.message(m.bytes()).map_err(Fault::Refused)?;
        self.session()?.exchange(m)
    }

    /// Waits until the rest an answer read in part asked for is over ([`REST_OF_ANSWER`]):
    /// rest, then the flush and the write.
    fn rest(&mut self) {
        let Some(until) = self.rest_until.take() else {
            return;
        };
        #[cfg(test)]
        RESTED_HOLDING.with(|r| r.borrow_mut().push(crate::corsair_guard::HOLDING.get()));
        std::thread::sleep(until.saturating_duration_since(Instant::now()));
    }
}

/// The cooler, taken for one exchange; let go of when this ends.
pub(crate) struct Session<'a, L: Link> {
    port: &'a mut Port<L>,
    _held: Held,
}

impl<L: Link> Session<'_, L> {
    /// The only control request that goes out, on a way that takes control requests
    /// ([`Link::takes_requests`]); on Silicon Labs' library nothing goes out for it.
    pub fn control(&mut self, value: u16) -> LinkResult<()> {
        self.port.gate.control(BRIDGE, value, 0).map_err(Fault::Refused)?;
        if !self.port.link.takes_requests() {
            return Ok(());
        }
        self.port.link.vendor_out(BRIDGE, value, 0)
    }

    /// The only write.
    fn send(&mut self, m: &Message) -> LinkResult<()> {
        self.port.gate.message(m.bytes()).map_err(Fault::Refused)?;
        self.port.link.write(m.bytes())
    }

    /// `m` and its answer: on G5 after the request that empties the bridge's buffers
    /// (as liquidctl sends it before each message), on G6 after taking any old answers
    /// that wait; through Silicon Labs' library neither, as the link empties both
    /// buffers before every write (as FanControl does). Nothing goes out, not even that
    /// request, for a message off the list. Through the library the read asks for the
    /// answer's known length, else only for the bytes the driver checks
    /// ([`Message::reply_len`]): the library "returns what has arrived, which can be less
    /// than wanted" (`corsair-axi.md`), but whether it returns at once with fewer bytes
    /// than asked for, or waits out its time limit first, isn't known, so no read asks
    /// for more than it needs. After an answer of unknown length the next write to the
    /// cooler, in this opening or the next, waits [`REST_OF_ANSWER`] ([`Port::session`]);
    /// what has arrived by then is emptied with both buffers before it.
    pub fn exchange(&mut self, m: &Message) -> LinkResult<Vec<u8>> {
        self.port.gate.message(m.bytes()).map_err(Fault::Refused)?;
        let raw = self.port.link.takes_requests();
        match self.port.gate.model.variant {
            _ if !raw => {}
            Variant::G5 => self.control(EMPTY_BUFFERS)?,
            Variant::G6 => self.drain()?,
        }
        self.send(m)?;
        let mut buf = [0u8; READ_LEN];
        let len = if raw { READ_LEN } else { m.reply_len().min(READ_LEN) };
        let n = self.port.link.read(&mut buf[..len], self.port.reply)?;
        if !raw && m.answer_unknown() {
            self.port.rest_until = Some(Instant::now() + REST_OF_ANSWER);
        }
        Ok(buf[..n.min(len)].to_vec())
    }

    /// Takes the answers that wait (another program's, or one that came late), so none
    /// passes for the next message's. Reads send nothing.
    fn drain(&mut self) -> LinkResult<()> {
        let mut buf = [0u8; READ_LEN];
        for _ in 0..DRAIN_MAX {
            match self.port.link.read(&mut buf, DRAIN_WAIT) {
                Err(Fault::Timeout) => break,
                Err(Fault::Gone) => return Err(Fault::Gone),
                Ok(_) | Err(_) => {}
            }
        }
        Ok(())
    }
}

impl<L: Link> Drop for Session<'_, L> {
    fn drop(&mut self) {
        self.port.link.give_back();
    }
}
