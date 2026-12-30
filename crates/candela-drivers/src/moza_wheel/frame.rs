//! MOZA's serial frames (`docs/protocols/sim-wheels.md`, sections 4 and 5): the
//! allow-list ([`allowed`]), the only way to build one ([`build`]) and the reader of
//! what comes back.

/// The start byte. Sent twice wherever it appears from the third byte on.
const START: u8 = 0x7E;
/// The checksum starts from this.
const SEED: u8 = 0x0D;
const LONGEST: usize = 64;

/// Bus addresses (section 3.1).
pub(super) const BASE: u8 = 0x12;
pub(super) const MOTOR: u8 = 0x13;
pub(super) const RIM: u8 = 0x17;
pub(super) const ES_RIM: u8 = 0x18;

/// Every message Candela may send (section 6); all others, and with them all of
/// section 11 (force feedback, the motor, every setting, firmware, resets), can't be
/// built. Device, command bytes and value ranges are all part of it.
pub(super) fn allowed(group: u8, device: u8, payload: &[u8]) -> bool {
    // Entries of LED index, red, green, blue; one to five of them. A colour byte
    // of 7E isn't sent (section 5).
    let entries = |e: &[u8], leds: u8| {
        !e.is_empty()
            && e.len() <= 20
            && e.len().is_multiple_of(4)
            && e.chunks(4).all(|c| c[0] < leds && !c[1..].contains(&START))
    };
    match (group, device, payload) {
        // Is a rim there, and is it still there?
        (0x09, RIM, []) | (0x00, RIM | ES_RIM, []) => true,
        // Model names; the base's part string and hardware version.
        (0x07, RIM | ES_RIM | BASE, [0x01]) => true,
        (0x0F | 0x08, MOTOR, [0x01]) => true,
        // The rim's telemetry mode, read only.
        (0x40, RIM, [0x1C, 0x00, 0x00]) => true,
        // A rim's live colours and bitmask.
        (0x3F, RIM, [0x19, 0 | 1, e @ ..]) => entries(e, 18),
        (0x3F, RIM, [0x1A, 0 | 1, m @ ..]) => {
            let [l0, l1, l2, l3, w0, w1, w2, w3] = m else {
                return false;
            };
            let bits = u32::from_le_bytes([*l0, *l1, *l2, *l3]);
            let window = u32::from_le_bytes([*w0, *w1, *w2, *w3]);
            bits < 1 << 18 && window < 1 << 18
        }
        // The ES's bitmask, to the base's motor controller and nowhere else.
        (0x41, MOTOR, [0xFD, 0xDE, 0, 0, high, _]) => *high <= 0x03,
        // The base's light bars.
        (0x20, BASE, [0x1A, 0 | 1, e @ ..]) => entries(e, 9),
        (0x20, BASE, [0x1B, 0 | 1, _, high, 0, 0]) => *high <= 0x01,
        _ => false,
    }
}

/// A frame as it goes on the wire, or `None` for one that isn't on the allow-list.
pub(super) fn build(group: u8, device: u8, payload: &[u8]) -> Option<Vec<u8>> {
    if !allowed(group, device, payload) {
        return None;
    }
    let mut out = vec![START, payload.len() as u8];
    for &b in [group, device].iter().chain(payload) {
        out.push(b);
        if b == START {
            out.push(b);
        }
    }
    let sum = out.iter().fold(SEED, |s, &b| s.wrapping_add(b));
    out.push(sum);
    if sum == START {
        out.push(sum);
    }
    Some(out)
}

/// A frame from the bus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Reply {
    pub(super) group: u8,
    pub(super) device: u8,
    pub(super) payload: Vec<u8>,
}

impl Reply {
    /// Whether it answers a request (section 5): the group plus 80, the address
    /// with its digits swapped, and the request's command byte.
    pub(super) fn answers(&self, group: u8, device: u8, command: Option<u8>) -> bool {
        self.group == group | 0x80
            && self.device == device.rotate_left(4)
            && command.is_none_or(|c| self.payload.first() == Some(&c))
    }
}

/// Puts the byte stream together again: frames may come joined or cut anywhere.
#[derive(Default)]
pub(super) struct Reader {
    pending: Vec<u8>,
}

enum Step {
    /// The frame isn't all there yet.
    More,
    /// Not a frame: drop this many bytes and look again.
    Skip(usize),
    Frame(Reply, usize),
}

impl Reader {
    pub(super) fn feed(&mut self, data: &[u8]) -> Vec<Reply> {
        self.pending.extend_from_slice(data);
        let mut out = Vec::new();
        loop {
            match step(&self.pending) {
                Step::More => return out,
                Step::Skip(n) => {
                    self.pending.drain(..n);
                }
                Step::Frame(reply, n) => {
                    self.pending.drain(..n);
                    out.push(reply);
                }
            }
        }
    }
}

fn step(buf: &[u8]) -> Step {
    match buf.iter().position(|&b| b == START) {
        None if buf.is_empty() => return Step::More,
        None => return Step::Skip(buf.len()),
        Some(0) => {}
        Some(n) => return Step::Skip(n),
    }
    let Some(&n) = buf.get(1) else {
        return Step::More;
    };
    let n = usize::from(n);
    if n > LONGEST {
        return Step::Skip(1);
    }
    // Group, device, payload and checksum, each doubled 7E counted once.
    let mut body = Vec::with_capacity(n + 3);
    let mut at = 2;
    let mut sum_until = at;
    while body.len() < n + 3 {
        let Some(&b) = buf.get(at) else {
            return Step::More;
        };
        sum_until = at;
        at += 1;
        if b == START {
            match buf.get(at) {
                None => return Step::More,
                Some(&START) => at += 1,
                // A single 7E starts another frame: this one was cut short.
                Some(_) => return Step::Skip(at - 1),
            }
        }
        body.push(b);
    }
    let sum = buf[..sum_until]
        .iter()
        .fold(SEED, |s, &b| s.wrapping_add(b));
    if body.pop() != Some(sum) {
        return Step::Skip(1);
    }
    let payload = body.split_off(2);
    Step::Frame(
        Reply {
            group: body[0],
            device: body[1],
            payload,
        },
        at,
    )
}
