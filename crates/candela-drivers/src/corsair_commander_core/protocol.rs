//! The COMMANDER CORE family's packets, from the research note
//! `docs/research/corsair-commander-core.md` (OpenLinkHub, liquidctl, OpenRGB,
//! SignalRGB and FanControl.CorsairLink read for facts, and iCUE's own USB captures
//! decoded).
//!
//! Every command is one output report, `08 <command> <arguments>` padded with zeros
//! to the controller's output report length, which differs by product and firmware
//! (1024, 96, 64 or 384 bytes: [`report_lengths`] reads it from the HID descriptor),
//! with the report-id byte `00` in front. The controller answers each with one
//! input report, `00 <echo of the command> <status> …`; reports that start with
//! anything else are its own notices and are skipped, and bytes past what a reply
//! defines can be left over from an older one. Data is read and written through
//! endpoints opened on a handle: handle 1 for one-off reads and writes, handle 0 for
//! the colour stream, which stays open.
//!
//! Only the commands [`allowed`] lets through are ever sent (the research note's
//! whitelist, §7): reading the mode, firmware, pump version, radiator size and
//! whether a cooler is on the pump port, the two mode switches, opening, reading
//! and closing the endpoints Candela reads, the speed write, the colour stream, and
//! the LED port types with their apply step (written only when they don't match
//! what is plugged in, see the driver). Nothing that writes the stored ("device
//! memory") lighting and fan profile, the hardware speed settings (endpoints `60 6d`
//! to `62 6d`: no endpoint with a second byte is ever opened), the LED counts, the
//! brightness, any other property, or the firmware; and the LED port command `14`,
//! which nobody understands, is never sent. A table that takes the pump type away
//! from channel 0 while a pump is attached ([`empties_pump_channel`]), and a speed
//! below the pump's floor for a pump's channel ([`speed_sets`]), are refused by the
//! driver's link (`docs/protocols/corsair-commander-core-lcd.md`, section 11).

/// Status byte: done.
pub const OK: u8 = 0x00;
/// The first byte of every command.
pub const PREFIX: u8 = 0x08;
/// The handle of the colour stream, kept open.
pub const COLOURS_HANDLE: u8 = 0x00;
/// The handle of every other read and write.
pub const DATA_HANDLE: u8 = 0x01;
/// The LED channels: 0 is the pump head (CORE) or the 3-pin RGB port (CORE XT),
/// 1–6 the RGB fan ports.
pub const LED_CHANNELS: usize = 7;
/// Most entries a channel list may have before the reply counts as garbled.
const MAX_ENTRIES: usize = 16;

/// Commands (the byte after [`PREFIX`]).
pub mod cmd {
    pub const SET_PROPERTY: u8 = 0x01;
    pub const GET_PROPERTY: u8 = 0x02;
    pub const CLOSE: u8 = 0x05;
    pub const WRITE: u8 = 0x06;
    pub const WRITE_MORE: u8 = 0x07;
    pub const READ: u8 = 0x08;
    pub const OPEN: u8 = 0x0D;
    /// Applies LED port types just written.
    pub const APPLY: u8 = 0x15;
}

/// Properties read with [`get`].
pub mod prop {
    /// 1 hardware mode, 2 software mode.
    pub const MODE: u8 = 0x03;
    /// Major, minor, patch (u16 LE).
    pub const FIRMWARE: u8 = 0x13;
    /// The pump head's version: 1 and 2 on ELITE CAPELLIX heads; 3 an ELITE LCD
    /// head (or a CAPELLIX) and 5 or 6 an ELITE LCD XT (or a CAPELLIX XT), told apart
    /// by whether an LCD module is plugged in (`docs/protocols/corsair-commander-core-lcd.md`,
    /// section 10; one source for 3, 5 and 6).
    pub const PUMP_VERSION: u8 = 0x57;
    /// The AIO's radiator, in millimetres (u16 LE): 240, 280, 360, 420.
    pub const RADIATOR: u8 = 0x58;
    /// Whether a cooler is on the pump port: 0 attached, 3 nothing.
    pub const PUMP_PORT: u8 = 0x65;
}

/// Endpoints.
pub mod ep {
    /// Fan and pump speeds.
    pub const SPEEDS: u8 = 0x17;
    /// Speed set points (written).
    pub const SET_SPEEDS: u8 = 0x18;
    /// Whether a fan is on each fan header.
    pub const FAN_STATES: u8 = 0x1A;
    /// LEDs per LED channel as set by the host (the CORE XT's 3-pin port).
    pub const LED_COUNTS: u8 = 0x1D;
    /// The type of device on each LED channel, as set by the host.
    pub const LED_TYPES: u8 = 0x1E;
    /// What the controller measures on each LED channel: connected, and how many LEDs.
    pub const LED_DETECT: u8 = 0x20;
    /// Temperatures.
    pub const TEMPERATURES: u8 = 0x21;
    /// The colour stream (handle 0).
    pub const COLOURS: u8 = 0x22;
}

/// The data type that heads each read answer and write block.
pub mod data_type {
    pub const SPEEDS: [u8; 2] = [0x06, 0x00];
    pub const SET_SPEEDS: [u8; 2] = [0x07, 0x00];
    pub const FAN_STATES: [u8; 2] = [0x09, 0x00];
    pub const LED_COUNTS: [u8; 2] = [0x0C, 0x00];
    pub const LED_TYPES: [u8; 2] = [0x0D, 0x00];
    pub const LED_DETECT: [u8; 2] = [0x0F, 0x00];
    pub const TEMPERATURES: [u8; 2] = [0x10, 0x00];
    pub const COLOURS: [u8; 2] = [0x12, 0x00];
}

