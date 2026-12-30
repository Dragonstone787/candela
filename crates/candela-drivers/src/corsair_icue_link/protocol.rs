//! The iCUE LINK System Hub's packets, from the research note
//! `docs/research/corsair-icue-link.md` (§2–§6; OpenLinkHub, OpenRGB and
//! FanControl.CorsairLink read for facts, plus their published captures).
//!
//! Every command is one 512-byte output report, `<target> 01 <command> <arguments>`
//! padded with zeros (hidapi takes it with the report-id byte `00` in front: 513
//! bytes), and the hub answers each with one 512-byte input report,
//! `00 00 <echo of the command's first byte> <status> …`. Data is read and written
//! through endpoints opened on a handle: handle 1 for one-off reads and writes,
//! handle 0 for the colour stream. The target is `00`, the hub, except when a
//! self-describing device is asked for its description: then it is the device's
//! channel. Nothing goes to the power supply's address `19`, reads included
//! (`docs/protocols/corsair-icue-link.md`, section 11).
//!
//! Only the commands [`Gate`] lets through are ever sent (the research note's
//! whitelist, §8, and section 11 of the description): the firmware version, the two
//! mode switches, opening, reading and closing the device list, speeds, temperatures,
//! the LEDs the hub measured and a device's description, the speed write with every
//! channel that gets a speed, and colour frames on handle 0. Nothing that writes the
//! hub's stored LED tables, its lighting or fan profiles, a fan's own effects or its
//! firmware.

/// Bytes of every report, without the report-id byte.
pub const PAYLOAD: usize = 512;
/// A write as hidapi takes it: the report-id byte `00`, then the payload.
pub const REPORT: usize = PAYLOAD + 1;
/// The most bytes of a block one write carries: the payload minus `<target> 01 06 <handle>`.
pub const PIECE: usize = PAYLOAD - 4;

/// Status byte: done.
pub const OK: u8 = 0x00;
/// Status byte: the hub isn't in software mode (it fell back, another program
/// switched it, or it has only just switched).
pub const WRONG_MODE: u8 = 0x03;

/// Commands to the hub itself.
pub const HUB: u8 = 0x00;
/// The highest channel a device list may name: 24 devices on two ports, and a little
/// room for firmware that counts differently. More means the reply is garbled.
pub const MAX_CHANNELS: u8 = 32;

/// The address of the power supply on a chain (hex 19; no channel of the hub): nothing
/// is ever sent to it (section 11 of the description, third check).
pub const PSU: u8 = 0x19;
/// Most LEDs on one port of a COMMANDER DUO.
pub const DUO_PORT_LEDS: u16 = 50;

/// Asks for the firmware version (works before software mode).
pub const FIRMWARE: [u8; 2] = [0x02, 0x13];
/// Takes the hub: Candela sets its lighting and every fan and pump.
pub const SOFTWARE_MODE: [u8; 4] = [0x01, 0x03, 0x00, 0x02];
/// Hands the hub back: it runs the lighting and fan settings stored in it.
pub const HARDWARE_MODE: [u8; 4] = [0x01, 0x03, 0x00, 0x01];
/// Reads the endpoint open on handle 1; sent again for the rest of a long answer.
pub const READ: [u8; 2] = [0x08, 0x01];
/// Opens the colour endpoint on handle 0.
pub const OPEN_COLOURS: [u8; 3] = [0x0D, 0x00, ep::COLOURS];

/// Endpoints.
pub mod ep {
    /// The devices on the chains.
    pub const DEVICES: u8 = 0x36;
    /// Fan and pump speeds.
    pub const SPEEDS: u8 = 0x17;
    /// Temperatures.
    pub const TEMPERATURES: u8 = 0x21;
    /// Speed set points (written).
    pub const SET_SPEEDS: u8 = 0x18;
    /// The colour stream (handle 0).
    pub const COLOURS: u8 = 0x22;
    /// A self-describing device's description, asked of the device's channel.
    pub const DESCRIPTION: u8 = 0x40;
    /// What the hub measured on each channel: connected, and how many LEDs.
    pub const MEASURED: u8 = 0x20;
}

/// The data type that heads each read answer and write block.
pub mod data_type {
    pub const DEVICES: [u8; 2] = [0x21, 0x00];
    pub const SPEEDS: [u8; 2] = [0x25, 0x00];
    pub const TEMPERATURES: [u8; 2] = [0x10, 0x00];
    pub const SET_SPEEDS: [u8; 2] = [0x07, 0x00];
    pub const COLOURS: [u8; 2] = [0x12, 0x00];
    pub const DESCRIPTION: [u8; 2] = [0x58, 0x00];
}

/// Closes handle 1 (the endpoint byte follows, as every source sends it).
pub fn close(endpoint: u8) -> [u8; 4] {
    [0x05, 0x01, 0x01, endpoint]
}

/// Opens `endpoint` on handle 1.
pub fn open(endpoint: u8) -> [u8; 3] {
    [0x0D, 0x01, endpoint]
}

