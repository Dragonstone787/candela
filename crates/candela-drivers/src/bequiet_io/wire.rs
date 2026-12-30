//! The packets (sections 4 and 5), the allow-list ([`allowed`]) and the number
//! formats of the sensors (section 6.2). Packets are built with the report id 00 the
//! operating system wants in front.

use crate::laptop_usb::refused;

/// A packet with the 00 in front.
pub(crate) const REPORT: usize = 65;
/// The data that fits into one packet.
const DATA_MAX: usize = 55;

pub(crate) type Command = [u8; 2];
pub(crate) const OPEN: Command = [0x01, 0x01];
pub(crate) const CLOSE: Command = [0x01, 0x02];
pub(crate) const KEEP: Command = [0x01, 0x03];
/// Which session is the active one.
pub(crate) const ACTIVE: Command = [0x01, 0x06];
/// Notifications: this session changed its state; another one became active; another
/// program asks to have the device.
pub(crate) const CHANGED: Command = [0x01, 0x01];
pub(crate) const OTHER: Command = [0x01, 0x02];
pub(crate) const ASKED: Command = [0x01, 0x03];
pub(crate) const DEVICE: Command = [0x03, 0x01];
pub(crate) const HUB: Command = [0x05, 0x01];
pub(crate) const NODE: Command = [0x05, 0x02];
pub(crate) const TO_NODE: Command = [0x05, 0x03];
/// A notification: a message from a node.
pub(crate) const FROM_NODE: Command = [0x05, 0x05];
/// A notification: the hub started afresh.
pub(crate) const HUB_RESTARTED: Command = [0x05, 0x06];
pub(crate) const DESCRIBE: Command = [0x30, 0x02];
pub(crate) const READ: Command = [0x30, 0x03];

/// CRC-16/MODBUS.
pub(crate) fn check_value(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xFFFF, |mut crc, &b| {
        crc ^= u16::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 != 0 { 0xA001 } else { 0 };
        }
        crc
    })
}

/// A request in one packet.
pub(crate) fn packet(session: u8, number: u8, command: Command, data: &[u8]) -> [u8; REPORT] {
    debug_assert!(data.len() <= DATA_MAX);
    let mut p = [0u8; REPORT];
    p[1] = data.len() as u8 + 6;
    p[3] = session;
    p[5] = number;
    p[6..8].copy_from_slice(&command);
    p[8..8 + data.len()].copy_from_slice(data);
    let crc = check_value(&p[1..63]);
    p[63..].copy_from_slice(&crc.to_le_bytes());
    p
}

/// The data of a [`TO_NODE`] request.
pub(crate) fn inner(node: u8, session: u8, number: u8, command: Command, data: &[u8]) -> Vec<u8> {
    let mut d = vec![node, 0, session, 0, number, command[0], command[1]];
    d.extend_from_slice(data);
    d
}

/// The data of an [`OPEN`] request.
pub(crate) fn session_data(connection: u32, client: u8) -> [u8; 5] {
    let c = connection.to_le_bytes();
    [c[0], c[1], c[2], c[3], client]
}

/// A packet from the device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Packet {
    pub(crate) status: u8,
    /// 0: a notification.
    pub(crate) number: u8,
    pub(crate) command: Command,
    pub(crate) data: Vec<u8>,
}

impl Packet {
    /// `None`: damaged, or part of a longer message, which nothing here needs.
    pub(crate) fn parse(r: &[u8]) -> Option<Self> {
        if r.len() != 64 || check_value(&r[..62]).to_le_bytes() != r[62..] {
            return None;
        }
        let end = usize::from(r[0]) + 1;
        if !(7..=62).contains(&end) || r[1] != 0 {
            return None;
        }
        Some(Self {
            status: r[3],
            number: r[4],
            command: [r[5], r[6]],
            data: r[7..end].to_vec(),
        })
    }

    /// The node's message inside a [`FROM_NODE`] notification, with its number.
    pub(crate) fn of_node(&self) -> Option<(u8, Packet)> {
        if (self.number, self.command) != (0, FROM_NODE) || self.data.len() < 7 || self.data[1] != 0
        {
            return None;
        }
        let d = &self.data;
        Some((
            d[0],
            Packet {
                status: d[3],
                number: d[4],
                command: [d[5], d[6]],
                data: d[7..].to_vec(),
            },
        ))
    }
}