/// Takes the controller: Candela sets its lighting and every fan and pump.
pub const SOFTWARE_MODE: [u8; 5] = [PREFIX, cmd::SET_PROPERTY, prop::MODE, 0x00, 0x02];
/// Hands it back: it runs the lighting and fan settings stored in it.
pub const HARDWARE_MODE: [u8; 5] = [PREFIX, cmd::SET_PROPERTY, prop::MODE, 0x00, 0x01];
/// Applies the LED port types just written.
pub const APPLY: [u8; 3] = [PREFIX, cmd::APPLY, 0x01];
/// Opens the colour stream on its handle.
pub const OPEN_COLOURS: [u8; 4] = [PREFIX, cmd::OPEN, COLOURS_HANDLE, ep::COLOURS];

/// Reads property `p`.
pub fn get(p: u8) -> [u8; 4] {
    [PREFIX, cmd::GET_PROPERTY, p, 0x00]
}

/// Opens `endpoint` on the data handle.
pub fn open(endpoint: u8) -> [u8; 4] {
    [PREFIX, cmd::OPEN, DATA_HANDLE, endpoint]
}

/// Closes `handle`.
pub fn close(handle: u8) -> [u8; 4] {
    [PREFIX, cmd::CLOSE, 0x01, handle]
}

/// Reads the endpoint open on the data handle.
pub const READ: [u8; 3] = [PREFIX, cmd::READ, DATA_HANDLE];

/// The report for `payload`: the report-id byte `00`, the payload, zeros up to the
/// output report length `out_len` (a longer payload is cut: callers keep within it).
pub fn report(payload: &[u8], out_len: usize) -> Vec<u8> {
    let mut r = vec![0u8; out_len + 1];
    let n = payload.len().min(out_len);
    r[1..=n].copy_from_slice(&payload[..n]);
    r
}

/// A write block: `<len u16 LE> 00 00 <data type> <data>`, the length counting the
/// data type and the data.
pub fn block(data_type: [u8; 2], data: &[u8]) -> Vec<u8> {
    let len = u16::try_from(data.len() + 2).unwrap_or(u16::MAX);
    let mut b = Vec::with_capacity(data.len() + 6);
    b.extend_from_slice(&len.to_le_bytes());
    b.extend_from_slice(&[0x00, 0x00]);
    b.extend_from_slice(&data_type);
    b.extend_from_slice(data);
    b
}

/// A one-report write to the endpoint open on the data handle.
fn write_data(data_type: [u8; 2], data: &[u8]) -> Vec<u8> {
    let mut c = vec![PREFIX, cmd::WRITE, DATA_HANDLE];
    c.extend(block(data_type, data));
    c
}

/// The speed write: `(channel, percent)` for every fan and pump channel, in percent
/// mode (`channel, 00, percent u16 LE` each).
pub fn speeds(sets: &[(u8, u8)]) -> Vec<u8> {
    let mut data = Vec::with_capacity(1 + 4 * sets.len());
    data.push(u8::try_from(sets.len()).unwrap_or(u8::MAX));
    for &(channel, percent) in sets {
        data.extend_from_slice(&[channel, 0x00, percent.min(100), 0x00]);
    }
    write_data(data_type::SET_SPEEDS, &data)
}

/// One LED channel's entry in the LED port types: `00` for nothing, else
/// `<n> <type × n>`.
pub fn led_entry(types: &[u8]) -> Vec<u8> {
    let mut e = vec![u8::try_from(types.len()).unwrap_or(u8::MAX)];
    e.extend_from_slice(types);
    e
}

/// The LED port types: per LED channel, the types of the devices on it (none for
/// nothing).
pub fn led_types(channels: &[Vec<u8>]) -> Vec<u8> {
    let mut data = vec![u8::try_from(channels.len()).unwrap_or(u8::MAX)];
    for types in channels {
        data.extend(led_entry(types));
    }
    write_data(data_type::LED_TYPES, &data)
}

/// One frame of the colour stream for a controller whose output reports carry
/// `out_len` bytes: the block of every LED's red, green and blue cut into pieces of
/// `out_len - 3` bytes, the first sent as `08 06 00 <piece>`, the rest as
/// `08 07 00 <piece>` (a triplet may straddle two). There is no commit: the frame
/// shows when its last piece arrives.
pub fn colour_commands(rgb: &[u8], out_len: usize) -> Vec<Vec<u8>> {
    let piece = out_len.saturating_sub(3).max(1);
    let b = block(data_type::COLOURS, rgb);
    b.chunks(piece)
        .enumerate()
        .map(|(i, part)| {
            let mut c = Vec::with_capacity(part.len() + 3);
            c.extend_from_slice(&[PREFIX, if i == 0 { cmd::WRITE } else { cmd::WRITE_MORE }, COLOURS_HANDLE]);
            c.extend_from_slice(part);
            c
        })
        .collect()
}

/// An answer: the echoed command byte, the status, and what follows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reply<'a> {
    pub echo: u8,
    pub status: u8,
    pub rest: &'a [u8],
}

/// Reads an answer; `None` for the controller's own notices (not starting with
/// `00`) and for reports too short to be one.
pub fn reply(r: &[u8]) -> Option<Reply<'_>> {
    match r {
        [0x00, echo, status, rest @ ..] => Some(Reply {
            echo: *echo,
            status: *status,
            rest,
        }),
        _ => None,
    }
}