/// The report for `command` to `target`: the report-id byte, the target, `01`, the
/// command, zeros up to 513 bytes.
pub fn report(target: u8, command: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; REPORT];
    r[1] = target;
    r[2] = 0x01;
    let n = command.len().min(REPORT - 3);
    r[3..3 + n].copy_from_slice(&command[..n]);
    r
}

/// A write block: `<length u16 LE> 00 00 <data type> <data>`; the length counts the
/// data type and the data (iCUE's own frames agree, research §2.4).
pub fn block(data_type: [u8; 2], data: &[u8]) -> Vec<u8> {
    let len = u16::try_from(data.len() + 2).unwrap_or(u16::MAX);
    let mut b = Vec::with_capacity(data.len() + 6);
    b.extend_from_slice(&len.to_le_bytes());
    b.extend_from_slice(&[0x00, 0x00]);
    b.extend_from_slice(&data_type);
    b.extend_from_slice(data);
    b
}

/// The speed write: `(channel, percent)` for every fan and pump, in percent mode
/// (pumps take nothing else). Each entry is `channel, 00, percent u16 LE`.
pub fn speeds(sets: &[(u8, u8)]) -> Vec<u8> {
    let mut data = Vec::with_capacity(1 + 4 * sets.len());
    data.push(u8::try_from(sets.len()).unwrap_or(u8::MAX));
    for &(channel, percent) in sets {
        data.extend_from_slice(&[channel, 0x00, percent.min(100), 0x00]);
    }
    let mut command = vec![0x06, 0x01];
    command.extend(block(data_type::SET_SPEEDS, &data));
    command
}

/// One frame of the colour stream: the block of every LED's red, green and blue cut
/// into pieces of at most [`PIECE`] bytes, the first sent as `06 00 <piece>`, the
/// rest as `07 00 <piece>`. There is no commit: the frame shows when the last piece
/// arrives.
pub fn colour_commands(rgb: &[u8]) -> Vec<Vec<u8>> {
    let b = block(data_type::COLOURS, rgb);
    b.chunks(PIECE)
        .enumerate()
        .map(|(i, piece)| {
            let mut c = Vec::with_capacity(piece.len() + 2);
            c.extend_from_slice(&[if i == 0 { 0x06 } else { 0x07 }, 0x00]);
            c.extend_from_slice(piece);
            c
        })
        .collect()
}

/// An answer: the echoed command byte, the status, and what follows them (for a
/// read: the data type, then the data; for the rest of a long read: data).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reply<'a> {
    pub echo: u8,
    pub status: u8,
    pub rest: &'a [u8],
}

/// Splits an answer (the 512 payload bytes hidapi returns).
pub fn reply(payload: &[u8]) -> Option<Reply<'_>> {
    (payload.len() >= 4).then(|| Reply {
        echo: payload[2],
        status: payload[3],
        rest: &payload[4..],
    })
}

/// The hub's firmware version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Firmware {
    pub major: u8,
    pub minor: u8,
    pub build: u16,
}

impl Firmware {
    /// Channels per port: 12 from firmware 2.4.438, which took the hub to 24
    /// devices; 7 before [inferred from a capture].
    pub fn channels_per_port(self) -> u8 {
        if self >= (Firmware { major: 2, minor: 4, build: 438 }) { 12 } else { 7 }
    }
}

impl std::fmt::Display for Firmware {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.build)
    }
}

/// The answer to [`FIRMWARE`]: major, minor, build (u16 LE).
pub fn parse_firmware(payload: &[u8]) -> Option<Firmware> {
    let r = reply(payload)?;
    if r.echo != FIRMWARE[0] || r.status != OK || r.rest.len() < 4 {
        return None;
    }
    Some(Firmware {
        major: r.rest[0],
        minor: r.rest[1],
        build: u16::from_le_bytes([r.rest[2], r.rest[3]]),
    })
}

/// A parse that may need the rest of a long answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Walk<T> {
    Done(T),
    /// The data stops before the end: read on.
    More,
}

/// One device on the chains.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// 1–12 on the first LINK port, 13–24 on the second (firmware 2.4.438 on).
    pub channel: u8,
    /// Device type and model (research §4).
    pub kind: u8,
    pub model: u8,
    /// The device's own id: 26 upper-case hex digits, the same for its whole life.
    pub id: String,
    /// The device list names it (a COMMANDER DUO's second port may have no record of
    /// its own).
    pub listed: bool,
}