/// The allow-list: sessions, the keepalive and questions, to the device and, behind a
/// hub, to its accessories. Nothing that sets anything goes out: no command of the
/// controls (feature 31) and none of the LED channels (feature 32), as Candela sets
/// nothing on a be quiet! device (question 23). To a device that isn't a hub (the
/// power supply) no message of the hub's either: a packet that isn't complete and well
/// formed can hang the supply's monitoring until the mains power is cut (section 11).
pub(crate) fn allowed(report: &[u8], hub: bool) -> Result<(), String> {
    let no = |why: &str| Err(refused(report, why));
    if report.len() != REPORT || report[0] != 0 {
        return no("not a packet of this protocol");
    }
    let p = &report[1..];
    let Some(m) = Packet::parse(p) else {
        return no("a damaged packet");
    };
    if p[3] != 0 || m.number == 0 || p[7 + m.data.len()..62].iter().any(|&b| b != 0) {
        return no("not a request");
    }
    let question = |c: Command, session: u8, data: &[u8]| match c {
        // A session is opened outside of any other, by a desktop program.
        OPEN => session == 0 && data.len() == 5 && data[4] == 1,
        CLOSE | KEEP | DEVICE => data.is_empty(),
        DESCRIBE | READ => data.len() == 1,
        _ => false,
    };
    let good = match m.command {
        ACTIVE => m.data.is_empty(),
        HUB => hub && m.data.is_empty(),
        NODE => hub && m.data.len() == 1,
        TO_NODE => {
            let d = &m.data;
            hub && d.len() >= 7
                && (d[1], d[3]) == (0, 0)
                && d[4] != 0
                && question([d[5], d[6]], d[2], &d[7..])
        }
        c => question(c, p[2], &m.data),
    };
    if good {
        Ok(())
    } else {
        no("nothing this driver sends")
    }
}

/// How a sensor's raw value is to be read: its answer to [`DESCRIBE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Format {
    pub(crate) kind: u8,
    number: u8,
    exponent: i8,
}

impl Format {
    pub(crate) fn parse(d: &[u8]) -> Option<Self> {
        match *d {
            [kind, number, exponent, ..] if number <= 10 => Some(Self {
                kind,
                number,
                exponent: exponent as i8,
            }),
            _ => None,
        }
    }

    pub(crate) fn value(self, d: &[u8]) -> Option<f64> {
        fn take<const N: usize>(d: &[u8]) -> Option<[u8; N]> {
            d.get(..N)?.try_into().ok()
        }
        let raw = match self.number {
            0 => f64::from(*d.first()?),
            1 => f64::from(*d.first()? as i8),
            2 => f64::from(u16::from_le_bytes(take(d)?)),
            3 => f64::from(i16::from_le_bytes(take(d)?)),
            4 => f64::from(u32::from_le_bytes(take(d)?)),
            5 => f64::from(i32::from_le_bytes(take(d)?)),
            6 => u64::from_le_bytes(take(d)?) as f64,
            7 => i64::from_le_bytes(take(d)?) as f64,
            8 => half(u16::from_le_bytes(take(d)?)),
            9 => f64::from(f32::from_le_bytes(take(d)?)),
            _ => f64::from_le_bytes(take(d)?),
        };
        // Divided, so 250 tenths are 25 and not 25.000000000000004.
        let e = i32::from(self.exponent);
        let v = if e < 0 {
            raw / 10f64.powi(-e)
        } else {
            raw * 10f64.powi(e)
        };
        v.is_finite().then_some(v)
    }
}

/// A 16-bit floating-point number.
fn half(raw: u16) -> f64 {
    let sign = if raw & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((raw >> 10) & 0x1F);
    let part = f64::from(raw & 0x3FF) / 1024.0;
    sign * match exponent {
        0 => part * 2f64.powi(-14),
        0x1F => f64::INFINITY,
        e => (1.0 + part) * 2f64.powi(e - 15),
    }
}