/// A property's value: the first four bytes after the status.
pub fn property(r: &Reply<'_>) -> Option<[u8; 4]> {
    (r.echo == cmd::GET_PROPERTY && r.status == OK).then(|| r.rest.get(..4)?.try_into().ok())?
}

/// Status of a property the controller doesn't have (its value then reads
/// `a5 a5 a5 a5`).
pub const UNSUPPORTED: u8 = 0x05;

/// A property's value as a number, `None` when the controller doesn't know it: an
/// answer with another status, or the filler `a5 a5 a5 a5` (section 4.5 of the
/// description: unknown, not zero).
pub fn property_value(r: &Reply<'_>) -> Option<u32> {
    property(r).filter(|v| *v != [0xA5; 4]).map(u32::from_le_bytes)
}

/// The firmware version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Firmware {
    pub major: u8,
    pub minor: u8,
    pub patch: u16,
}

impl std::fmt::Display for Firmware {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

pub fn parse_firmware(v: [u8; 4]) -> Firmware {
    Firmware {
        major: v[0],
        minor: v[1],
        patch: u16::from_le_bytes([v[2], v[3]]),
    }
}

/// The data of a read's answer, when it is of `data_type`.
pub fn read_data<'a>(r: &Reply<'a>, data_type: [u8; 2]) -> Option<&'a [u8]> {
    (r.echo == cmd::READ && r.status == OK && r.rest.get(..2) == Some(&data_type[..])).then(|| &r.rest[2..])
}

/// `<count> <entry × count>`, each entry `size` bytes, the count bounded by what
/// the data holds.
fn entries(data: &[u8], size: usize) -> Result<Vec<&[u8]>, String> {
    let (&n, rest) = data.split_first().ok_or("an empty answer")?;
    let n = usize::from(n);
    if n > MAX_ENTRIES || rest.len() < n * size {
        return Err(format!("{n} entries of {size} bytes in an answer of {}", data.len()));
    }
    Ok(rest.chunks(size).take(n).collect())
}

/// What the controller measures on an LED channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detected {
    /// Nothing there, or nothing it can see (the CORE XT's 3-pin port).
    Nothing,
    /// A device with this many LEDs.
    Leds(u16),
}

/// The LED detection (endpoint `20`): per channel `{state u16, LEDs u16}`, state `02`
/// connected, `03` nothing, `00` not detectable.
pub fn parse_led_detect(data: &[u8]) -> Result<Vec<Detected>, String> {
    Ok(entries(data, 4)?
        .into_iter()
        .map(|e| {
            let state = u16::from_le_bytes([e[0], e[1]]);
            let leds = u16::from_le_bytes([e[2], e[3]]);
            if state == 2 && leds > 0 { Detected::Leds(leds) } else { Detected::Nothing }
        })
        .collect())
}

/// Whether a fan header's state (endpoint `1a`) says something is on it: `07` and
/// `02` are a fan; `01` nothing, `00` no AIO, `04` still looking after power-up.
pub fn fan_present(state: u8) -> bool {
    matches!(state, 0x07 | 0x02)
}

/// The fan states (endpoint `1a`), one byte per header.
pub fn parse_fan_states(data: &[u8]) -> Result<Vec<u8>, String> {
    Ok(entries(data, 1)?.into_iter().map(|e| e[0]).collect())
}

/// The speeds (endpoint `17`), rpm per header.
pub fn parse_speeds(data: &[u8]) -> Result<Vec<u16>, String> {
    Ok(entries(data, 2)?.into_iter().map(|e| u16::from_le_bytes([e[0], e[1]])).collect())
}

/// The temperatures (endpoint `21`) in °C, `None` for a sensor that isn't there:
/// per sensor `{status, i16 LE in 0.1 °C}`, status `00` present.
pub fn parse_temperatures(data: &[u8]) -> Result<Vec<Option<f64>>, String> {
    Ok(entries(data, 3)?
        .into_iter()
        .map(|e| (e[0] == 0).then(|| f64::from(i16::from_le_bytes([e[1], e[2]])) / 10.0))
        .collect())
}

/// The LED port types (endpoint `1e`): per channel the list of device types on it
/// (empty for nothing).
pub fn parse_led_types(data: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let (&n, mut rest) = data.split_first().ok_or("an empty answer")?;
    if usize::from(n) > MAX_ENTRIES {
        return Err(format!("{n} LED channels"));
    }
    let mut out = Vec::with_capacity(usize::from(n));
    for _ in 0..n {
        let (&count, tail) = rest.split_first().ok_or("LED port types cut short")?;
        let count = usize::from(count);
        if tail.len() < count || count > MAX_ENTRIES {
            return Err("LED port types cut short".into());
        }
        out.push(tail[..count].to_vec());
        rest = &tail[count..];
    }
    Ok(out)
}

/// The LED counts the host set (endpoint `1d`), per channel.
pub fn parse_led_counts(data: &[u8]) -> Result<Vec<u16>, String> {
    Ok(entries(data, 2)?.into_iter().map(|e| u16::from_le_bytes([e[0], e[1]])).collect())
}

/// The LED port type of an AIO's pump head (its LEDs are what the controller measured).
pub const PUMP_TYPE: u8 = 0x08;