/// The device list (endpoint `36`), from the byte after its data type: the highest
/// channel in use, then a record per channel from 1: `00 00 <type> <model> 00 00 05
/// <id length>` and the id in ASCII. An empty channel is 8 zero bytes.
pub fn parse_devices(data: &[u8]) -> Result<Walk<Vec<Record>>, String> {
    let Some(&highest) = data.first() else {
        return Ok(Walk::More);
    };
    if highest > MAX_CHANNELS {
        return Err(format!("the device list names {highest} channels"));
    }
    let mut at = 1;
    let mut out = Vec::new();
    for channel in 1..=highest {
        let Some(head) = data.get(at..at + 8) else {
            return Ok(Walk::More);
        };
        let (kind, model, id_len) = (head[2], head[3], usize::from(head[7]));
        if id_len > 64 {
            return Err(format!("channel {channel}: an id of {id_len} bytes"));
        }
        let Some(id) = data.get(at + 8..at + 8 + id_len) else {
            return Ok(Walk::More);
        };
        at += 8 + id_len;
        if kind == 0 && id_len == 0 {
            continue;
        }
        if !id.iter().all(u8::is_ascii_alphanumeric) {
            return Err(format!("channel {channel}: a garbled id"));
        }
        out.push(Record {
            channel,
            kind,
            model,
            id: String::from_utf8_lossy(id).into_owned(),
            listed: true,
        });
    }
    Ok(Walk::Done(out))
}

/// Speeds or temperatures (endpoints `17` and `21`), from the byte after the data
/// type: a count, then per channel from 0 (the hub itself) `<status> <value i16
/// LE>`. Values whose status isn't OK are `None`. Entries past the data are left
/// out.
pub fn parse_values(data: &[u8]) -> Result<Walk<Vec<Option<i16>>>, String> {
    let Some(&count) = data.first() else {
        return Ok(Walk::More);
    };
    if count > MAX_CHANNELS + 2 {
        return Err(format!("{count} readings"));
    }
    let out = (0..usize::from(count))
        .map_while(|i| data.get(1 + 3 * i..4 + 3 * i))
        .map(|e| (e[0] == OK).then(|| i16::from_le_bytes([e[1], e[2]])))
        .collect();
    Ok(Walk::Done(out))
}

/// What the hub measured (endpoint `20`), from the byte after its data type: the
/// highest channel N, then per channel from 0 to N `<state u16 LE> <LEDs u16 LE>`
/// (N + 1 entries, as far as the answer goes: section 7 of the description, corrected
/// in the third check), state 2 connected. A channel in another state has no LEDs.
pub fn parse_measured(data: &[u8]) -> Result<Walk<Vec<u16>>, String> {
    let Some(&highest) = data.first() else {
        return Ok(Walk::More);
    };
    if highest > MAX_CHANNELS {
        return Err(format!("{highest} measured channels"));
    }
    let leds = data[1..]
        .chunks_exact(4)
        .take(usize::from(highest) + 1)
        .map(|e| if e[..2] == [0x02, 0x00] { u16::from_le_bytes([e[2], e[3]]) } else { 0 })
        .collect();
    Ok(Walk::Done(leds))
}

/// What a self-describing device (type `1A`) says of itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Description {
    /// Its model name (`""` when it gives none).
    pub name: String,
    pub leds: u16,
}

/// A description (endpoint `40`), from the byte after its data type: two bytes, a
/// length L (u16 LE), then L bytes of fields `<id> <length> <value>`. Field 3 is
/// the model name, field 12 one byte per LED [1 src: OpenLinkHub].
pub fn parse_description(data: &[u8]) -> Result<Walk<Description>, String> {
    let Some(l) = data.get(2..4) else {
        return Ok(Walk::More);
    };
    let len = usize::from(u16::from_le_bytes([l[0], l[1]]));
    if len > 2048 {
        return Err(format!("a description of {len} bytes"));
    }
    let Some(fields) = data.get(4..4 + len) else {
        return Ok(Walk::More);
    };
    let (mut name, mut leds) = (String::new(), None);
    let mut at = 0;
    while at + 2 <= fields.len() {
        let (id, n) = (fields[at], usize::from(fields[at + 1]));
        let value = fields
            .get(at + 2..at + 2 + n)
            .ok_or_else(|| format!("field {id} runs past the description"))?;
        match id {
            3 => {
                name = value
                    .iter()
                    .take_while(|&&b| b != 0)
                    .filter(|b| b.is_ascii_graphic() || **b == b' ')
                    .map(|&b| char::from(b))
                    .collect::<String>()
                    .trim()
                    .to_string();
            }
            12 => leds = Some(n),
            _ => {}
        }
        at += 2 + n;
    }
    let leds = leds
        .filter(|&n| n > 0)
        .and_then(|n| u16::try_from(n).ok())
        .ok_or("the description has no LEDs")?;
    Ok(Walk::Done(Description { name, leds }))
}

/// iCUE's brightness map for one port: up to how many LEDs a brightness is allowed
/// (Corsair's firmware 2.4 notes: dimming in 10 % steps above 238 LEDs, i.e. seven
/// QX fans; iCUE scales the colours itself, research §5.5).
const ICUE_BRIGHTNESS: [(usize, f32); 9] = [
    (238, 1.0),
    (273, 0.9),
    (308, 0.8),
    (343, 0.7),
    (378, 0.6),
    (413, 0.5),
    (448, 0.4),
    (483, 0.3),
    (519, 0.22),
];

/// Open Link Hub's map, which dims harder: by the busier port, 66 % above 238 LEDs,
/// 33 % above 340 and 10 % above 442 (section 14, item 16 of the description).
const OPEN_BRIGHTNESS: [(usize, f32); 3] = [(238, 1.0), (340, 0.66), (442, 0.33)];

/// The share of full brightness the hub's busier port allows with `leds` LEDs: the
/// lower of the two maps.
pub fn brightness_cap(leds: usize) -> f32 {
    let cap = |map: &[(usize, f32)], above: f32| map.iter().find(|(most, _)| leds <= *most).map_or(above, |&(_, c)| c);
    cap(&ICUE_BRIGHTNESS, 0.22).min(cap(&OPEN_BRIGHTNESS, 0.10))
}

/// Whether a report has the form of one this driver may send, whatever the chains
/// hold: [`Gate`] adds what they decide. Every report is checked by the gate before it
/// goes out, so nothing outside this list (the research note's §8, section 11 of the
/// description) can reach the hub, whatever the rest of the driver does.
pub fn allowed(report: &[u8]) -> bool {
    // Nothing at the power supply's address, reads included (section 11, third check).
    if report.len() != REPORT || report[0] != 0x00 || report[2] != 0x01 || report[1] == PSU {
        return false;
    }
    let target = report[1];
    let to_hub = target == HUB;
    let c = &report[3..];
    let zero_after = |n: usize| c[n..].iter().all(|&b| b == 0);
    // Endpoints the hub is read through, and the one a device describes itself on.
    let endpoint_ok = |e: u8| {
        if to_hub {
            matches!(e, ep::DEVICES | ep::SPEEDS | ep::TEMPERATURES | ep::SET_SPEEDS | ep::COLOURS | ep::MEASURED)
        } else {
            (1..=MAX_CHANNELS).contains(&target) && e == ep::DESCRIPTION
        }
    };
    match c {
        [0x02, 0x13, ..] => to_hub && zero_after(2),
        [0x01, 0x03, 0x00, 0x01 | 0x02, ..] => to_hub && zero_after(4),
        [0x05, 0x01, 0x01, e, ..] => endpoint_ok(*e) && zero_after(4),
        [0x0D, 0x01, e, ..] => endpoint_ok(*e) && zero_after(3),
        [0x08, 0x01, ..] => (to_hub || (1..=MAX_CHANNELS).contains(&target)) && zero_after(2),
        // A speed write: its block's data type, a count that fits its length (at least
        // one entry), and nothing past the block.
        [0x06, 0x01, lo, hi, 0x00, 0x00, 0x07, 0x00, n, ..] => {
            let len = usize::from(u16::from_le_bytes([*lo, *hi]));
            to_hub && (7..=2 + 1 + 4 * 32).contains(&len) && len == 3 + 4 * usize::from(*n) && zero_after(6 + len)
        }
        [0x0D, 0x00, ep::COLOURS, ..] => to_hub && zero_after(3),
        // Handle 0 is only ever opened on the colour endpoint, and its first piece
        // starts a colour block (section 11, third check: Open Link Hub reads the
        // hub's stored LED tables through handle 0 too).
        [0x06, 0x00, _, _, 0x00, 0x00, 0x12, 0x00, ..] => to_hub,
        [0x07, 0x00, ..] => to_hub,
        _ => false,
    }
}

/// The allow-list of one hub: what [`allowed`] lets through, and of that what its
/// chains decide (section 11 of the description, third check).
///
/// - A speed write carries every channel that gets a speed, a COMMANDER DUO's records
///   among them, each once, in percent mode, from its floor to 100 %, and no other
///   channel.
/// - Handle 0 carries colour frames only: a first piece whose block holds at most 3
///   bytes for each LED of the colour stream and its data type, then only the pieces
///   that block still needs, in the same frame (any other report ends it), zeros past
///   the block's end.
///
/// The default gate lets no speed and no colour through: the chains aren't known yet.
#[derive(Clone, Debug, Default)]
pub struct Gate {
    /// Every channel that gets a speed, and the lowest percent it may get.
    floors: Vec<(u8, u8)>,
    /// LEDs in the colour stream.
    leds: usize,
    /// The colour block going out: its bytes in all, and how many went out so far.
    frame: Option<(usize, usize)>,
}

impl Gate {
    /// For chains whose channels get speeds from these floors (channel, percent), and
    /// whose colour stream has `leds` LEDs.
    pub fn new(floors: Vec<(u8, u8)>, leds: usize) -> Self {
        Self { floors, leds, frame: None }
    }