/// Whether `payload` is an LED port types write that leaves channel 0 empty
/// (`08 06 01 … 0d 00 <n> 00 …`): forbidden while a pump is attached, as it takes
/// away the pump type iCUE sets, which turns the ring dark and moves every fan's
/// colours (section 11 of `docs/protocols/corsair-commander-core-lcd.md`).
pub fn empties_pump_channel(payload: &[u8]) -> bool {
    matches!(
        payload,
        [PREFIX, cmd::WRITE, DATA_HANDLE, _, _, 0x00, 0x00, t0, t1, n, 0x00, ..]
            if [*t0, *t1] == data_type::LED_TYPES && *n > 0
    )
}

/// LEDs of a device of LED port type `code` (OpenLinkHub's table and iCUE's own
/// writes): an RGB strip 10, LL 16, ML PRO 4, HD 12, the 8-LED fans 8, QL 34.
pub fn type_leds(code: u8) -> Option<u16> {
    match code {
        0x01 => Some(10),
        0x02 => Some(16),
        0x03 => Some(4),
        0x04 => Some(12),
        0x05 => Some(8),
        0x06 => Some(34),
        _ => None,
    }
}

/// The LED port type for a device with `leds` LEDs on a fan port, if there is one.
pub fn type_for(leds: u16) -> Option<u8> {
    (0x01..=0x06).find(|&c| type_leds(c) == Some(leds))
}

/// The output and input report lengths (payload bytes, no report id) a HID report
/// descriptor declares: the sizes of its output and input main items. `None` when it
/// uses report ids or declares no output.
pub fn report_lengths(desc: &[u8]) -> Option<(usize, usize)> {
    let (mut size, mut count) = (0usize, 0usize);
    let (mut out_bits, mut in_bits) = (0usize, 0usize);
    let mut i = 0;
    while i < desc.len() {
        let prefix = desc[i];
        if prefix == 0xFE {
            // A long item: its data size is the next byte.
            let n = usize::from(*desc.get(i + 1)?);
            i += 3 + n;
            continue;
        }
        let n = match prefix & 0x03 {
            3 => 4,
            s => usize::from(s),
        };
        let data = desc.get(i + 1..i + 1 + n)?;
        let value = data.iter().rev().fold(0usize, |v, &b| (v << 8) | usize::from(b));
        match prefix & 0xFC {
            0x74 => size = value,
            0x94 => count = value,
            0x84 => return None,
            0x80 => in_bits += size * count,
            0x90 => out_bits += size * count,
            _ => {}
        }
        i += 1 + n;
    }
    (out_bits > 0).then(|| (out_bits.div_ceil(8), in_bits.div_ceil(8)))
}

/// Whether `payload` belongs to the LED port setup: opening endpoint `1e` or `1d`,
/// writing LED types or counts, the apply step `15 01`. The COMMANDER DUO gets none of
/// it: whether it keeps them is unknown (`docs/protocols/corsair-coolers-psu.md`,
/// sections 4.4 and 11).
pub fn port_setup_command(payload: &[u8]) -> bool {
    match payload {
        [PREFIX, cmd::OPEN, DATA_HANDLE, e, ..] => matches!(*e, ep::LED_TYPES | ep::LED_COUNTS),
        [PREFIX, cmd::WRITE, DATA_HANDLE, _, _, 0x00, 0x00, t0, t1, ..] => {
            [*t0, *t1] == data_type::LED_TYPES || [*t0, *t1] == data_type::LED_COUNTS
        }
        [PREFIX, cmd::APPLY, ..] => true,
        _ => false,
    }
}

/// Whether `payload` belongs to the colour stream: opening, writing or closing its
/// handle.
pub fn colour_command(payload: &[u8]) -> bool {
    matches!(
        payload,
        [PREFIX, cmd::OPEN | cmd::WRITE | cmd::WRITE_MORE, COLOURS_HANDLE, ..]
            | [PREFIX, cmd::CLOSE, 0x01, COLOURS_HANDLE, ..]
    )
}

/// The `(channel, percent)` sets of a speed write ([`speeds`]); `None` for any other
/// command, or one cut short.
pub fn speed_sets(payload: &[u8]) -> Option<Vec<(u8, u8)>> {
    match payload {
        [PREFIX, cmd::WRITE, DATA_HANDLE, _, _, 0x00, 0x00, t0, t1, n, sets @ ..] if [*t0, *t1] == data_type::SET_SPEEDS => {
            let n = usize::from(*n);
            (sets.len() >= 4 * n).then(|| sets.chunks(4).take(n).map(|s| (s[0], s[2])).collect())
        }
        _ => None,
    }
}

/// The bytes of colour the first piece of a frame announces.
pub fn announced_colours(payload: &[u8]) -> Option<usize> {
    match payload {
        [PREFIX, cmd::WRITE, COLOURS_HANDLE, l0, l1, ..] => Some(usize::from(u16::from_le_bytes([*l0, *l1])).saturating_sub(2)),
        _ => None,
    }
}

/// Whether Candela may send `payload` (the research note's whitelist, §7). Checked
/// on every report.
pub fn allowed(payload: &[u8]) -> bool {
    let read_props = [prop::MODE, prop::FIRMWARE, prop::PUMP_VERSION, prop::RADIATOR, prop::PUMP_PORT];
    let readable = [
        ep::SPEEDS,
        ep::SET_SPEEDS,
        ep::FAN_STATES,
        ep::LED_COUNTS,
        ep::LED_TYPES,
        ep::LED_DETECT,
        ep::TEMPERATURES,
    ];
    let handles = [COLOURS_HANDLE, DATA_HANDLE];
    match payload {
        [PREFIX, cmd::GET_PROPERTY, p, 0x00, ..] => read_props.contains(p),
        [PREFIX, cmd::SET_PROPERTY, prop::MODE, 0x00, m, ..] => matches!(m, 0x01 | 0x02),
        // One endpoint byte, then nothing: the endpoints `xx 6d` (the stored profile's
        // files, the hardware speed settings `60 6d` to `62 6d`) can't be opened, not
        // even one whose first byte is an endpoint Candela reads (section 11 of
        // `docs/protocols/corsair-commander-core-lcd.md`).
        [PREFIX, cmd::OPEN, DATA_HANDLE, e, rest @ ..] => readable.contains(e) && rest.iter().all(|&b| b == 0),
        [PREFIX, cmd::OPEN, COLOURS_HANDLE, ep::COLOURS, rest @ ..] => rest.iter().all(|&b| b == 0),
        [PREFIX, cmd::READ, DATA_HANDLE, ..] => true,
        [PREFIX, cmd::CLOSE, 0x01, h, ..] => handles.contains(h),
        [PREFIX, cmd::WRITE, DATA_HANDLE, _, _, 0x00, 0x00, t0, t1, ..] => {
            [*t0, *t1] == data_type::SET_SPEEDS || [*t0, *t1] == data_type::LED_TYPES
        }
        [PREFIX, cmd::WRITE, COLOURS_HANDLE, _, _, 0x00, 0x00, t0, t1, ..] => [*t0, *t1] == data_type::COLOURS,
        [PREFIX, cmd::WRITE_MORE, COLOURS_HANDLE, ..] => true,
        [PREFIX, cmd::APPLY, 0x01, ..] => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    #[test]
    fn reports_are_padded_to_the_controllers_length() {
        let r = report(&SOFTWARE_MODE, 64);
        assert_eq!(r.len(), 65);
        assert_eq!(&r[..6], &[0x00, 0x08, 0x01, 0x03, 0x00, 0x02]);
        assert!(r[6..].iter().all(|&b| b == 0));
        assert_eq!(report(&get(prop::FIRMWARE), 96).len(), 97);
    }

    #[test]
    fn the_speed_write_matches_icues() {
        // iCUE (CAP-01 frame 487): pump 75 %, fans 35 % and 34 %, the rest 0 %.
        let sets = [(0, 75), (1, 35), (2, 34), (3, 0), (4, 0), (5, 0), (6, 0)];
        assert_eq!(
            speeds(&sets),
            hex("08 06 01 1f 00 00 00 07 00 07 00 00 4b 00 01 00 23 00 02 00 22 00 03 00 00 00 04 00 00 00 05 00 00 00 06 00 00 00")
        );
        // FanControl's test vector: channels 0 and 1 at 50 and 100 %.
        assert_eq!(&speeds(&[(0, 50), (1, 100)])[9..], hex("02 00 00 32 00 01 00 64 00"));
        // Read back, padded as it goes out or not; nothing else is a speed write.
        let mut padded = speeds(&sets);
        assert_eq!(speed_sets(&padded).as_deref(), Some(&sets[..]));
        padded.resize(96, 0);
        assert_eq!(speed_sets(&padded).as_deref(), Some(&sets[..]));
        assert_eq!(speed_sets(&speeds(&[])), Some(Vec::new()));
        assert_eq!(speed_sets(&led_types(&[vec![PUMP_TYPE]])), None);
        assert_eq!(speed_sets(&hex("08 06 01 0b 00 00 00 07 00 02 00 00 4b")), None, "cut short");
    }

    #[test]
    fn colour_frames_are_cut_to_the_report_length() {
        // iCUE's 45-LED frame starts `08 06 00 89 00 00 00 12 00`.
        let rgb = vec![7u8; 45 * 3];
        let one = colour_commands(&rgb, 1024);
        assert_eq!(one.len(), 1);
        assert_eq!(&one[0][..9], &hex("08 06 00 89 00 00 00 12 00")[..]);
        // On a 64-byte controller: 55 colour bytes first, then 61 a packet.
        let full = vec![1u8; 233 * 3];
        let small = colour_commands(&full, 64);
        assert_eq!(small.len(), 1 + (233 * 3 - 55usize).div_ceil(61));
        assert_eq!(small[0].len(), 64);
        assert_eq!(&small[1][..3], &[0x08, 0x07, 0x00]);
        assert!(small.iter().all(|c| c.len() <= 64));
        let total: usize = small.iter().map(|c| c.len() - 3).sum();
        assert_eq!(total, 233 * 3 + 6);
        for c in &small {
            assert!(allowed(c), "{:02x?}", &c[..9.min(c.len())]);
        }
    }

    #[test]
    fn captured_answers_read_back() {
        // LED detection (CAP-01 frame 165): pump 29, two 8-LED fans, four empty ports.
        let r = hex("00 08 00 0f 00 07 02 00 1d 00 02 00 08 00 02 00 08 00 03 00 00 00 03 00 00 00 03 00 00 00 03 00 00 00");
        let x = reply(&r).unwrap();
        let d = parse_led_detect(read_data(&x, data_type::LED_DETECT).unwrap()).unwrap();
        assert_eq!(
            d,
            [Detected::Leds(29), Detected::Leds(8), Detected::Leds(8), Detected::Nothing, Detected::Nothing, Detected::Nothing, Detected::Nothing]
        );
        // Speeds (CAP-01 frame 393): pump 2356, fans 846 and 827 rpm.
        let r = hex("00 08 00 06 00 07 34 09 4e 03 3b 03 00 00 00 00 00 00 00 00");
        let x = reply(&r).unwrap();
        assert_eq!(parse_speeds(read_data(&x, data_type::SPEEDS).unwrap()).unwrap(), [2356, 846, 827, 0, 0, 0, 0]);
        // Temperatures: 36.9 °C and a missing probe.
        let r = hex("00 08 00 10 00 02 00 71 01 01 00 00");
        let x = reply(&r).unwrap();
        assert_eq!(parse_temperatures(read_data(&x, data_type::TEMPERATURES).unwrap()).unwrap(), [Some(36.9), None]);
        // Fan states: a pump and two fans.
        let r = hex("00 08 00 09 00 07 07 07 07 01 01 01 01");
        let x = reply(&r).unwrap();
        let states = parse_fan_states(read_data(&x, data_type::FAN_STATES).unwrap()).unwrap();
        assert_eq!(states.iter().filter(|&&s| fan_present(s)).count(), 3);
        // A read of another endpoint is not this one; notices are not answers.
        assert!(read_data(&x, data_type::SPEEDS).is_none());
        assert!(reply(&hex("f0 01 02 03")).is_none());
        // Firmware 1.6.135, as a property.
        let r = hex("00 02 00 01 06 87 00");
        assert_eq!(parse_firmware(property(&reply(&r).unwrap()).unwrap()).to_string(), "1.6.135");
    }

    #[test]
    fn led_port_types_round_trip() {
        // iCUE's table for a pump and two 8-LED fans.
        let entries = vec![vec![PUMP_TYPE], vec![0x05], vec![0x05], vec![], vec![], vec![], vec![]];
        let w = led_types(&entries);
        assert_eq!(&w[..9], &hex("08 06 01 0d 00 00 00 0d 00")[..]);
        assert_eq!(&w[9..], &hex("07 01 08 01 05 01 05 00 00 00 00")[..]);
        assert!(allowed(&w));
        assert_eq!(parse_led_types(&w[9..]).unwrap(), entries);
        // An XT with three HD fans on its 3-pin port.
        assert_eq!(parse_led_types(&hex("07 03 04 04 04 00 00 00 00 00 00")).unwrap()[0], [4, 4, 4]);
        assert!(parse_led_types(&hex("07 03 04")).is_err());
        assert_eq!((type_for(34), type_for(16), type_for(4), type_for(9)), (Some(0x06), Some(0x02), Some(0x03), None));
    }

    #[test]
    fn report_lengths_come_from_the_descriptor() {
        // COMMANDER CORE firmware 1.6.135 (CAP-01): 768 in, 1024 out.
        let core = hex("06 42 ff 09 01 a1 01 09 01 15 80 25 7f 75 08 96 00 03 81 02 09 01 15 80 25 7f 75 08 96 00 04 91 02 c0");
        assert_eq!(report_lengths(&core), Some((1024, 768)));
        // A Commander PRO (dev VM): 63 out, 16 in.
        let cpro = hex("05 84 09 52 a1 01 a1 00 0a 00 ff 75 80 95 01 81 02 c0 09 1a 75 08 95 3f 91 02 c0");
        assert_eq!(report_lengths(&cpro), Some((63, 16)));
        // Report ids, or no output: not a layout this driver knows.
        assert_eq!(report_lengths(&hex("85 01 75 08 95 40 91 02")), None);
        assert_eq!(report_lengths(&hex("75 08 95 40 81 02")), None);
        assert_eq!(report_lengths(&hex("75 08 96 00")), None, "cut short");
    }

    #[test]
    fn only_whitelisted_commands_pass() {
        for ok in [
            &SOFTWARE_MODE[..],
            &HARDWARE_MODE[..],
            &get(prop::FIRMWARE)[..],
            &get(prop::MODE)[..],
            &open(ep::LED_DETECT)[..],
            &open(ep::SET_SPEEDS)[..],
            &OPEN_COLOURS[..],
            &READ[..],
            &close(DATA_HANDLE)[..],
            &close(COLOURS_HANDLE)[..],
            &APPLY[..],
        ] {
            assert!(allowed(ok), "{ok:02x?}");
        }
        for bad in [
            hex("08 01 02 00 64"),          // another property (brightness)
            hex("08 01 03 00 03"),          // a mode other than 1 and 2
            hex("08 02 5f 00"),             // a property Candela doesn't read
            hex("08 02 55 00"),             // the cooler's maker, read only by iCUE
            hex("08 0d 01 07"),             // the stored profile's root
            hex("08 0d 01 60 6d"),          // a stored-profile file
            hex("08 0d 01 1f"),             // brightness per channel
            hex("08 06 01 05 00 00 00 0c 00 07"), // LED counts
            hex("08 06 01 05 00 00 00 05 00 07"), // a stored curve's data type
            hex("08 07 01 00"),             // a continuation on the data handle
            hex("08 15"),                   // the stored profile's commit
            hex("08 14 00 01"),             // the unknown LED-port command
            hex("08 12"),                   // ping
            hex("08 05 01 02"),             // another program's handle
            hex("08 0d 02 22"),
            hex("09 02 13 00"),
        ] {
            assert!(!allowed(&bad), "{bad:02x?}");
        }
    }

    /// Section 13 of `docs/protocols/corsair-commander-core-lcd.md`, byte for byte.
    mod lcd_description {
        use super::*;

        /// The data of an endpoint answer (`00 08 00 <data type> <data>`).
        fn data_of(answer: &str, dtype: [u8; 2]) -> Vec<u8> {
            let r = hex(answer);
            read_data(&reply(&r).unwrap(), dtype).unwrap().to_vec()
        }

        fn detect(answer: &str) -> Vec<Detected> {
            parse_led_detect(&data_of(answer, data_type::LED_DETECT)).unwrap()
        }

        #[test]
        fn led_detection_answers() {
            use Detected::{Leds, Nothing};
            // 13.1: a CAPELLIX head (29) and two 8-LED fans, ports 3–6 empty.
            assert_eq!(
                detect("00 08 00 0f 00 07 02 00 1d 00 02 00 08 00 02 00 08 00 03 00 00 00 03 00 00 00 03 00 00 00 03 00 00 00"),
                [Leds(29), Leds(8), Leds(8), Nothing, Nothing, Nothing, Nothing]
            );
            // The cooler unplugged: channel 0 reads 03 00 00 00.
            let unplugged = "00 08 00 0f 00 07 03 00 00 00 02 00 08 00 02 00 08 00 03 00 00 00 03 00 00 00 03 00 00 00 03 00 00 00";
            assert_eq!(detect(unplugged)[0], Nothing);
            // An ELITE LCD ring (constructed from Open Link Hub's count).
            let lcd = "00 08 00 0f 00 07 02 00 18 00 03 00 00 00 03 00 00 00 03 00 00 00 03 00 00 00 03 00 00 00 03 00 00 00";
            assert_eq!(detect(lcd)[0], Leds(24));
            // An XT with a 5000T on its 3-pin port and LL fans on ports 1–3.
            let xt = "00 08 00 0f 00 07 02 00 a0 00 02 00 10 00 02 00 10 00 02 00 10 00 03 00 00 00 03 00 00 00 03 00 00 00";
            assert_eq!(detect(xt), [Leds(160), Leds(16), Leds(16), Leds(16), Nothing, Nothing, Nothing]);
            // The case's ID wire unplugged: channel 0 not active.
            let xt_off = "00 08 00 0f 00 07 00 00 00 00 02 00 10 00 02 00 10 00 02 00 10 00 03 00 00 00 03 00 00 00 03 00 00 00";
            assert_eq!(detect(xt_off)[0], Nothing);
            // An ELITE LCD head with six 8-LED fans, once the ring is measured.
            assert_eq!(
                detect("00 08 00 0f 00 07 02 00 18 00 02 00 08 00 02 00 08 00 02 00 08 00 02 00 08 00 02 00 08 00 02 00 08 00"),
                [Leds(24), Leds(8), Leds(8), Leds(8), Leds(8), Leds(8), Leds(8)]
            );
            // Six fans of one family after the ring: one entry six times.
            for (entry, want) in [
                ("02 00 22 00", Leds(34)),
                ("02 00 10 00", Leds(16)),
                ("02 00 0c 00", Leds(12)),
                ("02 00 04 00", Leds(4)),
                ("02 00 08 00", Leds(8)),
                ("03 00 00 00", Nothing),
            ] {
                let answer = format!("00 08 00 0f 00 07 02 00 18 00{}", format!(" {entry}").repeat(6));
                let d = detect(&answer);
                assert_eq!(d[0], Leds(24));
                assert!(d[1..].iter().all(|&x| x == want), "{entry}: {d:?}");
                // A fan port's count is a type Candela writes (or nothing).
                if let Leds(n) = want {
                    assert!(type_for(n).is_some(), "{n}");
                }
            }
        }

        #[test]
        fn fan_headers_and_speeds() {
            // 13.2: an H150i ELITE LCD XT on a 0c32: the pump and fan 3 read 07, fans
            // 1 and 2 read 02 while spinning, headers 4–6 empty.
            let states = parse_fan_states(&data_of("00 08 00 09 00 07 07 02 02 07 01 01 01", data_type::FAN_STATES)).unwrap();
            assert_eq!(states, [0x07, 0x02, 0x02, 0x07, 0x01, 0x01, 0x01]);
            let present: Vec<bool> = states.iter().map(|&s| fan_present(s)).collect();
            assert_eq!(present, [true, true, true, true, false, false, false]);
            let rpm = parse_speeds(&data_of("00 08 00 06 00 07 df 09 5a 03 37 03 62 03 00 00 00 00 00 00", data_type::SPEEDS)).unwrap();
            assert_eq!(rpm, [2527, 858, 823, 866, 0, 0, 0]);
        }

        #[test]
        fn property_reads() {
            // 13.3: the requests, and the answers they get.
            assert_eq!(get(prop::PUMP_VERSION).to_vec(), hex("08 02 57 00"));
            assert_eq!(get(prop::RADIATOR).to_vec(), hex("08 02 58 00"));
            assert_eq!(get(prop::PUMP_PORT).to_vec(), hex("08 02 65 00"));
            for p in [prop::PUMP_VERSION, prop::RADIATOR, prop::PUMP_PORT] {
                assert!(allowed(&get(p)), "{p:02x}");
            }
            let value = |answer: &str| property_value(&reply(&hex(answer)).unwrap());
            assert_eq!(value("00 02 00 01 00 00 00"), Some(1), "an H100i ELITE CAPELLIX's pump version");
            assert_eq!(value("00 02 00 68 01 00 00"), Some(360), "a 360 mm radiator");
            assert_eq!(value("00 02 00 00 00 00 00"), Some(0), "a cooler on the pump port");
            assert_eq!(value("00 02 00 03 00 00 00"), Some(3), "nothing on the pump port");
            // Section 4.5: not supported is unknown, not zero.
            assert_eq!(value("00 02 05 a5 a5 a5 a5"), None);
            assert_eq!(value("00 02 00 a5 a5 a5 a5"), None);
        }

        #[test]
        fn reading_endpoint_20_on_the_data_handle() {
            // 13.4: open, read, close.
            assert_eq!(open(ep::LED_DETECT).to_vec(), hex("08 0d 01 20"));
            assert_eq!(READ.to_vec(), hex("08 08 01"));
            assert_eq!(close(DATA_HANDLE).to_vec(), hex("08 05 01 01"));
            assert!([&open(ep::LED_DETECT)[..], &READ[..], &close(DATA_HANDLE)[..]].iter().all(|c| allowed(c)));
        }

        #[test]
        fn port_types_for_an_elite_lcd_head_and_three_8_led_fans() {
            // 13.5: the write, the table, then the apply.
            let table = [vec![PUMP_TYPE], vec![0x05], vec![0x05], vec![0x05], vec![], vec![], vec![]];
            let w = led_types(&table);
            assert_eq!(&w[..9], &hex("08 06 01 0e 00 00 00 0d 00")[..]);
            assert_eq!(&w[9..], &hex("07 01 08 01 05 01 05 01 05 00 00 00")[..]);
            assert_eq!(APPLY.to_vec(), hex("08 15 01"));
            assert!(allowed(&w) && allowed(&APPLY));
            assert!(!empties_pump_channel(&w), "the pump keeps its type");
            // The same table with channel 0 emptied is the forbidden one.
            let mut emptied = table.to_vec();
            emptied[0].clear();
            let bad = led_types(&emptied);
            assert_eq!(&bad[9..11], &hex("07 00")[..]);
            assert!(empties_pump_channel(&bad));
            // Other writes aren't port types.
            assert!(!empties_pump_channel(&speeds(&[(0, 0), (1, 0)])));
        }

        #[test]
        fn first_colour_packet_for_that_cooler() {
            // 13.6: 24 ring colours and three fans of 8: 144 colour bytes, a block
            // of 146.
            let rgb: Vec<u8> = (0..48 * 3).map(|i| i as u8).collect();
            let one = colour_commands(&rgb, 1024);
            assert_eq!(one.len(), 1);
            assert_eq!(&one[0][..9], &hex("08 06 00 92 00 00 00 12 00")[..]);
            assert_eq!(&one[0][9..], &rgb[..]);
            // On a 0c32 (64-byte reports): 55 colour bytes first, then 61 a packet.
            let small = colour_commands(&rgb, 64);
            let colour_bytes: Vec<usize> = small.iter().enumerate().map(|(i, c)| c.len() - if i == 0 { 9 } else { 3 }).collect();
            assert_eq!(colour_bytes, [55, 61, 28]);
            assert_eq!(&small[0][..9], &hex("08 06 00 92 00 00 00 12 00")[..]);
            // Section 8: a ring and six 8-LED fans make four packets.
            let rgb = vec![0u8; 72 * 3];
            let packets = colour_commands(&rgb, 64);
            let sizes: Vec<usize> = packets.iter().enumerate().map(|(i, c)| c.len() - if i == 0 { 9 } else { 3 }).collect();
            assert_eq!(sizes, [55, 61, 61, 39]);
        }

        #[test]
        fn section_11_is_never_sent() {
            let mut counts = hex("08 06 01 05 00 00 00 0c 00 07");
            counts.extend([0x18, 0x00]);
            for bad in [
                hex("08 14 00 01"),                   // the LED port command, port 0
                hex("08 14 06 01"),                   // … and port 6
                counts,                               // LED counts on the CORE (1d)
                hex("08 0d 01 1f"),                   // brightness
                hex("08 0d 01 07"),                   // the stored profile
                hex("08 0d 01 61 6d"),                // a stored file
                hex("08 15"),                         // apply without a handle
                hex("08 15 00"),
                hex("08 01 03 00 00"),                // mode values other than 1 and 2
                hex("08 01 03 00 03"),
                hex("08 01 58 00 68 01"),             // a property write
                hex("08 01 65 00 00"),
            ] {
                assert!(!allowed(&bad), "{bad:02x?}");
            }
            // The row of the third check: the hardware speed settings, what the
            // controller runs in its own mode. No endpoint `xx 6d` opens, not even one
            // whose first byte is an endpoint Candela reads or writes; on either
            // handle; and padded with zeros as it goes out, still not.
            for bad in [
                "08 0d 01 60 6d", // per header: a fixed percentage or a curve
                "08 0d 01 61 6d", // fixed percentages
                "08 0d 01 62 6d", // curves on the coolant or a probe
                "08 0d 01 18 6d",
                "08 0d 01 17 6d",
                "08 0d 01 1a 6d",
                "08 0d 00 22 6d",
            ] {
                let mut padded = hex(bad);
                assert!(!allowed(&padded), "{bad}");
                padded.resize(64, 0);
                assert!(!allowed(&padded), "{bad}, padded");
            }
            let mut ok = open(ep::SET_SPEEDS).to_vec();
            ok.resize(64, 0);
            assert!(allowed(&ok), "the speed table itself, padded");
            // The port types with channel 0 empty pass the whitelist (they are right
            // with no pump); the driver's link refuses them while a pump is attached.
            assert!(empties_pump_channel(&led_types(&[vec![], vec![5], vec![], vec![], vec![], vec![], vec![]])));
        }
    }
}