    /// Whether `report` may go out now; one that may is taken as sent.
    pub fn pass(&mut self, report: &[u8]) -> bool {
        let frame = self.frame.take();
        if !allowed(report) {
            return false;
        }
        let c = &report[3..];
        let zero_from = |n: usize| c.get(n..).is_none_or(|rest| rest.iter().all(|&b| b == 0));
        match c {
            [0x06, 0x01, ..] => self.speeds_ok(c),
            [0x06, 0x00, lo, hi, ..] => {
                let len = usize::from(u16::from_le_bytes([*lo, *hi]));
                // The block: its length, `00 00`, the data type and the colours.
                let (block, piece) = (len + 4, (len + 4).min(PIECE));
                let ok = (5..=3 * self.leds + 2).contains(&len) && zero_from(2 + piece);
                if ok && piece < block {
                    self.frame = Some((block, piece));
                }
                ok
            }
            [0x07, 0x00, ..] => {
                let Some((block, sent)) = frame else {
                    return false;
                };
                let piece = (block - sent).min(PIECE);
                let ok = zero_from(2 + piece);
                if ok && sent + piece < block {
                    self.frame = Some((block, sent + piece));
                }
                ok
            }
            _ => true,
        }
    }

    /// A speed write's entries (from byte 9: `06 01`, the length, `00 00`, the data
    /// type and the count before them, which [`allowed`] checked).
    fn speeds_ok(&self, c: &[u8]) -> bool {
        let n = usize::from(c[8]);
        let entries = &c[9..9 + 4 * n];
        let channels: Vec<u8> = entries.chunks_exact(4).map(|e| e[0]).collect();
        n == self.floors.len()
            && channels.iter().enumerate().all(|(i, ch)| !channels[..i].contains(ch))
            && entries.chunks_exact(4).all(|e| {
                let floor = self.floors.iter().find(|(ch, _)| *ch == e[0]).map(|&(_, f)| f.max(1));
                e[1] == 0x00 && e[3] == 0x00 && floor.is_some_and(|f| (f..=100).contains(&e[2]))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A payload as the hub answers: `00 00 <echo> <status>`, then `rest`.
    fn answer(echo: u8, status: u8, rest: &[u8]) -> Vec<u8> {
        let mut p = vec![0u8; PAYLOAD];
        p[2] = echo;
        p[3] = status;
        p[4..4 + rest.len()].copy_from_slice(rest);
        p
    }

    fn record(kind: u8, model: u8, id: &str) -> Vec<u8> {
        let mut r = vec![0x00, 0x00, kind, model, 0x00, 0x00, 0x05, id.len() as u8];
        r.extend_from_slice(id.as_bytes());
        r
    }

    #[test]
    fn commands_are_framed_as_the_hub_reads_them() {
        let r = report(HUB, &SOFTWARE_MODE);
        assert_eq!(r.len(), 513);
        assert_eq!(&r[..7], &[0x00, 0x00, 0x01, 0x01, 0x03, 0x00, 0x02]);
        assert!(r[7..].iter().all(|&b| b == 0));
        assert_eq!(&report(HUB, &close(ep::DEVICES))[1..7], &[0x00, 0x01, 0x05, 0x01, 0x01, 0x36]);
        assert_eq!(&report(HUB, &open(ep::SPEEDS))[1..6], &[0x00, 0x01, 0x0D, 0x01, 0x17]);
    }

    #[test]
    fn a_speed_write_is_one_block() {
        // Channel 1 at 50 %, channel 8 at 100 % (the layout FanControl's tests and
        // OpenLinkHub agree on).
        let r = report(HUB, &speeds(&[(1, 50), (8, 100)]));
        assert_eq!(
            &r[1..20],
            &[0x00, 0x01, 0x06, 0x01, 0x0B, 0x00, 0x00, 0x00, 0x07, 0x00, 0x02, 0x01, 0x00, 0x32, 0x00, 0x08, 0x00, 0x64, 0x00]
        );
        assert!(r[20..].iter().all(|&b| b == 0));
        assert!(allowed(&r));
        assert_eq!(speeds(&[(3, 140)])[11], 100, "never above 100 %");
    }

    #[test]
    fn colours_are_one_block_cut_into_508_byte_pieces() {
        // Two QX fans all red: 68 LEDs, 204 bytes, length 206 (0xCE).
        let rgb: Vec<u8> = (0..68).flat_map(|_| [0xFF, 0x00, 0x00]).collect();
        let cmds = colour_commands(&rgb);
        assert_eq!(cmds.len(), 1);
        assert_eq!(&cmds[0][..12], &[0x06, 0x00, 0xCE, 0x00, 0x00, 0x00, 0x12, 0x00, 0xFF, 0x00, 0x00, 0xFF]);
        // 24 QX fans: 2448 bytes of colour and 6 of header make five pieces.
        let big = vec![7u8; 24 * 34 * 3];
        let cmds = colour_commands(&big);
        assert_eq!(cmds.iter().map(|c| c.len() - 2).collect::<Vec<_>>(), [508, 508, 508, 508, 422]);
        assert_eq!((cmds[0][0], cmds[1][0], cmds[4][0]), (0x06, 0x07, 0x07));
        let joined: Vec<u8> = cmds.iter().flat_map(|c| c[2..].to_vec()).collect();
        assert_eq!(&joined[..6], &[0x92, 0x09, 0x00, 0x00, 0x12, 0x00], "2448 + 2 = 0x0992");
        assert_eq!(&joined[6..], &big[..]);
        for c in &cmds {
            assert!(allowed(&report(HUB, c)));
        }
    }

    #[test]
    fn the_device_list_names_each_channel() {
        let mut data = vec![4u8];
        data.extend(record(0x01, 0x00, "0100AAAA000000000000000001"));
        data.extend([0u8; 8]);
        data.extend(record(0x07, 0x02, "0200BBBB000000000000000002"));
        data.extend(record(0x0E, 0x00, "0300CCCC0000000000000003"));
        let Walk::Done(list) = parse_devices(&data).unwrap() else { panic!("complete") };
        let got: Vec<(u8, u8, u8, usize)> = list.iter().map(|r| (r.channel, r.kind, r.model, r.id.len())).collect();
        assert_eq!(got, [(1, 0x01, 0, 26), (3, 0x07, 2, 26), (4, 0x0E, 0, 24)]);
        // Cut short: the rest comes in the next answer.
        assert_eq!(parse_devices(&data[..50]).unwrap(), Walk::More);
        assert_eq!(parse_devices(&[]).unwrap(), Walk::More);
        // Nonsense is refused, not walked.
        assert!(parse_devices(&[200]).is_err());
        let mut bad = vec![1u8];
        bad.extend(record(0x01, 0x00, "01:0"));
        assert!(parse_devices(&bad).is_err());
    }

    #[test]
    fn readings_are_by_channel_with_the_hub_first() {
        // Hub not available, channel 1 at 482 rpm, channel 2 not available, then a
        // pump at 2714 rpm.
        let data = [4, 0x01, 0x00, 0x00, 0x00, 0xE2, 0x01, 0x01, 0x00, 0x00, 0x00, 0x9A, 0x0A];
        assert_eq!(parse_values(&data).unwrap(), Walk::Done(vec![None, Some(482), None, Some(2714)]));
        // Temperatures in tenths of a degree.
        let t = [2, 0x01, 0x00, 0x00, 0x00, 0xD0, 0x00];
        assert_eq!(parse_values(&t).unwrap(), Walk::Done(vec![None, Some(208)]));
        // Entries past the data are left out, never read past it.
        assert_eq!(parse_values(&[3, 0x00, 0x10, 0x00]).unwrap(), Walk::Done(vec![Some(16)]));
        assert!(parse_values(&[200]).is_err());
    }

    #[test]
    fn answers_and_the_firmware_version() {
        let fw = answer(0x02, OK, &[0x02, 0x09, 0xE8, 0x01]);
        let v = parse_firmware(&fw).unwrap();
        assert_eq!(v.to_string(), "2.9.488");
        assert_eq!(v.channels_per_port(), 12);
        assert_eq!(Firmware { major: 2, minor: 3, build: 900 }.channels_per_port(), 7);
        assert!(parse_firmware(&answer(0x08, OK, &[2, 9, 0, 0])).is_none(), "not the firmware's answer");
        assert!(parse_firmware(&answer(0x02, WRONG_MODE, &[2, 9, 0, 0])).is_none());
        let wrong = answer(0x08, WRONG_MODE, &[0x21, 0x00]);
        let r = reply(&wrong).unwrap();
        assert_eq!((r.echo, r.status, &r.rest[..2]), (0x08, WRONG_MODE, &[0x21, 0x00][..]));
        assert!(reply(&[0, 0, 8]).is_none());
    }

    #[test]
    fn a_device_describes_its_leds() {
        let mut fields = vec![1, 2, 0xAA, 0xBB];
        fields.extend([3, 14]);
        fields.extend(b"RX120 RGB II\0\0");
        fields.extend([12, 10]);
        fields.extend([0u8; 10]);
        let mut data = vec![0x00, 0x00];
        data.extend((fields.len() as u16).to_le_bytes());
        data.extend(&fields);
        let d = parse_description(&data).unwrap();
        assert_eq!(d, Walk::Done(Description { name: "RX120 RGB II".into(), leds: 10 }));
        assert_eq!(parse_description(&data[..10]).unwrap(), Walk::More);
        // No LED field, or a field running past the end: refused.
        let mut none = vec![0, 0, 4, 0];
        none.extend([3, 2, b'X', b'Y']);
        assert!(parse_description(&none).is_err());
        let mut long = vec![0, 0, 3, 0];
        long.extend([12, 9, 0]);
        assert!(parse_description(&long).is_err());
    }

    /// The lower of iCUE's map and Open Link Hub's at every count (the description's
    /// item 16; it was iCUE's map alone, 90 % at 239 LEDs and 80 % at 300).
    #[test]
    fn brightness_follows_the_lower_of_the_two_maps() {
        assert_eq!(brightness_cap(0), 1.0);
        assert_eq!(brightness_cap(238), 1.0, "seven QX fans");
        assert_eq!(brightness_cap(239), 0.66);
        assert_eq!(brightness_cap(272), 0.66, "eight QX fans");
        assert_eq!(brightness_cap(300), 0.66, "iCUE: 80 %");
        assert_eq!(brightness_cap(340), 0.66);
        assert_eq!(brightness_cap(341), 0.33, "iCUE: 70 %");
        assert_eq!(brightness_cap(442), 0.33, "iCUE: 40 %");
        assert_eq!(brightness_cap(443), 0.10);
        assert_eq!(brightness_cap(450), 0.10, "iCUE: 30 %");
        assert_eq!(brightness_cap(5000), 0.10, "iCUE: 22 %");
        for leds in 0..2000 {
            let icue = ICUE_BRIGHTNESS.iter().find(|(most, _)| leds <= *most).map_or(0.22, |&(_, c)| c);
            assert!(brightness_cap(leds) <= icue, "{leds}");
        }
    }

    /// Section 7, corrected in the third check: byte 6 is the highest channel N, and
    /// channel N has an entry too (it was taken for the number of entries).
    #[test]
    fn the_measured_leds_run_from_channel_0_to_n() {
        // N = 4: a DUO on channels 3 and 4 (K5's ports).
        let data = [4, 0, 0, 0, 0, 2, 0, 0x22, 0, 2, 0, 0x22, 0, 2, 0, 0x1E, 0, 2, 0, 0x18, 0];
        assert_eq!(parse_measured(&data).unwrap(), Walk::Done(vec![0, 34, 34, 30, 24]));
        // As far as the answer goes.
        assert_eq!(parse_measured(&data[..13]).unwrap(), Walk::Done(vec![0, 34, 34]));
        assert!(parse_measured(&[33]).is_err());
    }

    #[test]
    fn only_the_whitelist_gets_out() {
        let ok = [
            report(HUB, &FIRMWARE),
            report(HUB, &SOFTWARE_MODE),
            report(HUB, &HARDWARE_MODE),
            report(HUB, &close(ep::DEVICES)),
            report(HUB, &open(ep::TEMPERATURES)),
            report(HUB, &READ),
            report(HUB, &close(ep::COLOURS)),
            report(HUB, &OPEN_COLOURS),
            report(5, &open(ep::DESCRIPTION)),
            report(5, &READ),
            report(5, &close(ep::DESCRIPTION)),
        ];
        for r in &ok {
            assert!(allowed(r), "{:02x?}", &r[..8]);
        }
        let refused = [
            // Writes to the stored LED tables, the LED reset, a QX fan's own effect,
            // other properties, the PSU's address, an unknown endpoint.
            report(HUB, &[0x06, 0x01, 0x04, 0x00, 0x00, 0x00, 0x0C, 0x00, 0x01, 0x22]),
            report(HUB, &[0x15, 0x01]),
            report(HUB, &open(0x37)),
            report(HUB, &open(0x1D)),
            report(HUB, &[0x01, 0x08, 0x01]),
            report(0x19, &open(0x28)),
            report(HUB, &open(0x60)),
            report(HUB, &[0x01, 0x03, 0x00, 0x03]),
            // The description endpoint only on a device's channel; a channel only for it.
            report(HUB, &open(ep::DESCRIPTION)),
            report(5, &open(ep::SPEEDS)),
            report(5, &SOFTWARE_MODE),
            // Trailing bytes after a command.
            report(HUB, &[0x02, 0x13, 0x01]),
        ];
        for r in &refused {
            assert!(!allowed(r), "{:02x?}", &r[..10]);
        }
        let mut speed = report(HUB, &speeds(&[(1, 50)]));
        speed[20] = 1;
        assert!(!allowed(&speed), "nothing past a speed block");
        assert!(!allowed(&report(HUB, &FIRMWARE)[..512]), "a report is 513 bytes");
        // A count that doesn't fit the length, or no entry at all.
        let mut miscounted = report(HUB, &speeds(&[(1, 50), (2, 50)]));
        miscounted[11] = 1;
        assert!(!allowed(&miscounted));
        assert!(!allowed(&report(HUB, &speeds(&[]))));
        // Handle 0: a first piece that doesn't start a colour block (section 11, third
        // check: the hub's stored LED tables are read through handle 0 too).
        for bad in [
            [0x06, 0x00, 0x05, 0x00, 0x00, 0x00, 0x1D, 0x00],
            [0x06, 0x00, 0x05, 0x00, 0x00, 0x00, 0x1E, 0x00],
            [0x06, 0x00, 0x05, 0x00, 0x01, 0x00, 0x12, 0x00],
            [0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
            [0x05, 0x00, 0x01, 0x22, 0x00, 0x00, 0x00, 0x00],
        ] {
            assert!(!allowed(&report(HUB, &bad)), "{bad:02x?}");
        }
    }

    /// Nothing at all at the power supply's address, reads included (section 11, third
    /// check), not even what a device on channel 25 could be asked.
    #[test]
    fn nothing_goes_to_the_power_supplys_address() {
        for c in [
            vec![0x05, 0x01, 0x01, 0x4E],
            vec![0x0D, 0x01, 0x4E],
            vec![0x08, 0x01],
            vec![0x05, 0x01, 0x01, 0x28],
            vec![0x0D, 0x01, 0x28],
            vec![0x0D, 0x01, 0x29],
            vec![0x02, 0x0E, 0x01],
            vec![0x0D, 0x01, ep::DESCRIPTION],
            vec![0x05, 0x01, 0x01, ep::DESCRIPTION],
        ] {
            assert!(!allowed(&report(PSU, &c)), "{c:02x?}");
        }
        assert!(allowed(&report(0x18, &open(ep::DESCRIPTION))), "channel 24 still describes itself");
    }

    /// The gate of a chain with a fan on channel 1, a COMMANDER DUO's two records on 3
    /// and 4, a pump on 5 and a power supply on 6, and 100 LEDs in the stream.
    fn chain_gate() -> Gate {
        Gate::new(vec![(1, 20), (3, 20), (4, 20), (5, 50), (6, 50)], 100)
    }

    #[test]
    fn every_speed_write_carries_every_channel_within_its_range() {
        let mut gate = chain_gate();
        let all = [(1, 20), (3, 50), (4, 100), (5, 50), (6, 50)];
        assert!(gate.pass(&report(HUB, &speeds(&all))));
        // Section 11 (third check): a speed write without a DUO record, either one.
        assert!(!gate.pass(&report(HUB, &speeds(&[(1, 20), (4, 50), (5, 50), (6, 50)]))));
        assert!(!gate.pass(&report(HUB, &speeds(&[(1, 20), (3, 50), (5, 50), (6, 50)]))));
        // Without the pump or the power supply; a channel twice; one the list doesn't
        // name (a DUO's second port without a record of its own).
        assert!(!gate.pass(&report(HUB, &speeds(&[(1, 20), (3, 50), (4, 50), (6, 50)]))));
        assert!(!gate.pass(&report(HUB, &speeds(&[(1, 20), (3, 50), (4, 50), (5, 50)]))));
        assert!(!gate.pass(&report(HUB, &speeds(&[(1, 20), (3, 50), (3, 50), (5, 50), (6, 50)]))));
        assert!(!gate.pass(&report(HUB, &speeds(&[(1, 20), (2, 20), (3, 50), (4, 50), (5, 50), (6, 50)]))));
        // Below a floor, 0, rpm mode.
        for (i, low) in [(0, 19), (3, 49), (4, 49), (0, 0)] {
            let mut sets = all;
            sets[i].1 = low;
            assert!(!gate.pass(&report(HUB, &speeds(&sets))), "{sets:?}");
        }
        let mut rpm = report(HUB, &speeds(&all));
        rpm[3 + 9 + 1] = 0x01;
        assert!(!gate.pass(&rpm), "rpm mode");
        // The default gate: no speed until the chains are known.
        assert!(!Gate::default().pass(&report(HUB, &speeds(&[(1, 50)]))));
    }

    #[test]
    fn handle_0_carries_colour_frames_only() {
        // Two QX fans: one piece.
        let rgb = vec![9u8; 3 * 68];
        let mut gate = Gate::new(Vec::new(), 68);
        for c in colour_commands(&rgb) {
            assert!(gate.pass(&report(HUB, &c)));
        }
        // Section 11 (third check): `07 00` without a `06 00` before it.
        assert!(!gate.pass(&report(HUB, &[0x07, 0x00, 0x01, 0x02])));
        // A block longer than the stream needs.
        assert!(!gate.pass(&report(HUB, &colour_commands(&vec![9u8; 3 * 69])[0])));
        assert!(!Gate::default().pass(&report(HUB, &colour_commands(&rgb)[0])), "no colours before the chains are known");
        // A block shorter than its piece: nothing past its end.
        let mut short = report(HUB, &colour_commands(&rgb)[0]);
        short[3 + 2 + 6 + 204] = 0x01;
        assert!(!gate.pass(&short));

        // 24 QX fans: five pieces, each after the one before, and none more.
        let big = vec![7u8; 24 * 34 * 3];
        let mut gate = Gate::new(Vec::new(), 24 * 34);
        let pieces = colour_commands(&big);
        assert_eq!(pieces.len(), 5);
        for c in &pieces {
            assert!(gate.pass(&report(HUB, c)));
        }
        assert!(!gate.pass(&report(HUB, &pieces[4])), "pieces must not run past the block");
        // Another report between two pieces ends the frame.
        assert!(gate.pass(&report(HUB, &pieces[0])));
        assert!(gate.pass(&report(HUB, &READ)));
        assert!(!gate.pass(&report(HUB, &pieces[1])));
        // The last piece: zeros past the block's end.
        for c in &pieces[..4] {
            assert!(gate.pass(&report(HUB, c)));
        }
        let mut last = report(HUB, &pieces[4]);
        last[3 + 2 + 422] = 0x01;
        assert!(!gate.pass(&last));
    }
}
